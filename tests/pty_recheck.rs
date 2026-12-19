//! The check between Enter on a session row and the attach (PICK-004), through the binary in a
//! real pseudo-terminal.
//!
//! Zellij 0.46.1 takes the name given to `zellij attach <name>` as the start of a name when no
//! running session has exactly that name. So the picker lists the sessions again when Enter is
//! pressed on a row and opens the session only when the new listing still has that exact name
//! in the state the row showed.
//!
//! Only a fake `zellij` on `PATH` is used. Its answer to `list-sessions` can differ from one
//! call to the next: call `n` prints the file `list.<n>`, or `list.last` when there is none.

mod pty_support;

use std::path::PathBuf;
use std::process::Output;

use pty_support::{Step, bin_path, lines_of, picker_env, run_pty, wait_for_file, write_exec};
use tempfile::TempDir;

const LIST: &str = "list-sessions --no-formatting";
const ATTACH_FOO: &str = "attach --create foo options --on-force-close detach";
const GONE: &str = "That session is gone.";
const CHANGED: &str = "That session changed.";
const NOT_CHECKED: &str = "Could not check the session.";

const FOO_AND_FOOBAR: &str = "foo [Created 5s ago] \nfoobar [Created 9s ago] \n";
const FOOBAR: &str = "foobar [Created 9s ago] \n";
const FOO_EXITED_AND_FOOBAR: &str =
    "foo [Created 2h ago] (EXITED - attach to resurrect)\nfoobar [Created 9s ago] \n";

struct Stage {
    dir: TempDir,
    shell: PathBuf,
    helper: PathBuf,
}

impl Stage {
    /// A stage whose fake `zellij` answers the first listing with `first` and every later one
    /// with `later`. A text that starts with `FAIL` makes that listing fail.
    fn new(first: &str, later: &str) -> Self {
        let dir = TempDir::new().unwrap();
        let p = |file: &str| dir.path().join(file).display().to_string();
        std::fs::write(dir.path().join("list.1"), first).unwrap();
        std::fs::write(dir.path().join("list.last"), later).unwrap();
        write_exec(
            dir.path(),
            "zellij",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{calls}'\n\
                 if [ \"$1\" = list-sessions ]; then\n\
                 \x20 n=$(/usr/bin/cat '{count}' 2>/dev/null || echo 0)\n\
                 \x20 n=$((n + 1))\n\
                 \x20 echo \"$n\" > '{count}'\n\
                 \x20 f='{dir}'/list.$n\n\
                 \x20 [ -e \"$f\" ] || f='{dir}'/list.last\n\
                 \x20 if [ \"$(/usr/bin/head -c 4 \"$f\")\" = FAIL ]; then\n\
                 \x20   echo 'socket boom' >&2\n    exit 2\n  fi\n\
                 \x20 /usr/bin/cat \"$f\"\n  exit 0\nfi\n\
                 if [ -e '{started}' ]; then echo started; else echo not-started; fi > '{seen}'\n\
                 exit 0\n",
                calls = p("zellij-calls"),
                count = p("count"),
                dir = dir.path().display(),
                started = p("helper-started"),
                seen = p("helper-at-attach"),
            ),
        );
        let shell = write_exec(
            dir.path(),
            "fake-shell",
            &format!("#!/bin/sh\n: > '{}'\nexit 0\n", p("shell-ran")),
        );
        let helper = write_exec(
            dir.path(),
            "fake-helper",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n: > '{}'\nexit 0\n",
                p("helper-argv"),
                p("helper-started"),
            ),
        );
        Self { dir, shell, helper }
    }

    /// The answer to listing number `n`, when it is neither the first nor the last one.
    fn listing(&self, n: u32, text: &str) {
        std::fs::write(self.path(&format!("list.{n}")), text).unwrap();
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

    fn with_helper(&self, steps: &[Step<'_>]) -> Output {
        self.run(&["--after-resurrect", self.helper.to_str().unwrap()], steps)
    }

    fn assert_helper_was_not_started(&self) {
        assert!(
            !wait_for_file(&self.path("helper-argv"), 400),
            "the helper was started: {:?}",
            lines_of(&self.path("helper-argv"))
        );
    }
}

fn screen(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn assert_ok(out: &Output) {
    assert!(
        out.status.success(),
        "status {:?}\nstderr: {}\nscreen: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr),
        screen(out).escape_debug()
    );
}

#[test]
fn a_row_that_is_gone_at_enter_is_not_opened_while_a_longer_name_runs() {
    // `zellij attach foo` would attach to `foobar` here: nothing else starts with `foo`.
    let stage = Stage::new(FOO_AND_FOOBAR, FOOBAR);
    let out = stage.run(
        &[],
        &[
            Step::Expect("> foo [running]"),
            Step::Send(b"\r"),
            Step::Expect(GONE),
            Step::Send(b"s"),
        ],
    );
    assert_ok(&out);
    // Listed at the start and again at Enter; Zellij was asked nothing else.
    assert_eq!(stage.calls(), [LIST, LIST]);
    assert!(stage.path("shell-ran").exists());
    // The picker went on with the new list: one session row, `foobar`, now highlighted.
    let after = screen(&out);
    let after = after.rsplit_once(GONE).map_or("", |(before, _)| before);
    let last_frame = after.rsplit_once("Zellij sessions").map_or("", |(_, f)| f);
    assert!(last_frame.contains("> foobar [running]"), "{last_frame:?}");
    assert!(!last_frame.contains("foo [running]"), "{last_frame:?}");
}

#[test]
fn the_helper_is_not_started_for_an_exited_row_that_is_gone_at_enter() {
    let stage = Stage::new(FOO_EXITED_AND_FOOBAR, FOOBAR);
    // Rows: `foobar` (running) first, then `foo` (exited).
    let out = stage.with_helper(&[
        Step::Expect("foo [exited]"),
        Step::Send(b"j"),
        Step::Send(b"\r"),
        Step::Expect(GONE),
        Step::Send(b"s"),
    ]);
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST, LIST]);
    stage.assert_helper_was_not_started();
    assert!(stage.path("shell-ran").exists());
}

