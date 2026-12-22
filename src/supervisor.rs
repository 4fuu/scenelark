use std::collections::VecDeque;
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::Duration;

use regex::Regex;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
#[cfg(unix)]
use tokio::signal::unix::{Signal as Interrupt, Signal as Terminate};
#[cfg(windows)]
use tokio::signal::windows::{CtrlBreak as Terminate, CtrlC as Interrupt};
use tokio::task::{JoinError, JoinSet};

#[cfg(windows)]
#[path = "windows_job.rs"]
mod windows_job;

const ADJACENT_DIAGNOSTIC_LINES: usize = 32;
const MAX_DIAGNOSTIC_LINE: usize = 64 * 1024;
const LINE_HEAD_BYTES: usize = MAX_DIAGNOSTIC_LINE / 2;
const LINE_TAIL_BYTES: usize = MAX_DIAGNOSTIC_LINE - LINE_HEAD_BYTES;
const READ_CHUNK: usize = 16 * 1024;
const QUEUE_CHUNKS: usize = 64;
const FINAL_DRAIN_TIMEOUT: Duration = Duration::from_millis(300);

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
    head: Vec<u8>,
    tail: VecDeque<u8>,
    skip_lf: bool,
}

impl DiagnosticScanner {
    fn feed(&mut self, bytes: &[u8]) {
        if self.error.is_some() {
            return;
        }
        for &byte in bytes {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            if byte == b'\n' || byte == b'\r' {
                self.skip_lf = byte == b'\r';
                self.end_line();
                if self.error.is_some() {
                    return;
                }
            } else {
                self.push(byte);
            }
        }
    }

    fn push(&mut self, byte: u8) {
        if self.head.len() < LINE_HEAD_BYTES {
            self.head.push(byte);
        } else {
            if self.tail.len() == LINE_TAIL_BYTES {
                self.tail.pop_front();
            }
            self.tail.push_back(byte);
        }
    }

    fn has_line(&self) -> bool {
        !self.head.is_empty() || !self.tail.is_empty()
    }

    fn take_line(&mut self) -> Vec<u8> {
        let mut line = std::mem::take(&mut self.head);
        line.extend(std::mem::take(&mut self.tail));
        line
    }

    fn finish(&mut self) {
        if self.error.is_none() && self.has_line() {
            self.end_line();
        }
        self.head.clear();
        self.tail.clear();
        self.skip_lf = false;
        self.awaiting_backtrace = None;
    }

    fn end_line(&mut self) {
        let line = self.take_line();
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

#[derive(Default)]
struct WriterState {
    done: AtomicBool,
    error: Mutex<Option<String>>,
}

impl WriterState {
    fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    fn take_error(&self) -> Option<String> {
        self.error
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }
}

fn writer_loop(rx: Receiver<Vec<u8>>, state: Arc<WriterState>) {
    use std::io::Write;
    while let Ok(chunk) = rx.recv() {
        let mut stderr = std::io::stderr().lock();
        if let Err(error) = stderr.write_all(&chunk).and_then(|_| stderr.flush()) {
            *state
                .error
                .lock()
                .unwrap_or_else(|error| error.into_inner()) =
                Some(format!("failed to forward Godot output: {error}"));
            break;
        }
    }
    state.done.store(true, Ordering::SeqCst);
}

fn signals() -> std::io::Result<(Interrupt, Terminate)> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        Ok((
            signal(SignalKind::interrupt())?,
            signal(SignalKind::terminate())?,
        ))
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_c};
        Ok((ctrl_c()?, ctrl_break()?))
    }
}

pub async fn execute(cmd: Command, timeout: Duration) -> Result<(), Failure> {
    let completed = run(cmd, timeout, None).await?;
    if let Some(header) = completed.engine_error {
        return Err(Failure::Error(format!("engine error diagnostic: {header}")));
    }
    Ok(())
}

pub async fn capture_stdout(
    cmd: Command,
    timeout: Duration,
    limit: usize,
) -> Result<Vec<u8>, Failure> {
    Ok(run(cmd, timeout, Some(limit)).await?.stdout)
}

struct Completed {
    stdout: Vec<u8>,
    engine_error: Option<String>,
}

