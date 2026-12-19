//! Running a child process with a time limit.
//!
//! `zellij list-sessions` and `zellij delete-session` normally answer within milliseconds. A
//! Zellij that hangs must not hang the picker with it: the child gets a limit, and when the
//! limit passes it is killed and reaped and the caller reports a failure.
//!
//! Only the child itself is killed. A process it started in turn can outlive it; such a
//! process cannot hold the caller up, because nothing here waits for it.

use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// How often a child that has not ended yet is looked at again.
const POLL_INTERVAL: Duration = Duration::from_millis(2);

/// The most a child may write to each of its two output streams and still get a result:
/// 4 MiB. A session listing is a few kilobytes; the cap keeps a program that writes without
/// end from filling memory until the time limit.
pub(crate) const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// Why a child gave no result.
#[derive(Debug)]
pub(crate) enum BoundedError {
    /// The child could not be started, or its state could not be read.
    Io(io::Error),
    /// The child had not ended when the time limit passed; it was killed and reaped.
    TimedOut,
}

/// Why a child whose output was captured gave no result. In every case the child was killed
/// and reaped, and no part of its output is returned.
#[derive(Debug)]
pub(crate) enum OutputError {
    /// The child could not be started, or its state could not be read.
    Io(io::Error),
    /// The child had not ended, or its output was still held open, when the time limit passed.
    TimedOut,
    /// One of its output streams could not be read to the end.
    Read(io::Error),
    /// One of its output streams held more than [`MAX_OUTPUT_BYTES`].
    TooLarge,
}

impl From<BoundedError> for OutputError {
    fn from(err: BoundedError) -> Self {
        match err {
            BoundedError::Io(source) => Self::Io(source),
            BoundedError::TimedOut => Self::TimedOut,
        }
    }
}

/// Start `cmd` and wait for it to end, at most `limit`.
///
/// The standard streams are the ones `cmd` was given. A child that is still running when the
/// limit passes is killed and reaped before this returns.
pub(crate) fn status_within(
    cmd: &mut Command,
    limit: Duration,
) -> Result<ExitStatus, BoundedError> {
    let mut child = cmd.spawn().map_err(BoundedError::Io)?;
    let deadline = Instant::now() + limit;
    wait_until(&mut child, deadline)
}

/// Start `cmd` with null standard input and wait for it to end, at most `limit`; return its
/// exit status and everything it wrote to standard output and standard error.
///
/// A child that is still running when the limit passes, or whose output is still held open by
/// another process then, is killed and reaped before this returns. So is a child one of whose
/// streams cannot be read or holds more than [`MAX_OUTPUT_BYTES`]: a result is either whole or
/// an error, never a part of the output.
pub(crate) fn output_within(cmd: &mut Command, limit: Duration) -> Result<Output, OutputError> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(OutputError::Io)?;
    let deadline = Instant::now() + limit;
    // Both streams are read on their own threads, so a child that writes more than a pipe
    // holds is never blocked. A thread ends when its stream is closed by every writer, when a
    // read fails, or one byte past the cap. Both report on one channel, so the first failure
    // on either stream ends the child at once, whatever the other stream is doing.
    let (sender, results) = mpsc::channel();
    drain(Stream::Out, child.stdout.take(), sender.clone());
    drain(Stream::Err, child.stderr.take(), sender);

    let (mut stdout, mut stderr) = (None, None);
    while stdout.is_none() || stderr.is_none() {
        match receive_until(&results, deadline) {
            Some((Stream::Out, Ok(bytes))) => stdout = Some(bytes),
            Some((Stream::Err, Ok(bytes))) => stderr = Some(bytes),
            Some((_, Err(err))) => {
                end(&mut child);
                return Err(err);
            }
            None => {
                end(&mut child);
                return Err(OutputError::TimedOut);
            }
        }
    }
    let status = wait_until(&mut child, deadline)?;
    Ok(Output {
        status,
        stdout: stdout.unwrap_or_default(),
        stderr: stderr.unwrap_or_default(),
    })
}

/// Which output stream of the child a result is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    /// Standard output.
    Out,
    /// Standard error.
    Err,
}

/// What reading one stream gave.
type Drained = Result<Vec<u8>, OutputError>;

