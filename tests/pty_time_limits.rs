//! PICK-004: a `zellij` that does not answer. The session listing and `zellij delete-session`
//! each have a time limit of 5 s; after it the child is ended, the picker reports the failure
//! in its usual error style and goes on, and the terminal is back in its normal mode when the
//! next program runs.
//!
//! Only a fake `zellij` on `PATH` is used.

mod pty_support;

use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

use pty_support::{Step, bin_path, lines_of, picker_env, run_pty, write_exec};
use tempfile::TempDir;

const LISTING: &str = "work [Created 2h 4m ago] (EXITED - attach to resurrect)\n";
const LIST: &str = "list-sessions --no-formatting";
const ATTACH_WORK: &str = "attach --create work options --on-force-close detach";

/// Which call of the fake `zellij` never returns on its own (it sleeps for 20 s).
enum Hangs {
    Listing,
    Delete,
}

struct Stage {
    dir: TempDir,
    shell: PathBuf,
}

impl Stage {
    /// A fake `zellij` that records its calls, the process id of the call that hangs, and the
    /// terminal settings it sees on any other call; and a fake shell that records the settings.
    fn new(hangs: &Hangs) -> Self {
        let dir = TempDir::new().unwrap();
        let p = |file: &str| dir.path().join(file).display().to_string();
        std::fs::write(dir.path().join("listing.txt"), LISTING).unwrap();
        let hang = format!("echo $$ > '{}'; exec /usr/bin/sleep 20", p("hung-pid"));
        let (list, delete) = match hangs {
            Hangs::Listing => (hang, "exit 0".to_owned()),
            Hangs::Delete => (format!("/usr/bin/cat '{}'; exit 0", p("listing.txt")), hang),
        };
        write_exec(
            dir.path(),
            "zellij",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{calls}'\n\
                 if [ \"$1\" = list-sessions ]; then {list}; fi\n\
                 if [ \"$1\" = delete-session ]; then {delete}; fi\n\
                 /usr/bin/stty -a > '{tty}' 2>&1\nexit 0\n",
                calls = p("zellij-calls"),
                tty = p("tty-state"),
            ),
        );
        let shell = write_exec(
            dir.path(),
            "fake-shell",
            &format!(
                "#!/bin/sh\n/usr/bin/stty -a > '{}' 2>&1\n: > '{}'\nexit 0\n",
                p("tty-state"),
                p("shell-ran"),
            ),
        );
        Self { dir, shell }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn calls(&self) -> Vec<String> {
        lines_of(&self.path("zellij-calls"))
    }

    fn run(&self, options: &[&str], steps: &[Step<'_>]) -> Output {
        let mut argv = vec![bin_path().to_str().unwrap()];
        argv.extend_from_slice(options);
        let env = picker_env(self.dir.path(), &self.shell);
        run_pty(&argv, &env, 24, 80, steps)
    }

    /// The call that hung was ended by the picker: its process no longer exists. Left alone it
    /// would sleep on for 20 s, long after the picker is gone.
    fn assert_hung_call_was_ended(&self) {
        let pid = lines_of(&self.path("hung-pid"));
        assert_eq!(
            pid.len(),
            1,
            "the fake zellij did not reach its hanging call"
        );
        assert!(
            !Path::new("/proc").join(&pid[0]).exists(),
            "the zellij call that hung is still running"
        );
    }

    /// The program that ran after the picker saw a terminal in its normal mode (line input and
    /// echo on), not the raw mode the picker uses.
    fn assert_terminal_was_restored(&self) {
        let state = std::fs::read_to_string(self.path("tty-state")).unwrap();
        let has = |flag: &str| state.split([' ', ';', '\n']).any(|word| word == flag);
        assert!(has("icanon") && has("echo"), "{state}");
    }
}

fn assert_ok(out: &Output) {
    assert!(
        out.status.success(),
        "status {:?}\nstderr: {}\nscreen: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout).escape_debug()
    );
}

#[test]
fn a_listing_that_hangs_ends_at_its_time_limit_and_the_picker_shows_the_error() {
    let stage = Stage::new(&Hangs::Listing);
    let started = Instant::now();
    let out = stage.run(
        &[],
        &[
            // The limit is 5 s; an expectation waits at most 5 s from its own start.
            Step::Sleep(1500),
            Step::Expect("Could not list Zellij sessions: "),
            Step::Expect("New session"),
            Step::Send(b"\x1b"),
        ],
    );
    assert_ok(&out);
    assert!(started.elapsed() < Duration::from_secs(15));
    let screen = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(screen.contains("did not finish within 5s"), "{screen:?}");
    assert_eq!(stage.calls(), [LIST]);
    assert!(stage.path("shell-ran").exists());
    stage.assert_hung_call_was_ended();
    stage.assert_terminal_was_restored();
}

#[test]
fn with_new_when_empty_a_listing_that_hangs_still_shows_the_picker() {
    // It is not known that no session exists, so nothing is started without asking.
    let stage = Stage::new(&Hangs::Listing);
    let out = stage.run(
        &["--new-when-empty"],
        &[
            Step::Sleep(1500),
            Step::Expect("Could not list Zellij sessions: "),
            Step::Send(b"s"),
        ],
    );
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST]);
    assert!(stage.path("shell-ran").exists());
    stage.assert_hung_call_was_ended();
}

#[test]
fn a_delete_that_hangs_ends_at_its_time_limit_and_the_picker_goes_on() {
    let stage = Stage::new(&Hangs::Delete);
    let started = Instant::now();
    let out = stage.run(
        &[],
        &[
            Step::Expect("> work [exited] 2h"),
            Step::Send(b"d"),
            Step::Expect("Delete this session?"),
            Step::Send(b"y"),
            Step::Sleep(1500),
            Step::Expect("Could not delete the session."),
            Step::Send(b"\r"),
        ],
    );
    assert_ok(&out);
    assert!(started.elapsed() < Duration::from_secs(15));
    // The row is still there and the picker still reads keys: Enter attaches to it.
    assert_eq!(
        stage.calls(),
        [LIST, "delete-session work", LIST, ATTACH_WORK]
    );
    stage.assert_hung_call_was_ended();
    // The fake zellij ran as the attach client after the picker: the terminal was not raw.
    stage.assert_terminal_was_restored();
}
