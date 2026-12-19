//! PICK-004 through the binary in a real pseudo-terminal: the options `--after-resurrect` and
//! `--new-when-empty`, the delete key, session rows from saved metadata, the smallest size.
//!
//! Only a fake `zellij` on `PATH` and the fixture cache directory are used.

mod pty_support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use pty_support::{
    DELETE_KEY, Step, bin_path, lines_of, picker_env, run_pty, wait_for_file, write_exec,
};
use tempfile::TempDir;

const TWO_SESSIONS: &str = "\
work [Created 2h 4m ago] (EXITED - attach to resurrect)
live [Created 5s ago] 
";

const FIXTURE_SESSIONS: &str = "\
t4-alpha [Created 5m 2s ago] (EXITED - attach to resurrect)
t4-beta [Created 7s ago] 
t4-weird [Created 1m 1s ago] (EXITED - attach to resurrect)
";

/// How the fake `zellij` answers `list-sessions`.
enum Listing<'a> {
    Sessions(&'a str),
    Empty,
    Fails,
}

struct Stage {
    dir: TempDir,
    shell: PathBuf,
    helper: PathBuf,
}

impl Stage {
    fn new(listing: &Listing<'_>, delete_exit: i32) -> Self {
        let dir = TempDir::new().unwrap();
        let p = |file: &str| dir.path().join(file).display().to_string();
        let list = match listing {
            Listing::Sessions(text) => {
                std::fs::write(dir.path().join("listing.txt"), text).unwrap();
                format!("/usr/bin/cat '{}'; exit 0", p("listing.txt"))
            }
            Listing::Empty => "echo 'No active zellij sessions found.' >&2; exit 1".to_owned(),
            Listing::Fails => "echo 'socket boom' >&2; exit 2".to_owned(),
        };
        write_exec(
            dir.path(),
            "zellij",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{calls}'\n\
                 if [ \"$1\" = list-sessions ]; then {list}; fi\n\
                 if [ \"$1\" = delete-session ]; then echo 'Session: deleted.'; exit {delete_exit}; fi\n\
                 if [ -e '{wait}' ]; then\n  n=0\n\
                 \x20 while [ ! -e '{started}' ] && [ \"$n\" -lt 60 ]; do\n\
                 \x20   /usr/bin/sleep 0.05\n    n=$((n + 1))\n  done\nfi\n\
                 if [ -e '{started}' ]; then echo started; else echo not-started; fi > '{seen}'\n\
                 if [ -e '{finished}' ]; then echo finished; else echo running; fi > '{state}'\n\
                 exit 0\n",
                calls = p("zellij-calls"),
                wait = p("wait-for-helper"),
                started = p("helper-started"),
                seen = p("helper-started-at-attach"),
                finished = p("helper-finished"),
                state = p("helper-state-at-attach"),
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
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n\
                 a=$(/usr/bin/readlink /proc/$$/fd/0)\nb=$(/usr/bin/readlink /proc/$$/fd/1)\n\
                 c=$(/usr/bin/readlink /proc/$$/fd/2)\nprintf '%s\\n' \"$a\" \"$b\" \"$c\" > '{}'\n\
                 : > '{}'\n/usr/bin/sleep 1\n: > '{}'\nexit 0\n",
                p("helper-argv"),
                p("helper-fds"),
                p("helper-started"),
                p("helper-finished"),
            ),
        );
        Self { dir, shell, helper }
    }

    /// Make the fake `zellij` client wait, at most 3 s, for the helper's `helper-started` file
    /// before it records whether the helper had started. A helper started before the client
    /// shows up within milliseconds; one started after the client ended never does.
    fn wait_for_helper(&self) {
        std::fs::write(self.path("wait-for-helper"), "").unwrap();
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn calls(&self) -> Vec<String> {
        lines_of(&self.path("zellij-calls"))
    }

    fn run_sized(
        &self,
        options: &[&str],
        extra_env: &[(&'static str, String)],
        rows: u16,
        cols: u16,
        steps: &[Step<'_>],
    ) -> Output {
        let mut argv = vec![bin_path().to_str().unwrap()];
        argv.extend_from_slice(options);
        let mut env = picker_env(self.dir.path(), &self.shell);
        env.extend(extra_env.iter().cloned());
        run_pty(&argv, &env, rows, cols, steps)
    }

    fn run(&self, options: &[&str], steps: &[Step<'_>]) -> Output {
        self.run_sized(options, &[], 24, 80, steps)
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

const LIST: &str = "list-sessions --no-formatting";
const ATTACH_WORK: &str = "attach --create work options --on-force-close detach";

// ---- --after-resurrect -------------------------------------------------------------------

#[test]
fn after_resurrect_starts_the_helper_for_an_exited_session_only() {
    let stage = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
    stage.wait_for_helper();
    let helper = stage.helper.to_str().unwrap();
    // Rows: `live` (running) first, then `work` (exited).
    let out = stage.run(
        &["--after-resurrect", helper],
        &[
            Step::Expect("Zellij sessions"),
            Step::Send(b"j"),
            Step::Send(b"\r"),
        ],
    );
    assert_ok(&out);
    // Attach without --force-run-commands; the helper had started before the client ended and
    // was still running then.
    assert_eq!(stage.calls(), [LIST, LIST, ATTACH_WORK]);
    assert_eq!(
        lines_of(&stage.path("helper-started-at-attach")),
        ["started"],
        "the helper was not started before the Zellij client ended"
    );
    assert_eq!(lines_of(&stage.path("helper-state-at-attach")), ["running"]);
    assert!(wait_for_file(&stage.path("helper-finished"), 5000));
    assert_eq!(
        lines_of(&stage.path("helper-argv")),
        ["start-held", "--session", "work"]
    );
    assert_eq!(
        lines_of(&stage.path("helper-fds")),
        ["/dev/null", "/dev/null", "/dev/null"]
    );
}

#[test]
fn after_resurrect_is_not_used_for_a_running_or_a_new_session() {
    let running = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
    let out = running.run(
        &["--after-resurrect", running.helper.to_str().unwrap()],
        &[Step::Expect("Zellij sessions"), Step::Send(b"\r")],
    );
    assert_ok(&out);
    assert_eq!(
        running.calls(),
        [
            LIST,
            LIST,
            "attach --create live options --on-force-close detach"
        ]
    );
    assert!(!wait_for_file(&running.path("helper-argv"), 400));

    let new = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
    let out = new.run(
        &["--after-resurrect", new.helper.to_str().unwrap()],
        &[
            Step::Expect("Zellij sessions"),
            Step::Send(b"n"),
            Step::Expect("New session name"),
            Step::Send(b"work\r"),
        ],
    );
    assert_ok(&out);
    assert_eq!(
        new.calls(),
        [LIST, "attach --create work options --on-force-close detach"]
    );
    assert!(!wait_for_file(&new.path("helper-argv"), 400));
}

#[test]
fn a_missing_helper_is_ignored_and_logged_without_the_session_name() {
    let listing = "zqxname [Created 3days ago] (EXITED - attach to resurrect)\n";
    let stage = Stage::new(&Listing::Sessions(listing), 0);
    let missing = stage.path("no-such-helper");
    let out = stage.run_sized(
        &["--after-resurrect", missing.to_str().unwrap()],
        &[("OURO_TERMINAL_PICKER_LOG", "debug".to_owned())],
        24,
        80,
        &[Step::Expect("Zellij sessions"), Step::Send(b"\r")],
    );
    assert_ok(&out);
    assert_eq!(
        stage.calls(),
        [
            LIST,
            LIST,
            "attach --create zqxname options --on-force-close detach"
        ]
    );
    // Everything after the terminal was restored is log output and the fake programs' output.
    let text = screen(&out);
    let after_restore = &text[text
        .rfind("\x1b[?1049l")
        .expect("left the alternate screen")..];
    assert!(
        after_restore
            .lines()
            .any(|l| l.contains("WARN") && l.contains("after-resurrect")),
        "{after_restore:?}"
    );
    assert!(
        after_restore.contains("choice launched"),
        "{after_restore:?}"
    );
    assert!(!after_restore.contains("zqxname"), "{after_restore:?}");
    assert!(
        !after_restore.contains("no-such-helper"),
        "{after_restore:?}"
    );
}

#[test]
fn without_the_option_an_exited_session_is_attached_as_before() {
    let stage = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
    let out = stage.run(
        &[],
        &[
            Step::Expect("Zellij sessions"),
            Step::Send(b"j"),
            Step::Send(b"\r"),
        ],
    );
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST, LIST, ATTACH_WORK]);
    assert!(!stage.path("helper-argv").exists());
}

// ---- --new-when-empty --------------------------------------------------------------------

#[test]
fn new_when_empty_starts_a_new_session_without_the_picker() {
    let stage = Stage::new(&Listing::Empty, 0);
    let out = stage.run(&["--new-when-empty"], &[]);
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST, "options --on-force-close detach"]);
    assert!(
        !screen(&out).contains("Zellij sessions"),
        "{}",
        screen(&out)
    );
    assert!(!stage.path("shell-ran").exists());
}

#[test]
fn without_new_when_empty_the_picker_is_shown_for_an_empty_list() {
    let stage = Stage::new(&Listing::Empty, 0);
    let out = stage.run(
        &[],
        &[
            Step::Expect("Zellij sessions"),
            Step::Expect("New session"),
            Step::Send(b"\x1b"),
        ],
    );
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST]);
    assert!(stage.path("shell-ran").exists());
}