/// Read `stream` to its end on a new thread; the result is sent on `results`, marked `which`.
fn drain<R: Read + Send + 'static>(
    which: Stream,
    stream: Option<R>,
    results: Sender<(Stream, Drained)>,
) {
    thread::spawn(move || {
        let _ = results.send((which, stream.map_or_else(|| Ok(Vec::new()), read_capped)));
    });
}

/// Everything `stream` holds, when that is at most [`MAX_OUTPUT_BYTES`] and every read worked.
fn read_capped(stream: impl Read) -> Drained {
    let cap = u64::try_from(MAX_OUTPUT_BYTES).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    stream
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(OutputError::Read)?;
    if bytes.len() > MAX_OUTPUT_BYTES {
        return Err(OutputError::TooLarge);
    }
    Ok(bytes)
}

/// What a [`drain`] thread read, when one finished before `deadline`.
fn receive_until(
    results: &Receiver<(Stream, Drained)>,
    deadline: Instant,
) -> Option<(Stream, Drained)> {
    let left = deadline.saturating_duration_since(Instant::now());
    results.recv_timeout(left).ok()
}

/// Wait for `child` until `deadline`; past it, or when its state cannot be read, the child is
/// killed and reaped.
fn wait_until(child: &mut Child, deadline: Instant) -> Result<ExitStatus, BoundedError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL_INTERVAL),
            Ok(None) => {
                end(child);
                return Err(BoundedError::TimedOut);
            }
            Err(err) => {
                end(child);
                return Err(BoundedError::Io(err));
            }
        }
    }
}