#[test]
fn a_row_whose_state_changed_is_not_opened_and_the_new_state_is_shown() {
    // Shown as exited; by Enter another client has resurrected it.
    let stage = Stage::new(FOO_EXITED_AND_FOOBAR, FOO_AND_FOOBAR);
    let out = stage.with_helper(&[
        Step::Expect("foo [exited]"),
        Step::Send(b"j"),
        Step::Send(b"\r"),
        Step::Expect(CHANGED),
        Step::Send(b"\r"),
    ]);
    assert_ok(&out);
    // The first Enter opened nothing. The second, on the row as it is now, attached, and the
    // helper stayed out of it: the session is a running one.
    assert_eq!(stage.calls(), [LIST, LIST, LIST, ATTACH_FOO]);
    assert_eq!(lines_of(&stage.path("helper-at-attach")), ["not-started"]);
    stage.assert_helper_was_not_started();
    // The frame with the notice shows the row as it is now, still highlighted.
    let text = screen(&out);
    let before_notice = text.rsplit_once(CHANGED).map_or("", |(before, _)| before);
    let frame = before_notice
        .rsplit_once("Zellij sessions")
        .map_or("", |(_, frame)| frame);
    assert!(frame.contains("> foo [running]"), "{frame:?}");
    assert!(!frame.contains("[exited]"), "{frame:?}");
}

#[test]
fn a_running_row_that_has_exited_by_enter_is_not_opened() {
    let stage = Stage::new(FOO_AND_FOOBAR, FOO_EXITED_AND_FOOBAR);
    let out = stage.with_helper(&[
        Step::Expect("> foo [running]"),
        Step::Send(b"\r"),
        Step::Expect(CHANGED),
        Step::Send(b"s"),
    ]);
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST, LIST]);
    stage.assert_helper_was_not_started();
}

#[test]
fn a_second_listing_that_fails_opens_nothing_and_shows_the_error() {
    let stage = Stage::new(FOO_EXITED_AND_FOOBAR, "FAIL");
    let out = stage.with_helper(&[
        Step::Expect("foo [exited]"),
        Step::Send(b"j"),
        Step::Send(b"\r"),
        Step::Expect("Could not list Zellij sessions: zellij list-sessions failed"),
        Step::Expect(NOT_CHECKED),
        Step::Send(b"s"),
    ]);
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST, LIST]);
    stage.assert_helper_was_not_started();
    assert!(stage.path("shell-ran").exists());
}

#[test]
fn a_row_that_is_still_listed_is_opened_beside_a_longer_running_name() {
    let running = Stage::new(FOO_AND_FOOBAR, FOO_AND_FOOBAR);
    let out = running.with_helper(&[Step::Expect("> foo [running]"), Step::Send(b"\r")]);
    assert_ok(&out);
    assert_eq!(running.calls(), [LIST, LIST, ATTACH_FOO]);
    running.assert_helper_was_not_started();

    let exited = Stage::new(FOO_EXITED_AND_FOOBAR, FOO_EXITED_AND_FOOBAR);
    let out = exited.with_helper(&[
        Step::Expect("foo [exited]"),
        Step::Send(b"j"),
        Step::Send(b"\r"),
    ]);
    assert_ok(&out);
    assert_eq!(exited.calls(), [LIST, LIST, ATTACH_FOO]);
    assert!(wait_for_file(&exited.path("helper-argv"), 5000));
    assert_eq!(
        lines_of(&exited.path("helper-argv")),
        ["start-held", "--session", "foo"]
    );
}

#[test]
fn the_sessions_are_listed_again_only_when_enter_is_pressed_on_a_session_row() {
    // Moving, the name prompt, New session and Plain shell never list a second time.
    let stage = Stage::new(FOO_AND_FOOBAR, "FAIL");
    let out = stage.run(
        &[],
        &[
            Step::Expect("> foo [running]"),
            Step::Send(b"j"),
            Step::Send(b"k"),
            Step::Send(b"n"),
            Step::Expect("New session name"),
            Step::Send(b"\x1b"),
            Step::Sleep(150),
            Step::Send(b"s"),
        ],
    );
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST]);

    let stage = Stage::new(FOO_AND_FOOBAR, "FAIL");
    let out = stage.run(
        &[],
        &[
            Step::Expect("> foo [running]"),
            Step::Send(b"n"),
            Step::Expect("New session name"),
            Step::Send(b"\r"),
        ],
    );
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST, "options --on-force-close detach"]);
}

#[test]
fn a_later_listing_decides_each_time_enter_is_pressed() {
    // Gone at the first Enter, back at the second.
    let stage = Stage::new(FOO_AND_FOOBAR, FOO_AND_FOOBAR);
    stage.listing(2, FOOBAR);
    stage.listing(3, FOOBAR);
    let out = stage.run(
        &[],
        &[
            Step::Expect("> foo [running]"),
            Step::Send(b"\r"),
            Step::Expect(GONE),
            // The list now holds `foobar` only; Enter opens that row, checked like any other.
            Step::Send(b"\r"),
        ],
    );
    assert_ok(&out);
    assert_eq!(
        stage.calls(),
        [
            LIST,
            LIST,
            LIST,
            "attach --create foobar options --on-force-close detach"
        ]
    );
}