#[test]
fn new_when_empty_still_asks_when_a_session_exists_or_the_listing_fails() {
    let some = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
    let out = some.run(
        &["--new-when-empty"],
        &[
            Step::Expect("Zellij sessions"),
            Step::Expect("work [exited]"),
            Step::Send(b"\x1b"),
        ],
    );
    assert_ok(&out);
    assert_eq!(some.calls(), [LIST]);
    assert!(some.path("shell-ran").exists());

    let failing = Stage::new(&Listing::Fails, 0);
    let out = failing.run(
        &["--new-when-empty"],
        &[
            Step::Expect("Could not list Zellij sessions"),
            Step::Send(b"\x1b"),
        ],
    );
    assert_ok(&out);
    assert_eq!(failing.calls(), [LIST]);
    assert!(failing.path("shell-ran").exists());
}

#[test]
fn new_when_empty_still_asks_when_every_listed_session_was_skipped() {
    // Sessions exist, but none has a name the picker shows (a space; an escape sequence; a
    // line break). That is not "no session": the picker comes up with its empty list.
    for listing in [
        "notes old [Created 9s ago] \n",
        "no\x1b[0mtes [Created 9s ago] (EXITED - attach to resurrect)\n",
        "x\nnotes [Created 9s ago] \n",
    ] {
        let stage = Stage::new(&Listing::Sessions(listing), 0);
        let out = stage.run(
            &["--new-when-empty"],
            &[
                Step::Expect("Zellij sessions"),
                Step::Expect("New session"),
                Step::Send(b"\x1b"),
            ],
        );
        assert_ok(&out);
        assert_eq!(stage.calls(), [LIST], "{listing:?}");
        assert!(stage.path("shell-ran").exists(), "{listing:?}");
        assert!(!screen(&out).contains("notes"), "{listing:?}");
    }
}

