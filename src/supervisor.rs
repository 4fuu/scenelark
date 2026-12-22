use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use regex::Regex;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::task::{JoinError, JoinSet};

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

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| Patterns {
    error_at: Regex::new(r"^ {3}at: .+ \(.*:\d+\)$").expect("valid error location pattern"),
    script_at: Regex::new(r"^(?: {3}| {10})at: .+ \(.*:\d+\)$")
        .expect("valid script location pattern"),
    backtrace: Regex::new(r"^\s+GDScript backtrace \(most recent call first\):$")
        .expect("valid backtrace pattern"),
});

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

#[derive(Default)]
struct DiagnosticScanner {
    pending: Option<Pending>,
    awaiting_backtrace: Option<String>,
    error: Option<String>,
    line: Vec<u8>,
}

impl DiagnosticScanner {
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
        self.process_line(&String::from_utf8_lossy(&line));
    }

    fn process_line(&mut self, line: &str) {
        if let Some(header) = self.awaiting_backtrace.take() {
            if PATTERNS.backtrace.is_match(line) {
                self.error = Some(header);
                return;
            }
        }
        if line.starts_with("ERROR: ")
            || line.starts_with("SCRIPT ERROR: ")
            || line.starts_with("SHADER ERROR: ")
        {
            let at = if line.starts_with("ERROR: ") {
                AtPattern::Error
            } else {
                AtPattern::ScriptOrShader
            };
            self.pending = Some(Pending {
                header: line.to_string(),
                at,
                remaining: ADJACENT_DIAGNOSTIC_LINES,
            });
            return;
        }
        if line.starts_with("WARNING: ") {
            self.pending = None;
            return;
        }
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        let at = match pending.at {
            AtPattern::Error => &PATTERNS.error_at,
            AtPattern::ScriptOrShader => &PATTERNS.script_at,
        };
        if at.is_match(line) {
            if pending.remaining > 0 {
                self.error = Some(pending.header.clone());
            } else {
                self.awaiting_backtrace = Some(pending.header.clone());
            }
            return;
        }
        pending.remaining = pending.remaining.saturating_sub(1);
    }
}

pub async fn execute(cmd: Command, timeout: Duration) -> Result<(), Failure> {
    let mut cmd = cmd;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .map_err(|error| Failure::Error(format!("failed to install signal handler: {error}")))?;
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|error| Failure::Error(format!("failed to install signal handler: {error}")))?;

    let mut child = cmd
        .spawn()
        .map_err(|error| Failure::Error(format!("failed to start Godot: {error}")))?;
    let pgid = child.id().expect("spawned child has a pid") as i32;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let scanner = Arc::new(Mutex::new(DiagnosticScanner::default()));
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

    kill_group(pgid);
    let (status, timed_out, signum) = match outcome {
        Outcome::Exited(status) => (Some(status), false, None),
        Outcome::Timeout => {
            let _ = child.wait().await;
            (None, true, None)
        }
        Outcome::Signal(signum) => {
            let _ = child.wait().await;
            (None, false, Some(signum))
        }
    };
    let drained = drain_readers(&mut readers, &scanner).await;
    if let Some(signum) = signum {
        return Err(Failure::Interrupted(signum));
    }
    if timed_out {
        return Err(Failure::Error(format!(
            "timed out after {}s",
            timeout.as_secs_f64()
        )));
    }
    drained?;
    let status = status
        .expect("exited child has a status")
        .map_err(|error| Failure::Error(format!("failed to wait for Godot: {error}")))?;
    if let Some(signal) = status.signal() {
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

async fn forward<R>(
    mut reader: R,
    scanner: Option<Arc<Mutex<DiagnosticScanner>>>,
) -> Result<(), Failure>
where
    R: AsyncRead + Unpin,
{
    let mut buffer = [0u8; READ_CHUNK];
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(|error| Failure::Error(format!("failed to read Godot output: {error}")))?;
        if count == 0 {
            break;
        }
        forward_bytes(&buffer[..count])?;
        if let Some(scanner) = &scanner {
            scanner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .feed(&buffer[..count]);
        }
    }
    if let Some(scanner) = scanner {
        scanner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .finish();
    }
    Ok(())
}

fn forward_bytes(bytes: &[u8]) -> Result<(), Failure> {
    use std::io::Write;
    let mut stderr = std::io::stderr().lock();
    stderr
        .write_all(bytes)
        .and_then(|_| stderr.flush())
        .map_err(|error| Failure::Error(format!("failed to forward Godot output: {error}")))
}

fn kill_group(pgid: i32) {
    if pgid > 0 {
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
}

fn join_failure(joined: Result<Result<(), Failure>, JoinError>) -> Option<Failure> {
    match joined {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error),
        Err(error) if error.is_panic() => {
            Some(Failure::Error("Godot output reader panicked".to_string()))
        }
        Err(_) => None,
    }
}

