use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use regex::Regex;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::task::JoinSet;

const ADJACENT_DIAGNOSTIC_LINES: usize = 32;
const MAX_DIAGNOSTIC_LINE: usize = 64 * 1024;
const READ_CHUNK: usize = 16 * 1024;
const FINAL_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Interrupted(i32),
    Error(String),
}

struct Patterns {
    error_at: Regex,
    script_at: Regex,
    backtrace: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        error_at: Regex::new(r"^ {3}at: .+ \(.*:\d+\)$").expect("valid error location pattern"),
        script_at: Regex::new(r"^(?: {3}| {10})at: .+ \(.*:\d+\)$")
            .expect("valid script location pattern"),
        backtrace: Regex::new(r"^\s+GDScript backtrace \(most recent call first\):$")
            .expect("valid backtrace pattern"),
    })
}

#[derive(Clone, Copy)]
enum AtPattern {
    Error,
    ScriptOrShader,
}

struct Pending {
    header: String,
    at: AtPattern,
    remaining: usize,
}

struct DiagnosticScanner {
    pending: Option<Pending>,
    awaiting_backtrace: Option<String>,
    error: Option<String>,
    line: Vec<u8>,
}

impl DiagnosticScanner {
    fn new() -> Self {
        Self {
            pending: None,
            awaiting_backtrace: None,
            error: None,
            line: Vec::new(),
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        if self.error.is_some() {
            return;
        }
        for &byte in bytes {
            if byte == b'\n' {
                self.end_line();
                if self.error.is_some() {
                    return;
                }
            } else if self.line.len() < MAX_DIAGNOSTIC_LINE {
                self.line.push(byte);
            }
        }
    }

    fn finish(&mut self) {
        if self.error.is_none() && !self.line.is_empty() {
            self.end_line();
        }
        self.line.clear();
        self.awaiting_backtrace = None;
    }

    fn end_line(&mut self) {
        let mut line = std::mem::take(&mut self.line);
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        let text = String::from_utf8_lossy(&line);
        self.process_line(&text);
    }

    fn process_line(&mut self, line: &str) {
        if let Some(header) = self.awaiting_backtrace.take() {
            if patterns().backtrace.is_match(line) {
                self.error = Some(header);
                return;
            }
        }

        if let Some(kind) = diagnostic_header(line) {
            self.pending = match kind {
                HeaderKind::Error => Some(Pending {
                    header: line.to_string(),
                    at: AtPattern::Error,
                    remaining: ADJACENT_DIAGNOSTIC_LINES,
                }),
                HeaderKind::ScriptOrShader => Some(Pending {
                    header: line.to_string(),
                    at: AtPattern::ScriptOrShader,
                    remaining: ADJACENT_DIAGNOSTIC_LINES,
                }),
                HeaderKind::Warning => None,
            };
            return;
        }

        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        let location = match pending.at {
            AtPattern::Error => &patterns().error_at,
            AtPattern::ScriptOrShader => &patterns().script_at,
        };
        if location.is_match(line) {
            if pending.remaining > 0 {
                self.error = Some(pending.header.clone());
            } else {
                self.awaiting_backtrace = Some(pending.header.clone());
            }
            return;
        }
        if pending.remaining > 0 {
            pending.remaining -= 1;
        }
    }
}

enum HeaderKind {
    Error,
    Warning,
    ScriptOrShader,
}

fn diagnostic_header(line: &str) -> Option<HeaderKind> {
    if line.starts_with("ERROR: ") {
        Some(HeaderKind::Error)
    } else if line.starts_with("WARNING: ") {
        Some(HeaderKind::Warning)
    } else if line.starts_with("SCRIPT ERROR: ") || line.starts_with("SHADER ERROR: ") {
        Some(HeaderKind::ScriptOrShader)
    } else {
        None
    }
}

pub async fn execute(cmd: Command, timeout: Duration) -> Result<(), Failure> {
    let mut cmd = cmd;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    unsafe {
        cmd.pre_exec(|| {
            if libc::setpgid(0, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .map_err(|error| Failure::Error(format!("failed to install signal handler: {error}")))?;
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|error| Failure::Error(format!("failed to install signal handler: {error}")))?;

    let mut child = cmd
        .spawn()
        .map_err(|error| Failure::Error(format!("failed to start Godot: {error}")))?;
    let pid = child.id().expect("spawned child has a pid");
    let pgid = pid as i32;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let scanner = Arc::new(Mutex::new(DiagnosticScanner::new()));
    let mut readers = JoinSet::new();
    readers.spawn(forward(stdout, None));
    readers.spawn(forward(stderr, Some(Arc::clone(&scanner))));

    let sleep = tokio::time::sleep(timeout);
    tokio::pin!(sleep);

    enum Outcome {
        Exited(std::io::Result<std::process::ExitStatus>),
        Timeout,
        Signal(i32),
    }

    let outcome = tokio::select! {
        status = child.wait() => Outcome::Exited(status),
        _ = &mut sleep => Outcome::Timeout,
        _ = sigint.recv() => Outcome::Signal(libc::SIGINT),
        _ = sigterm.recv() => Outcome::Signal(libc::SIGTERM),
    };

    match outcome {
        Outcome::Exited(status) => {
            kill_group(pgid);
            drain_readers(&mut readers, &scanner).await;
            let status = status
                .map_err(|error| Failure::Error(format!("failed to wait for Godot: {error}")))?;
            if let Some(signal) = child_signal(&status) {
                return Err(Failure::Error(format!(
                    "Godot terminated by signal {signal}"
                )));
            }
            if !status.success() {
                let code = status.code().unwrap_or(-1);
                return Err(Failure::Error(format!("Godot exited with status {code}")));
            }
            if let Some(header) = engine_error(&scanner) {
                return Err(Failure::Error(format!("engine error diagnostic: {header}")));
            }
            Ok(())
        }
        Outcome::Timeout => {
            kill_group(pgid);
            kill_process(pid);
            let _ = child.wait().await;
            drain_readers(&mut readers, &scanner).await;
            Err(Failure::Error(format!(
                "timed out after {}s",
                format_seconds(timeout)
            )))
        }
        Outcome::Signal(signum) => {
            kill_group(pgid);
            kill_process(pid);
            let _ = child.wait().await;
            drain_readers(&mut readers, &scanner).await;
            Err(Failure::Interrupted(signum))
        }
    }
}

async fn forward<R>(mut reader: R, scanner: Option<Arc<Mutex<DiagnosticScanner>>>)
where
    R: AsyncRead + Unpin,
{
    let mut buffer = [0u8; READ_CHUNK];
    loop {
        let count = match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(count) => count,
        };
        forward_bytes(&buffer[..count]);
        if let Some(scanner) = &scanner {
            if let Ok(mut scanner) = scanner.lock() {
                scanner.feed(&buffer[..count]);
            }
        }
    }
    if let Some(scanner) = scanner {
        if let Ok(mut scanner) = scanner.lock() {
            scanner.finish();
        }
    }
}

fn forward_bytes(bytes: &[u8]) {
    use std::io::Write;
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(bytes);
    let _ = stderr.flush();
}

fn kill_group(pgid: i32) {
    if pgid <= 0 {
        return;
    }
    unsafe {
        libc::kill(-pgid, libc::SIGKILL);
    }
}

fn kill_process(pid: u32) {
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

async fn drain_readers(readers: &mut JoinSet<()>, scanner: &Arc<Mutex<DiagnosticScanner>>) {
    let drained = async { while readers.join_next().await.is_some() {} };
    let result = tokio::time::timeout(FINAL_DRAIN_TIMEOUT, drained).await;
    if result.is_err() {
        readers.abort_all();
        let aborted = async { while readers.join_next().await.is_some() {} };
        let _ = tokio::time::timeout(Duration::from_millis(100), aborted).await;
        readers.abort_all();
    }
    let mut scanner = scanner.lock().unwrap_or_else(|error| error.into_inner());
    scanner.finish();
}

fn engine_error(scanner: &Arc<Mutex<DiagnosticScanner>>) -> Option<String> {
    let scanner = scanner.lock().unwrap_or_else(|error| error.into_inner());
    scanner.error.clone()
}

fn child_signal(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

fn format_seconds(duration: Duration) -> String {
    if duration.subsec_nanos() == 0 {
        return duration.as_secs().to_string();
    }
    let mut text = format!("{:.9}", duration.as_secs_f64());
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::{Command as StdCommand, ExitStatus, Stdio as StdStdio};
    use std::time::Instant;

    use tempfile::tempdir;

    const HELPER_SCRIPT: &str = "SCLK_SUPERVISOR_TEST_SCRIPT";
    const HELPER_TIMEOUT_MS: &str = "SCLK_SUPERVISOR_TEST_TIMEOUT_MS";
    const HELPER_RESULT: &str = "SCLK_SUPERVISOR_TEST_RESULT";

    struct HelperOutput {
        status: ExitStatus,
        stderr: Vec<u8>,
        result: String,
    }

    impl HelperOutput {
        fn stderr_text(&self) -> String {
            String::from_utf8_lossy(&self.stderr).into_owned()
        }
    }

    fn quote(path: &Path) -> String {
        format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
    }

    #[test]
    fn supervisor_helper_entry() {
        let Ok(script) = std::env::var(HELPER_SCRIPT) else {
            return;
        };
        let timeout_ms: u64 = std::env::var(HELPER_TIMEOUT_MS)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(5_000);
        let result_path =
            PathBuf::from(std::env::var_os(HELPER_RESULT).expect("helper result path"));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("helper runtime");
        let outcome = runtime.block_on(async move {
            let mut cmd = Command::new("sh");
            cmd.arg("-c").arg(script);
            execute(cmd, Duration::from_millis(timeout_ms)).await
        });
        let text = match outcome {
            Ok(()) => "ok".to_string(),
            Err(Failure::Interrupted(signum)) => format!("interrupted:{signum}"),
            Err(Failure::Error(message)) => format!("error:{message}"),
        };
        std::fs::write(result_path, text).expect("write helper result");
    }

    fn run_helper_with_signal(
        script: &str,
        timeout: Duration,
        signal: Option<(i32, PathBuf)>,
    ) -> HelperOutput {
        let dir = tempdir().expect("tempdir");
        let result_path = dir.path().join("result");
        let exe = std::env::current_exe().expect("current test executable");
        let child = StdCommand::new(exe)
            .arg("supervisor_helper_entry")
            .arg("--nocapture")
            .arg("--test-threads=1")
            .env(HELPER_SCRIPT, script)
            .env(HELPER_TIMEOUT_MS, timeout.as_millis().to_string())
            .env(HELPER_RESULT, &result_path)
            .stdout(StdStdio::null())
            .stderr(StdStdio::piped())
            .spawn()
            .expect("spawn helper");
        if let Some((signum, marker)) = signal {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !marker.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(marker.exists(), "helper child never wrote marker");
            let result = unsafe { libc::kill(child.id() as i32, signum) };
            assert_eq!(result, 0, "failed to signal helper");
        }
        let output = child.wait_with_output().expect("wait helper");
        let result = std::fs::read_to_string(&result_path).unwrap_or_default();
        HelperOutput {
            status: output.status,
            stderr: output.stderr,
            result,
        }
    }

    fn run_helper(script: &str, timeout: Duration) -> HelperOutput {
        run_helper_with_signal(script, timeout, None)
    }

    fn expect_ok(output: &HelperOutput) {
        assert!(output.status.success(), "helper status {:?}", output.status);
        assert_eq!(output.result, "ok", "stderr={}", output.stderr_text());
    }

    fn expect_error(output: &HelperOutput, needle: &str) {
        assert!(output.status.success(), "helper status {:?}", output.status);
        assert!(
            output.result.starts_with("error:"),
            "unexpected result {:?}; stderr={}",
            output.result,
            output.stderr_text()
        );
        assert!(
            output.result.contains(needle),
            "result {:?} missing {:?}; stderr={}",
            output.result,
            needle,
            output.stderr_text()
        );
    }

    fn pid_dead(pid: i32) -> bool {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => {
                let state = stat
                    .rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    .unwrap_or("");
                matches!(state, "Z" | "X")
            }
            Err(_) => true,
        }
    }

    fn wait_pid_dead_blocking(pid: i32, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if pid_dead(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        pid_dead(pid)
    }

    async fn wait_pid_dead(pid: i32, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if pid_dead(pid) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        pid_dead(pid)
    }

    #[test]
    fn forwards_both_streams_to_stderr_while_draining_heavy_traffic() {
        let output = run_helper(
            r#"
head -c 1048576 /dev/zero | tr '\0' O &
head -c 1048576 /dev/zero | tr '\0' E >&2 &
wait
"#,
            Duration::from_secs(10),
        );
        expect_ok(&output);
        let out_count = output.stderr.iter().filter(|&&byte| byte == b'O').count();
        let err_count = output.stderr.iter().filter(|&&byte| byte == b'E').count();
        assert!(
            out_count >= 1_048_576,
            "forwarded stdout bytes: {out_count}"
        );
        assert!(
            err_count >= 1_048_576,
            "forwarded stderr bytes: {err_count}"
        );
    }

    #[tokio::test]
    async fn normal_exit_kills_group_holding_pipes_and_prevents_late_write() {
        let dir = tempdir().expect("tempdir");
        let late = dir.path().join("late");
        let pid_file = dir.path().join("pid");
        let sleeper_file = dir.path().join("sleeper");
        let script = format!(
            "( sleep 0.5; echo late > {late} ) &\necho $! > {pid}\nsleep 5 &\necho $! > {sleeper}\nexit 0\n",
            late = quote(&late),
            pid = quote(&pid_file),
            sleeper = quote(&sleeper_file),
        );
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script);
        let started = Instant::now();
        let result = execute(cmd, Duration::from_secs(10)).await;
        assert_eq!(result, Ok(()));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "elapsed {:?}",
            started.elapsed()
        );
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .expect("pid file")
            .trim()
            .parse()
            .expect("pid");
        let sleeper: i32 = std::fs::read_to_string(&sleeper_file)
            .expect("sleeper file")
            .trim()
            .parse()
            .expect("sleeper pid");
        assert!(wait_pid_dead(pid, Duration::from_secs(1)).await);
        assert!(wait_pid_dead(sleeper, Duration::from_secs(1)).await);
        assert!(!late.exists());
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!late.exists(), "late write survived normal exit");
    }

    #[tokio::test]
    async fn normal_exit_kills_group_with_closed_pipes_and_prevents_late_write() {
        let dir = tempdir().expect("tempdir");
        let late = dir.path().join("late");
        let pid_file = dir.path().join("pid");
        let script = format!(
            "( exec 1>&- 2>&-; sleep 0.5; echo late > {late} ) &\necho $! > {pid}\nexit 0\n",
            late = quote(&late),
            pid = quote(&pid_file),
        );
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script);
        let started = Instant::now();
        let result = execute(cmd, Duration::from_secs(10)).await;
        assert_eq!(result, Ok(()));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "elapsed {:?}",
            started.elapsed()
        );
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .expect("pid file")
            .trim()
            .parse()
            .expect("pid");
        assert!(wait_pid_dead(pid, Duration::from_secs(1)).await);
        assert!(!late.exists());
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!late.exists(), "late write survived normal exit");
    }

    #[tokio::test]
    async fn timeout_kills_group_and_prevents_late_write() {
        let dir = tempdir().expect("tempdir");
        let late = dir.path().join("late");
        let pid_file = dir.path().join("pid");
        let script = format!(
            "echo $$ > {pid}\nsleep 1\necho late > {late}\n",
            pid = quote(&pid_file),
            late = quote(&late),
        );
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script);
        let started = Instant::now();
        let result = execute(cmd, Duration::from_millis(500)).await;
        let elapsed = started.elapsed();
        match result {
            Err(Failure::Error(message)) => {
                assert_eq!(message, "timed out after 0.5s");
            }
            other => panic!("unexpected result {other:?}"),
        }
        assert!(elapsed < Duration::from_secs(1), "elapsed {elapsed:?}");
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .expect("pid file")
            .trim()
            .parse()
            .expect("pid");
        assert!(wait_pid_dead(pid, Duration::from_secs(1)).await);
        assert!(!late.exists());
        let remaining = Duration::from_millis(1200).saturating_sub(started.elapsed());
        if !remaining.is_zero() {
            tokio::time::sleep(remaining).await;
        }
        assert!(!late.exists(), "late write survived timeout");
    }

    #[tokio::test]
    async fn reports_exit_status_child_signal_and_spawn_failure() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("exit 3");
        match execute(cmd, Duration::from_secs(5)).await {
            Err(Failure::Error(message)) => {
                assert_eq!(message, "Godot exited with status 3");
            }
            other => panic!("unexpected result {other:?}"),
        }

        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("kill -TERM $$");
        match execute(cmd, Duration::from_secs(5)).await {
            Err(Failure::Error(message)) => {
                assert_eq!(message, "Godot terminated by signal 15");
            }
            other => panic!("unexpected result {other:?}"),
        }

        let cmd = Command::new("/nonexistent/scenelark-supervisor-test-program");
        match execute(cmd, Duration::from_secs(5)).await {
            Err(Failure::Error(message)) => {
                assert!(message.starts_with("failed to start Godot: "), "{message}");
            }
            other => panic!("unexpected result {other:?}"),
        }
    }

    #[test]
    fn diagnostic_error_requires_location_within_adjacent_bound() {
        let within = run_helper(
            r#"
printf 'ERROR: boundary31\n' >&2
i=0
while [ "$i" -lt 31 ]; do printf 'filler\n' >&2; i=$((i + 1)); done
printf '   at: fake (fake.gd:1)\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_error(&within, "engine error diagnostic: ERROR: boundary31");

        let beyond_without_backtrace = run_helper(
            r#"
printf 'ERROR: boundary32\n' >&2
i=0
while [ "$i" -lt 32 ]; do printf 'filler\n' >&2; i=$((i + 1)); done
printf '   at: fake (fake.gd:1)\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_ok(&beyond_without_backtrace);

        let beyond_with_backtrace = run_helper(
            r#"
printf 'ERROR: boundary32\n' >&2
i=0
while [ "$i" -lt 32 ]; do printf 'filler\n' >&2; i=$((i + 1)); done
printf '   at: fake (fake.gd:1)\n' >&2
printf '    GDScript backtrace (most recent call first):\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_error(
            &beyond_with_backtrace,
            "engine error diagnostic: ERROR: boundary32",
        );
    }

    #[test]
    fn diagnostic_scanning_ignores_stdout_and_resets_on_warning() {
        let stdout_only = run_helper(
            r#"
printf 'ERROR: stdout fake\n   at: fake (fake.gd:1)\n'
printf 'ERROR: stderr header without location\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_ok(&stdout_only);
        let stderr = stdout_only.stderr_text();
        assert!(stderr.contains("ERROR: stdout fake"));
        assert!(stderr.contains("ERROR: stderr header without location"));

        let warning_reset = run_helper(
            r#"
printf 'ERROR: reset\n' >&2
printf 'filler\n' >&2
printf 'WARNING: reset pending\n' >&2
printf '   at: fake (fake.gd:1)\n' >&2
printf '    GDScript backtrace (most recent call first):\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_ok(&warning_reset);
        assert!(warning_reset
            .stderr_text()
            .contains("WARNING: reset pending"));

        let wrong_indent = run_helper(
            r#"
printf 'ERROR: spaced\n          at: fake (fake.gd:1)\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_ok(&wrong_indent);
    }

    #[test]
    fn diagnostic_handles_split_chunks_script_shader_and_long_errors() {
        let split = run_helper(
            r#"
printf 'ERR' >&2
sleep 0.1
printf 'OR: split header\n' >&2
printf '   at: fake (f' >&2
sleep 0.1
printf 'ake.gd:1)\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_error(&split, "engine error diagnostic: ERROR: split header");

        let script_error = run_helper(
            r#"
printf 'SCRIPT ERROR: script bad\n          at: fake (fake.gd:1)\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_error(
            &script_error,
            "engine error diagnostic: SCRIPT ERROR: script bad",
        );

        let shader_error = run_helper(
            r#"
printf 'SHADER ERROR: shader bad\n   at: fake (fake.gd:1)\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_error(
            &shader_error,
            "engine error diagnostic: SHADER ERROR: shader bad",
        );

        let long_error = run_helper(
            r#"
printf 'ERROR: failure\n' >&2
i=0
while [ "$i" -lt 35 ]; do printf 'detail\n' >&2; i=$((i + 1)); done
printf '   at: push_error (core/funcs.gd:1)\n' >&2
printf '    GDScript backtrace (most recent call first):\n' >&2
"#,
            Duration::from_secs(5),
        );
        expect_error(&long_error, "engine error diagnostic: ERROR: failure");
    }

    #[test]
    fn interrupts_return_original_signal_number_and_kill_group() {
        for (name, signum) in [("int", libc::SIGINT), ("term", libc::SIGTERM)] {
            let dir = tempdir().expect("tempdir");
            let pid_file = dir.path().join(format!("pid-{name}"));
            let marker = dir.path().join(format!("marker-{name}"));
            let late = dir.path().join(format!("late-{name}"));
            let script = format!(
                "echo $$ > {pid}\necho ready > {marker}\nsleep 0.5\necho late > {late}\n",
                pid = quote(&pid_file),
                marker = quote(&marker),
                late = quote(&late),
            );
            let started = Instant::now();
            let output =
                run_helper_with_signal(&script, Duration::from_secs(10), Some((signum, marker)));
            assert!(output.status.success(), "helper status {:?}", output.status);
            assert_eq!(output.result, format!("interrupted:{signum}"));
            let pid: i32 = std::fs::read_to_string(&pid_file)
                .expect("pid file")
                .trim()
                .parse()
                .expect("pid");
            assert!(
                wait_pid_dead_blocking(pid, Duration::from_secs(1)),
                "child {pid} still alive after {name}"
            );
            assert!(!late.exists());
            std::thread::sleep(Duration::from_millis(700));
            assert!(!late.exists(), "late write survived {name}");
            assert!(started.elapsed() < Duration::from_secs(3));
        }
    }

    #[test]
    fn diagnostic_scanner_bounds_long_lines_without_losing_header() {
        let mut scanner = DiagnosticScanner::new();
        let mut line = b"ERROR: long ".to_vec();
        line.extend(std::iter::repeat(b'x').take(MAX_DIAGNOSTIC_LINE * 2));
        line.push(b'\n');
        scanner.feed(&line);
        scanner.feed(b"   at: fake (fake.gd:1)\n");
        scanner.finish();
        let header = scanner.error.as_deref().expect("header detected");
        assert!(header.starts_with("ERROR: long "));
        assert!(header.len() <= MAX_DIAGNOSTIC_LINE);
        assert!(scanner.line.is_empty());
    }
}