// ---- delete ------------------------------------------------------------------------------

#[test]
fn delete_with_yes_runs_zellij_delete_session_for_that_name() {
    for key in [DELETE_KEY, b"d".as_slice()] {
        let stage = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
        let out = stage.run(
            &[],
            &[
                Step::Expect("Zellij sessions"),
                Step::Send(b"j"),
                Step::Send(key),
                Step::Expect("Delete this session?"),
                Step::Expect("work"),
                Step::Send(b"y"),
                Step::Expect("Session deleted."),
                Step::Send(b"s"),
            ],
        );
        assert_ok(&out);
        assert_eq!(stage.calls(), [LIST, "delete-session work"]);
        assert!(stage.path("shell-ran").exists());
        // What `zellij delete-session` prints never reaches the terminal: the picker says
        // "Session deleted." itself; the fake prints Zellij's "Session: deleted.".
        let text = screen(&out);
        assert!(
            !text.contains("Session: deleted."),
            "{}",
            text.escape_debug()
        );
    }
}

#[test]
fn a_session_with_a_space_in_its_name_is_never_shown_or_deleted_as_another() {
    // Zellij accepts `notes old` as a name. Its line must not become a row called `notes`
    // (with the age of the other session), and delete must act on the real `notes` only.
    let listing = "\
notes old [Created 9s ago] (EXITED - attach to resurrect)
notes [Created 2s ago] (EXITED - attach to resurrect)
";
    let stage = Stage::new(&Listing::Sessions(listing), 0);
    let out = stage.run(
        &[],
        &[
            Step::Expect("> notes [exited] 2s"),
            Step::Send(b"d"),
            Step::Expect("Delete this session?"),
            Step::Send(b"y"),
            Step::Expect("Session deleted."),
            Step::Send(b"s"),
        ],
    );
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST, "delete-session notes"]);
    let text = screen(&out);
    assert!(!text.contains("notes old"), "{}", text.escape_debug());
    assert!(!text.contains("9s"), "{}", text.escape_debug());
}

