//! Shared pseudo-terminal driver for the PICK-004 integration tests.
//!
//! The driver runs the picker binary in a real Linux PTY of a chosen size and follows a small
//! script: `expect` waits until a text has been written after the previous match, `send` writes
//! key bytes, `sleep` waits.
//! Tests use a fake `zellij` on `PATH` only; never a real Zellij session.

#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// One step of a PTY script.
pub enum Step<'a> {
    /// Wait (at most 5 s) until this text has been written to the terminal.
    Expect(&'a str),
    /// Write these bytes to the terminal as key input.
    Send(&'a [u8]),
    /// Wait this many milliseconds.
    Sleep(u64),
}

/// Key bytes of the Delete key as a terminal sends them.
pub const DELETE_KEY: &[u8] = b"\x1b[3~";

/// Path of the picker binary built for this test run.
pub fn bin_path() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_ouro-terminal-picker"))
}

/// Write an executable script without holding a write descriptor in the test process
/// (a concurrent spawn would otherwise fail with "Text file busy").
pub fn write_exec(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    let mut child = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 0755 \"$1\"", "sh"])
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(body.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    path
}

const PTY_DRIVER: &str = r#"
import fcntl, os, pty, select, struct, subprocess, sys, termios, time

rows, cols = int(sys.argv[1]), int(sys.argv[2])
argc = int(sys.argv[3])
child_argv = sys.argv[4:4 + argc]
rest = sys.argv[4 + argc:]
envc = int(rest[0])
env = dict(pair.split("=", 1) for pair in rest[1:1 + envc])
steps = rest[1 + envc:]

master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
proc = subprocess.Popen(child_argv, stdin=slave, stdout=slave, stderr=slave, env=env,
                        close_fds=True, start_new_session=True)
os.close(slave)
buf = bytearray()

def pump(seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        r, _, _ = select.select([master], [], [], 0.02)
        if r:
            try:
                data = os.read(master, 4096)
            except OSError:
                return False
            if not data:
                return False
            buf.extend(data)
        elif proc.poll() is not None:
            return False
    return True

failed = None
cursor = 0
for step in steps:
    kind, _, value = step.partition(":")
    if kind == "expect":
        # Each expectation is searched after the previous match, so a text that was already on
        # an earlier screen does not satisfy a later step.
        want = bytes.fromhex(value)
        deadline = time.monotonic() + 5.0
        while buf.find(want, cursor) < 0 and time.monotonic() < deadline:
            if not pump(0.05):
                break
        found = buf.find(want, cursor)
        if found < 0:
            failed = "expected text not seen: " + want.decode("utf-8", "replace")
            break
        cursor = found + len(want)
    elif kind == "send":
        if proc.poll() is not None:
            failed = "child exited before input"
            break
        os.write(master, bytes.fromhex(value))
        pump(0.08)
    elif kind == "sleep":
        pump(int(value) / 1000.0)

deadline = time.monotonic() + (0.3 if failed else 5.0)
while time.monotonic() < deadline and proc.poll() is None:
    pump(0.05)
pump(0.1)
if proc.poll() is None:
    proc.kill()
    failed = failed or "child did not exit"
rc = proc.wait(timeout=5.0)
os.close(master)
sys.stdout.buffer.write(buf)
sys.stdout.buffer.flush()
if failed:
    sys.stderr.write("PTY-SCRIPT-FAILED: " + failed + "\n")
    sys.exit(97)
sys.exit(rc if rc >= 0 else 128 - rc)
"#;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Run `argv` in a PTY of `rows` x `cols` with exactly the environment `env`, following `steps`.
///
/// The returned output holds everything the child wrote to the terminal; the exit status is the
/// child's, or 97 when a script step failed (stderr then says which).
pub fn run_pty(
    argv: &[&str],
    env: &[(&str, String)],
    rows: u16,
    cols: u16,
    steps: &[Step<'_>],
) -> Output {
    let mut cmd = Command::new("/usr/bin/python3");
    cmd.args(["-I", "-c", PTY_DRIVER])
        .arg(rows.to_string())
        .arg(cols.to_string())
        .arg(argv.len().to_string())
        .args(argv)
        .arg(env.len().to_string());
    for (key, value) in env {
        cmd.arg(format!("{key}={value}"));
    }
    for step in steps {
        cmd.arg(match step {
            Step::Expect(text) => format!("expect:{}", hex(text.as_bytes())),
            Step::Send(bytes) => format!("send:{}", hex(bytes)),
            Step::Sleep(ms) => format!("sleep:{ms}"),
        });
    }
    cmd.output().expect("run python3 PTY driver")
}

/// The usual picker environment: fake programs first on `PATH`, a fake shell, no colour.
pub fn picker_env(fake_bin_dir: &Path, fake_shell: &Path) -> Vec<(&'static str, String)> {
    vec![
        ("PATH", format!("{}:/usr/bin:/bin", fake_bin_dir.display())),
        ("SHELL", fake_shell.display().to_string()),
        ("TERM", "xterm-256color".to_owned()),
        ("NO_COLOR", "1".to_owned()),
    ]
}

/// Lines of a file, or an empty list when the file does not exist.
pub fn lines_of(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| text.lines().map(ToOwned::to_owned).collect())
        .unwrap_or_default()
}

/// Wait up to `millis` for `path` to exist.
pub fn wait_for_file(path: &Path, millis: u64) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(millis);
    while std::time::Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    path.exists()
}