async fn drain_readers(
    readers: &mut JoinSet<Result<(), Failure>>,
    scanner: &Arc<Mutex<DiagnosticScanner>>,
) -> Result<(), Failure> {
    let mut failure = None;
    let deadline = tokio::time::sleep(FINAL_DRAIN_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            joined = readers.join_next() => match joined {
                None => break,
                Some(joined) => if failure.is_none() {
                    failure = join_failure(joined);
                },
            },
            _ = &mut deadline => {
                readers.abort_all();
                while let Some(joined) = readers.try_join_next() {
                    if failure.is_none() {
                        failure = join_failure(joined);
                    }
                }
                break;
            }
        }
    }
    scanner
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .finish();
    failure.map_or(Ok(()), Err)
}

fn engine_error(scanner: &Arc<Mutex<DiagnosticScanner>>) -> Option<String> {
    scanner
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .error
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::Instant;

    use tempfile::tempdir;

    fn scanner_for(bytes: &[u8]) -> DiagnosticScanner {
        let mut scanner = DiagnosticScanner::default();
        scanner.feed(bytes);
        scanner.finish();
        scanner
    }

    fn quote(path: &Path) -> String {
        format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
    }

    #[test]
    fn diagnostic_boundaries_match_original_rules() {
        let at = "   at: fake (fake.gd:1)\n";

        let mut within = String::from("ERROR: boom\n");
        for _ in 0..31 {
            within.push_str("filler\n");
        }
        within.push_str(at);
        assert_eq!(
            scanner_for(within.as_bytes()).error.as_deref(),
            Some("ERROR: boom")
        );

        let mut beyond = String::from("ERROR: boom\n");
        for _ in 0..32 {
            beyond.push_str("filler\n");
        }
        beyond.push_str(at);
        assert!(scanner_for(beyond.as_bytes()).error.is_none());

        let mut backtrace = beyond.clone();
        backtrace.push_str("    GDScript backtrace (most recent call first):\n");
        assert_eq!(
            scanner_for(backtrace.as_bytes()).error.as_deref(),
            Some("ERROR: boom")
        );

        let reset = "ERROR: boom\nfiller\nWARNING: reset\n   at: fake (fake.gd:1)\n    GDScript backtrace (most recent call first):\n";
        assert!(scanner_for(reset.as_bytes()).error.is_none());

        let script = "SCRIPT ERROR: bad\n          at: fake (fake.gd:1)\n";
        assert_eq!(
            scanner_for(script.as_bytes()).error.as_deref(),
            Some("SCRIPT ERROR: bad")
        );
        let shader = "SHADER ERROR: bad\n   at: fake (fake.gd:1)\n";
        assert_eq!(
            scanner_for(shader.as_bytes()).error.as_deref(),
            Some("SHADER ERROR: bad")
        );
        let wrong_indent = "ERROR: bad\n          at: fake (fake.gd:1)\n";
        assert!(scanner_for(wrong_indent.as_bytes()).error.is_none());
    }

    #[test]
    fn diagnostic_scanner_handles_split_chunks_and_bounds_long_lines() {
        let mut scanner = DiagnosticScanner::default();
        scanner.feed(b"ERR");
        scanner.feed(b"OR: split\n   at: fake (f");
        scanner.feed(b"ake.gd:1)\n");
        scanner.finish();
        assert_eq!(scanner.error.as_deref(), Some("ERROR: split"));

        let mut scanner = DiagnosticScanner::default();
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

    #[tokio::test]
    async fn execute_scans_only_stderr() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(
            "printf 'ERROR: stdout fake\\n   at: fake (fake.gd:1)\\n'; printf 'ERROR: stderr header\\n' >&2",
        );
        assert_eq!(execute(cmd, Duration::from_secs(5)).await, Ok(()));
    }

    #[tokio::test]
    async fn execute_reports_engine_error() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg("printf 'ERROR: boom\\n   at: fake (fake.gd:1)\\n' >&2");
        assert_eq!(
            execute(cmd, Duration::from_secs(5)).await,
            Err(Failure::Error(
                "engine error diagnostic: ERROR: boom".to_string()
            ))
        );
    }

    #[tokio::test]
    async fn normal_exit_kills_descendant_holding_pipes() {
        let dir = tempdir().expect("tempdir");
        let late = dir.path().join("late");
        let script = format!("( sleep 0.3; echo late > {} ) &\nexit 0\n", quote(&late));
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script);
        let started = Instant::now();
        assert_eq!(execute(cmd, Duration::from_secs(5)).await, Ok(()));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "elapsed {:?}",
            started.elapsed()
        );
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!late.exists());
    }

    #[tokio::test]
    async fn reader_panic_is_reported_as_failure() {
        let mut readers = JoinSet::new();
        readers.spawn(async { panic!("reader exploded") });
        let scanner = Arc::new(Mutex::new(DiagnosticScanner::default()));
        let result = drain_readers(&mut readers, &scanner).await;
        assert!(matches!(
            result,
            Err(Failure::Error(message)) if message.contains("panicked")
        ));
    }
}