async fn run(
    mut cmd: Command,
    timeout: Duration,
    capture_limit: Option<usize>,
) -> Result<Completed, Failure> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);

    let (mut sigint, mut sigterm) = signals()
        .map_err(|error| Failure::Error(format!("failed to install signal handler: {error}")))?;

    let (writer_tx, writer_state) = if capture_limit.is_some() {
        let state = Arc::new(WriterState::default());
        state.done.store(true, Ordering::SeqCst);
        (None, state)
    } else {
        let (writer_tx, writer_rx) = sync_channel::<Vec<u8>>(QUEUE_CHUNKS);
        let state = Arc::new(WriterState::default());
        let thread_state = Arc::clone(&state);
        thread::Builder::new()
            .name("sclk-stderr".to_string())
            .spawn(move || writer_loop(writer_rx, thread_state))
            .map_err(|error| Failure::Error(format!("failed to start output writer: {error}")))?;
        (Some(writer_tx), state)
    };

    #[cfg(windows)]
    let (mut child, job) = windows_job::spawn(&mut cmd).map_err(|error| {
        Failure::Error(format!("failed to start Godot in a Windows job: {error}"))
    })?;
    #[cfg(unix)]
    let mut child = cmd
        .spawn()
        .map_err(|error| Failure::Error(format!("failed to start Godot: {error}")))?;
    #[cfg(unix)]
    let pgid = child.id().expect("spawned child has a pid") as i32;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let scanner = Arc::new(Mutex::new(DiagnosticScanner::default()));
    let captured = Arc::new(Mutex::new(Vec::new()));
    let mut readers = JoinSet::new();
    match capture_limit {
        None => {
            let sender = writer_tx.expect("forward mode has a writer channel");
            readers.spawn(forward(stdout, None, sender.clone()));
            readers.spawn(forward(stderr, Some(Arc::clone(&scanner)), sender));
        }
        Some(limit) => {
            readers.spawn(capture_limited(stdout, limit, Arc::clone(&captured)));
            readers.spawn(drain(stderr));
        }
    }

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

    #[cfg(windows)]
    drop(job);
    #[cfg(unix)]
    if kill_group(pgid) && cfg!(target_os = "macos") {
        // Darwin can miss a descendant mid-spawn during the first group signal.
        tokio::time::sleep(Duration::from_millis(5)).await;
        kill_group(pgid);
    }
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
    let drained = drain_readers(
        &mut readers,
        &scanner,
        &writer_state,
        &mut sigint,
        &mut sigterm,
    )
    .await;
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
    #[cfg(unix)]
    if let Some(signal) = status.signal() {
        return Err(Failure::Error(format!(
            "Godot terminated by signal {signal}"
        )));
    }
    if !status.success() {
        let code = status.code().unwrap_or(-1);
        return Err(Failure::Error(format!("Godot exited with status {code}")));
    }
    let stdout = captured
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let engine_error = if capture_limit.is_none() {
        engine_error(&scanner)
    } else {
        None
    };
    Ok(Completed {
        stdout,
        engine_error,
    })
}

async fn capture_limited<R>(
    mut reader: R,
    limit: usize,
    captured: Arc<Mutex<Vec<u8>>>,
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
        let mut out = captured.lock().unwrap_or_else(|error| error.into_inner());
        if out.len() < limit {
            let remaining = limit - out.len();
            out.extend_from_slice(&buffer[..count.min(remaining)]);
        }
    }
    Ok(())
}

async fn drain<R>(mut reader: R) -> Result<(), Failure>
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
    }
    Ok(())
}

async fn forward<R>(
    mut reader: R,
    scanner: Option<Arc<Mutex<DiagnosticScanner>>>,
    sender: SyncSender<Vec<u8>>,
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
        if let Some(scanner) = &scanner {
            scanner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .feed(&buffer[..count]);
        }
        send_chunk(&sender, &buffer[..count]).await?;
    }
    if let Some(scanner) = scanner {
        scanner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .finish();
    }
    Ok(())
}

async fn send_chunk(sender: &SyncSender<Vec<u8>>, bytes: &[u8]) -> Result<(), Failure> {
    let mut chunk = bytes.to_vec();
    loop {
        chunk = match sender.try_send(chunk) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Full(returned)) => {
                tokio::time::sleep(Duration::from_millis(1)).await;
                returned
            }
            Err(TrySendError::Disconnected(_)) => {
                return Err(Failure::Error(
                    "failed to forward Godot output: writer stopped".to_string(),
                ));
            }
        };
    }
}