#[test]
fn delete_cancelled_runs_nothing() {
    for cancel in [b"n".as_slice(), b"\x1b".as_slice(), b"\r".as_slice()] {
        let stage = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
        let out = stage.run(
            &[],
            &[
                Step::Expect("Zellij sessions"),
                Step::Send(b"j"),
                Step::Send(DELETE_KEY),
                Step::Expect("Delete this session?"),
                Step::Send(cancel),
                Step::Expect("Zellij sessions"),
                Step::Expect("work [exited]"),
                Step::Send(b"s"),
            ],
        );
        assert_ok(&out);
        assert_eq!(stage.calls(), [LIST], "cancel key {cancel:?}");
        assert!(stage.path("shell-ran").exists());
    }
}

#[test]
fn delete_is_refused_for_a_running_session() {
    let stage = Stage::new(&Listing::Sessions(TWO_SESSIONS), 0);
    let out = stage.run(
        &[],
        &[
            Step::Expect("Zellij sessions"),
            Step::Send(DELETE_KEY),
            Step::Expect("Running sessions cannot be deleted here."),
            Step::Send(b"y"),
            Step::Sleep(150),
            Step::Send(b"s"),
        ],
    );
    assert_ok(&out);
    assert_eq!(stage.calls(), [LIST]);
}

#[test]
fn a_failing_delete_is_reported_and_the_picker_goes_on() {
    let stage = Stage::new(&Listing::Sessions(TWO_SESSIONS), 1);
    let out = stage.run(
        &[],
        &[
            Step::Expect("Zellij sessions"),
            Step::Send(b"j"),
            Step::Send(b"d"),
            Step::Expect("Delete this session?"),
            Step::Send(b"y"),
            Step::Expect("Could not delete the session."),
            Step::Send(b"\r"),
        ],
    );
    assert_ok(&out);
    // The row is still there and still selected: Enter attaches to it.
    assert_eq!(
        stage.calls(),
        [LIST, "delete-session work", LIST, ATTACH_WORK]
    );
    let text = screen(&out);
    assert!(
        !text.contains("Session: deleted."),
        "{}",
        text.escape_debug()
    );
}

// ---- rows --------------------------------------------------------------------------------

fn fixture_cache() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cache")
        .display()
        .to_string()
}

