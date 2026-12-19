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
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

/// How often a child that has not ended yet is looked at again.
const POLL_INTERVAL: Duration = Duration::from_millis(2);

/// Why a child gave no result.
#[derive(Debug)]
pub(crate) enum BoundedError {
    /// The child could not be started, or its state could not be read.
    Io(io::Error),
    /// The child had not ended when the time limit passed; it was killed and reaped.
    TimedOut,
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
/// another process then, is killed and reaped before this returns.
pub(crate) fn output_within(cmd: &mut Command, limit: Duration) -> Result<Output, BoundedError> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(BoundedError::Io)?;
    let deadline = Instant::now() + limit;
    // Both streams are read on their own threads, so a child that writes more than a pipe
    // holds is never blocked. A thread ends when its stream is closed by every writer.
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());

    let collected = receive_until(&stdout, deadline)
        .and_then(|out| receive_until(&stderr, deadline).map(|err| (out, err)));
    let Some((stdout, stderr)) = collected else {
        end(&mut child);
        return Err(BoundedError::TimedOut);
    };
    let status = wait_until(&mut child, deadline)?;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Read `stream` to its end on a new thread; the bytes arrive on the returned channel.
fn drain<R: Read + Send + 'static>(stream: Option<R>) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
    receiver
}

/// What a [`drain`] thread read, when it finished before `deadline`.
fn receive_until(receiver: &Receiver<Vec<u8>>, deadline: Instant) -> Option<Vec<u8>> {
    let left = deadline.saturating_duration_since(Instant::now());
    receiver.recv_timeout(left).ok()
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
        assert!(matches!(result, Err(BoundedError::TimedOut)), "{result:?}");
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
        assert!(matches!(result, Err(BoundedError::TimedOut)), "{result:?}");
        assert!(took < Duration::from_secs(3), "{took:?}");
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
        for result in [
            status_within(&mut Command::new(&missing), LONG).map(|_| ()),
            output_within(&mut Command::new(&missing), LONG).map(|_| ()),
        ] {
            assert!(matches!(result, Err(BoundedError::Io(_))), "{result:?}");
        }
    }
}