#[cfg(unix)]
fn kill_group(pgid: i32) -> bool {
    pgid > 0 && unsafe { libc::kill(-pgid, libc::SIGKILL) == 0 }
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

async fn pending_signal(sigint: &mut Interrupt, sigterm: &mut Terminate) -> Option<i32> {
    tokio::select! {
        biased;
        _ = sigint.recv() => Some(libc::SIGINT),
        _ = sigterm.recv() => Some(libc::SIGTERM),
        _ = std::future::ready(()) => None,
    }
}

async fn drain_readers(
    readers: &mut JoinSet<Result<(), Failure>>,
    scanner: &Arc<Mutex<DiagnosticScanner>>,
    writer: &Arc<WriterState>,
    sigint: &mut Interrupt,
    sigterm: &mut Terminate,
) -> Result<(), Failure> {
    let mut failure = None;
    let mut outcome = Ok(());
    let deadline = tokio::time::sleep(FINAL_DRAIN_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        let readers_done = readers.is_empty();
        let writer_done = writer.is_done();
        if readers_done && writer_done {
            break;
        }
        tokio::select! {
            joined = readers.join_next(), if !readers_done => {
                if let Some(joined) = joined {
                    if failure.is_none() {
                        failure = join_failure(joined);
                    }
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(2)), if !writer_done => {}
            _ = sigint.recv() => {
                outcome = Err(Failure::Interrupted(libc::SIGINT));
                break;
            }
            _ = sigterm.recv() => {
                outcome = Err(Failure::Interrupted(libc::SIGTERM));
                break;
            }
            _ = &mut deadline => {
                outcome = Err(Failure::Error(
                    "timed out draining Godot output".to_string(),
                ));
                break;
            }
        }
    }
    readers.abort_all();
    scanner
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .finish();
    outcome?;
    if let Some(signum) = pending_signal(sigint, sigterm).await {
        return Err(Failure::Interrupted(signum));
    }
    if let Some(error) = writer.take_error() {
        return Err(Failure::Error(error));
    }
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
    #[cfg(unix)]
    use std::path::Path;
    #[cfg(unix)]
    use std::time::Instant;

    #[cfg(unix)]
    use tempfile::tempdir;

    fn scanner_for(bytes: &[u8]) -> DiagnosticScanner {
        let mut scanner = DiagnosticScanner::default();
        scanner.feed(bytes);
        scanner.finish();
        scanner
    }

    #[cfg(unix)]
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
    fn diagnostic_scanner_splits_cr_and_crlf_once() {
        let mut scanner = DiagnosticScanner::default();
        scanner.feed(b"progress\rERROR: probe\r");
        scanner.feed(b"\n   at: fake (fake.gd:1)\r");
        scanner.feed(b"\n");
        scanner.finish();
        assert_eq!(scanner.error.as_deref(), Some("ERROR: probe"));

        let mut within = String::from("ERROR: boom\r\n");
        for _ in 0..31 {
            within.push_str("filler\r\n");
        }
        within.push_str("   at: fake (fake.gd:1)\r\n");
        assert_eq!(
            scanner_for(within.as_bytes()).error.as_deref(),
            Some("ERROR: boom")
        );

        let mut beyond = String::from("ERROR: boom\r\n");
        for _ in 0..32 {
            beyond.push_str("filler\r\n");
        }
        beyond.push_str("   at: fake (fake.gd:1)\r\n");
        assert!(scanner_for(beyond.as_bytes()).error.is_none());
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
        assert!(!scanner.has_line());
    }

    #[test]
    fn diagnostic_scanner_keeps_long_location_line_head_and_tail() {
        let mut scanner = DiagnosticScanner::default();
        scanner.feed(b"ERROR: boom\n   at: ");
        scanner.feed(&vec![b'x'; 70_000]);
        scanner.feed(b" (file:1)\n");
        scanner.finish();
        assert_eq!(scanner.error.as_deref(), Some("ERROR: boom"));
        assert!(!scanner.has_line());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn execute_scans_only_stderr() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(
            "printf 'ERROR: stdout fake\\n   at: fake (fake.gd:1)\\n'; printf 'ERROR: stderr header\\n' >&2",
        );
        assert_eq!(execute(cmd, Duration::from_secs(5)).await, Ok(()));
    }

    #[cfg(unix)]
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

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[tokio::test]
    async fn capture_stdout_is_limited_and_drains_large_output() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg("head -c 1048576 /dev/zero; printf tail; head -c 1048576 /dev/zero >&2");
        let started = Instant::now();
        let captured = capture_stdout(cmd, Duration::from_secs(5), 4)
            .await
            .unwrap();
        assert_eq!(captured, vec![0; 4]);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "elapsed {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn capture_stdout_ignores_stderr() {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg("printf '4.7'; printf '4.8' >&2");
        let captured = capture_stdout(cmd, Duration::from_secs(5), 16)
            .await
            .unwrap();
        assert_eq!(captured, b"4.7");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_job_closes_descendant_pipes_and_enforces_timeout() {
        let mut cmd = Command::new("cmd.exe");
        cmd.args([
            "/d",
            "/c",
            "start",
            "/b",
            "ping.exe",
            "-n",
            "10",
            "127.0.0.1",
        ]);
        assert_eq!(execute(cmd, Duration::from_secs(5)).await, Ok(()));

        let mut cmd = Command::new("ping.exe");
        cmd.args(["-n", "10", "127.0.0.1"]);
        let error = execute(cmd, Duration::from_millis(200)).await.unwrap_err();
        assert!(matches!(error, Failure::Error(message) if message.contains("timed out after")));
    }

    #[tokio::test]
    async fn reader_panic_is_reported_as_failure() {
        let mut readers = JoinSet::new();
        readers.spawn(async { panic!("reader exploded") });
        let scanner = Arc::new(Mutex::new(DiagnosticScanner::default()));
        let writer = Arc::new(WriterState::default());
        writer.done.store(true, Ordering::SeqCst);
        let (mut sigint, mut sigterm) = signals().unwrap();
        let result =
            drain_readers(&mut readers, &scanner, &writer, &mut sigint, &mut sigterm).await;
        assert!(matches!(
            result,
            Err(Failure::Error(message)) if message.contains("panicked")
        ));
    }
}