#[test]
fn rows_show_saved_tab_count_and_directory_and_fall_back_to_name_and_age() {
    let stage = Stage::new(&Listing::Sessions(FIXTURE_SESSIONS), 0);
    let out = stage.run_sized(
        &[],
        &[("XDG_CACHE_HOME", fixture_cache())],
        24,
        80,
        &[
            Step::Expect("> t4-beta [running] 7s 1 tab"),
            Step::Expect("  t4-weird [exited] 1m"),
            Step::Expect("  t4-alpha [exited] 5m 3 tabs /srv/demo/work"),
            Step::Send(b"\x1b"),
        ],
    );
    assert_ok(&out);

    // No cache directory at all: every row is name and age.
    let bare = Stage::new(&Listing::Sessions(FIXTURE_SESSIONS), 0);
    let out = bare.run_sized(
        &[],
        &[("HOME", bare.dir.path().display().to_string())],
        24,
        80,
        &[
            Step::Expect("> t4-beta [running] 7s"),
            Step::Expect("  t4-alpha [exited] 5m"),
            Step::Send(b"\x1b"),
        ],
    );
    assert_ok(&out);
    assert!(!screen(&out).contains(" tab"), "{}", screen(&out));
}

#[test]
fn the_picker_works_at_twenty_by_five() {
    let stage = Stage::new(&Listing::Sessions(FIXTURE_SESSIONS), 0);
    let out = stage.run_sized(
        &[],
        &[("XDG_CACHE_HOME", fixture_cache())],
        5,
        20,
        &[
            Step::Expect("Zellij sessions"),
            // 22 characters with the age: it is dropped, the state stays.
            Step::Expect("> t4-beta [running]"),
            Step::Send(b"j"),
            Step::Send(b"j"),
            Step::Expect("> t4-alpha [exited]"),
            Step::Send(b"\r"),
        ],
    );
    assert_ok(&out);
    assert_eq!(
        stage.calls(),
        [
            LIST,
            LIST,
            "attach --create t4-alpha options --on-force-close detach"
        ]
    );
}

// ---- command line ------------------------------------------------------------------------

fn cli(args: &[&str]) -> Output {
    Command::new(bin_path())
        .args(args)
        .env_clear()
        .output()
        .unwrap()
}

#[test]
fn version_is_0_2_0() {
    let out = cli(&["--version"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "ouro-terminal-picker 0.2.0"
    );
}

#[test]
fn help_and_completions_list_the_new_options() {
    let help = cli(&["--help"]);
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout).into_owned();
    assert!(text.contains("--after-resurrect <PROGRAM>"), "{text}");
    assert!(text.contains("absolute path"), "{text}");
    assert!(text.contains("--new-when-empty"), "{text}");
    for shell in ["bash", "fish", "zsh"] {
        let out = cli(&["completions", shell]);
        assert!(out.status.success());
        let script = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(script.contains("after-resurrect"), "{shell}");
        assert!(script.contains("new-when-empty"), "{shell}");
    }
}

#[test]
fn the_new_options_are_refused_where_they_would_be_ignored() {
    // An empty program name.
    let empty = cli(&["--after-resurrect", ""]);
    assert_eq!(empty.status.code(), Some(2));
    // A missing value.
    assert_eq!(cli(&["--after-resurrect"]).status.code(), Some(2));
    // Together with a subcommand, which never shows the picker.
    for args in [
        ["--new-when-empty", "print-config", "--terminal", "rio"].as_slice(),
        ["--after-resurrect", "/x", "completions", "bash"].as_slice(),
        ["print-config", "--terminal", "rio", "--new-when-empty"].as_slice(),
    ] {
        let out = cli(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("absolute path"), "{args:?}: {err}");
    }
}

#[test]
fn after_resurrect_requires_an_absolute_path() {
    // A bare name would be looked up on PATH and a relative path depends on the directory the
    // terminal starts in: both are refused before anything runs.
    for value in [
        "ourio-hermes",
        "bin/ourio-hermes",
        "./ourio-hermes",
        "../ourio-hermes",
        "~/ourio-hermes",
    ] {
        let out = cli(&["--after-resurrect", value]);
        assert_eq!(out.status.code(), Some(2), "{value}");
        assert!(out.stdout.is_empty(), "{value}");
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains("--after-resurrect"), "{value}: {err}");
        assert!(err.contains("absolute path"), "{value}: {err}");
    }
}