/// Kill `child` and collect it, so no zombie is left. Both calls are harmless for a child that
/// has already ended.
fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use super::*;

    const SHORT: Duration = Duration::from_millis(500);
    const LONG: Duration = Duration::from_secs(30);

    fn sh(script: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        cmd
    }

    /// A script that writes its process id to a file in `dir` and then replaces itself with a
    /// `sleep` of 30 s, so that one process id stands for the whole child.
    fn hanging(dir: &TempDir) -> (Command, PathBuf) {
        let pid_file = dir.path().join("pid");
        let script = format!("echo $$ > '{}'; exec /usr/bin/sleep 30", pid_file.display());
        (sh(&script), pid_file)
    }

    fn assert_gone(pid_file: &Path) {
        let pid = std::fs::read_to_string(pid_file).unwrap();
        // No entry at all: the child was killed, and reaped too (a zombie keeps its entry).
        assert!(!Path::new("/proc").join(pid.trim()).exists(), "pid {pid}");
    }

    #[test]
    fn output_of_a_child_that_ends_in_time_is_returned() {
        let out = output_within(&mut sh("echo out; echo err >&2; exit 3"), LONG).unwrap();
        assert_eq!(out.status.code(), Some(3));
        assert_eq!(out.stdout, b"out\n");
        assert_eq!(out.stderr, b"err\n");
    }

    #[test]
    fn output_larger_than_a_pipe_is_returned_whole() {
        let script = "/usr/bin/head -c 1048576 /dev/zero; /usr/bin/head -c 300000 /dev/zero >&2";
        let out = output_within(&mut sh(script), LONG).unwrap();
        assert!(out.status.success());
        assert_eq!((out.stdout.len(), out.stderr.len()), (1_048_576, 300_000));
    }

    #[test]
    fn a_child_that_hangs_is_killed_and_reaped_at_the_limit() {
        let dir = TempDir::new().unwrap();
        let (mut cmd, pid_file) = hanging(&dir);
        let started = Instant::now();
        let result = output_within(&mut cmd, SHORT);
        let took = started.elapsed();
        assert!(matches!(result, Err(OutputError::TimedOut)), "{result:?}");
        assert!(took >= SHORT && took < Duration::from_secs(5), "{took:?}");
        assert_gone(&pid_file);

        let (mut cmd, pid_file) = hanging(&dir);
        cmd.stdin(Stdio::null()).stdout(Stdio::null());
        let started = Instant::now();
        let result = status_within(&mut cmd, SHORT);
        let took = started.elapsed();
        assert!(matches!(result, Err(BoundedError::TimedOut)), "{result:?}");
        assert!(took >= SHORT && took < Duration::from_secs(5), "{took:?}");
        assert_gone(&pid_file);
    }

    #[test]
    fn a_grandchild_that_keeps_the_output_open_does_not_hold_the_caller() {
        // The shell ends at once; the `sleep` it leaves behind keeps both pipes open for 4 s.
        let started = Instant::now();
        let result = output_within(&mut sh("/usr/bin/sleep 4 & exit 0"), SHORT);
        let took = started.elapsed();
        assert!(matches!(result, Err(OutputError::TimedOut)), "{result:?}");
        assert!(took < Duration::from_secs(3), "{took:?}");
    }

    #[test]
    fn output_of_exactly_the_cap_is_returned_and_one_byte_more_is_an_error() {
        let at_cap = format!("/usr/bin/head -c {MAX_OUTPUT_BYTES} /dev/zero");
        let out = output_within(&mut sh(&at_cap), LONG).unwrap();
        assert_eq!(out.stdout.len(), 4 * 1024 * 1024);

        let over = MAX_OUTPUT_BYTES + 1;
        for script in [
            format!("/usr/bin/head -c {over} /dev/zero"),
            format!("/usr/bin/head -c {over} /dev/zero >&2"),
        ] {
            let result = output_within(&mut sh(&script), LONG);
            assert!(matches!(result, Err(OutputError::TooLarge)), "{script}");
        }
    }

    #[test]
    fn a_child_that_writes_without_end_is_killed_at_the_cap_not_at_the_time_limit() {
        let dir = TempDir::new().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!(
            "echo $$ > '{}'; exec /usr/bin/cat /dev/zero",
            pid_file.display()
        );
        let started = Instant::now();
        let result = output_within(&mut sh(&script), LONG);
        assert!(matches!(result, Err(OutputError::TooLarge)), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_gone(&pid_file);
    }

    #[test]
    fn the_cap_ends_a_child_at_once_on_either_stream_while_the_other_stays_open() {
        // Endless output on one stream by a child that goes on when its writes fail, so only
        // being killed ends it; the child itself holds the other stream open, and silent.
        for redirect in ["", " >&2"] {
            let dir = TempDir::new().unwrap();
            let pid_file = dir.path().join("pid");
            let script = format!(
                "echo $$ > '{}'; trap '' PIPE; \
                 while :; do /usr/bin/head -c 65536 /dev/zero{redirect}; done",
                pid_file.display()
            );
            let started = Instant::now();
            let result = output_within(&mut sh(&script), Duration::from_secs(4));
            let took = started.elapsed();
            assert!(
                matches!(result, Err(OutputError::TooLarge)),
                "{redirect:?}: {result:?}"
            );
            assert!(took < Duration::from_secs(3), "{redirect:?}: {took:?}");
            assert_gone(&pid_file);
        }
    }

    /// A stream whose first read works and whose second fails.
    struct Breaks(bool);

    impl Read for Breaks {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
            buf.first_mut().map_or(Ok(0), |first| {
                *first = b'x';
                Ok(1)
            })
        }
    }

    #[test]
    fn a_stream_that_cannot_be_read_is_an_error_and_not_a_shorter_output() {
        let result = read_capped(Breaks(false));
        assert!(
            matches!(&result, Err(OutputError::Read(err)) if err.kind() == io::ErrorKind::BrokenPipe),
            "{result:?}"
        );
        let (sender, results) = mpsc::channel();
        drain(Stream::Err, Some(Breaks(false)), sender);
        let (which, result) = results.recv().unwrap();
        assert_eq!(which, Stream::Err);
        assert!(matches!(result, Err(OutputError::Read(_))), "{result:?}");
        assert_eq!(read_capped(io::empty()).unwrap(), b"");
    }

    #[test]
    fn status_of_a_child_that_ends_in_time_is_returned() {
        let status = status_within(&mut sh("exit 7"), LONG).unwrap();
        assert_eq!(status.code(), Some(7));
    }

    #[test]
    fn a_program_that_does_not_exist_is_an_io_error() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("no-such-program");
        let status = status_within(&mut Command::new(&missing), LONG);
        assert!(matches!(status, Err(BoundedError::Io(_))), "{status:?}");
        let output = output_within(&mut Command::new(&missing), LONG);
        assert!(matches!(output, Err(OutputError::Io(_))), "{output:?}");
    }
}
