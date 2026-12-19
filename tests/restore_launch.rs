//! PICK-004: attach without `--force-run-commands`, the `--after-resurrect` program and the
//! `--new-when-empty` rule, tested on the library functions with a fake `zellij` and a fake
//! helper program. The same paths through the binary are in `tests/pty_restore.rs`.

mod pty_support;

use std::path::{Path, PathBuf};

use ouro_terminal_picker::{
    Choice, SessionName, SessionState, after_resurrect_command, needs_after_resurrect,
    run_choice_with, should_skip_picker_when_empty, zellij_command, zellij_command_with,
};
use pty_support::{lines_of, wait_for_file, write_exec};
use tempfile::TempDir;

fn name(raw: &str) -> SessionName {
    SessionName::new(raw).unwrap()
}

/// What `zellij` is given to open the session `work`.
const ATTACH_WORK: [&str; 6] = [
    "attach",
    "--create",
    "work",
    "options",
    "--on-force-close",
    "detach",
];

fn args_of(cmd: &std::process::Command) -> Vec<String> {
    cmd.get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

struct Fakes {
    dir: TempDir,
    zellij: PathBuf,
    helper: PathBuf,
}

impl Fakes {
    /// A fake `zellij` that records its arguments and whether the helper had started and had
    /// finished while it (the client) ran, and a fake helper that records its arguments and
    /// standard streams, then stays alive for a second.
    ///
    /// When the file `wait-for-helper` exists, the fake `zellij` first waits, at most 3 s, for
    /// the helper's `helper-started` file: a helper that was started before the client shows
    /// up within milliseconds, one that is started after the client ended never does.
    fn new(helper_exit: i32) -> Self {
        let dir = TempDir::new().unwrap();
        let p = |file: &str| dir.path().join(file).display().to_string();
        let zellij = write_exec(
            dir.path(),
            "zellij",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{argv}'\n\
                 if [ -e '{wait}' ]; then\n  n=0\n\
                 \x20 while [ ! -e '{started}' ] && [ \"$n\" -lt 60 ]; do\n\
                 \x20   /usr/bin/sleep 0.05\n    n=$((n + 1))\n  done\nfi\n\
                 if [ -e '{started}' ]; then echo started; else echo not-started; fi > '{seen}'\n\
                 if [ -e '{finished}' ]; then echo finished; else echo running; fi > '{state}'\n\
                 exit 0\n",
                argv = p("zellij-argv"),
                wait = p("wait-for-helper"),
                started = p("helper-started"),
                seen = p("helper-started-at-attach"),
                finished = p("helper-finished"),
                state = p("helper-state-at-attach"),
            ),
        );
        let helper = write_exec(
            dir.path(),
            "fake-helper",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n\
                 a=$(/usr/bin/readlink /proc/$$/fd/0)\nb=$(/usr/bin/readlink /proc/$$/fd/1)\n\
                 c=$(/usr/bin/readlink /proc/$$/fd/2)\nprintf '%s\\n' \"$a\" \"$b\" \"$c\" > '{}'\n\
                 : > '{}'\n/usr/bin/sleep 1\n: > '{}'\nexit {helper_exit}\n",
                p("helper-argv"),
                p("helper-fds"),
                p("helper-started"),
                p("helper-finished"),
            ),
        );
        Self {
            dir,
            zellij,
            helper,
        }
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn run(&self, choice: &Choice, hook: Option<&Path>) -> i32 {
        // The fake zellij always exits 0, so the shell fallback (an exec) is never reached.
        run_choice_with(choice, &self.zellij, Path::new("/bin/false"), hook).unwrap()
    }
}

// ---- attach argv -------------------------------------------------------------------------

#[test]
fn attach_never_asks_zellij_to_run_the_saved_commands() {
    // Attaching to an exited session resurrects it. Without `--force-run-commands` (`-f`) every
    // restored command pane waits for Enter; the picker must never pass that flag.
    for raw in ["work", "f", "force-run-commands", "a.b_c-1"] {
        for cmd in [
            zellij_command(&Choice::Attach(name(raw))).unwrap(),
            zellij_command_with(Path::new("/usr/bin/zellij"), &Choice::Attach(name(raw))).unwrap(),
        ] {
            let args = args_of(&cmd);
            assert_eq!(
                args,
                [
                    "attach",
                    "--create",
                    raw,
                    "options",
                    "--on-force-close",
                    "detach"
                ]
            );
            assert!(
                !args
                    .iter()
                    .any(|a| a == "--force-run-commands" || a == "-f"),
                "{args:?}"
            );
        }
    }
}

#[test]
fn the_launched_attach_has_no_force_flag_with_or_without_the_helper() {
    let fakes = Fakes::new(0);
    for hook in [None, Some(fakes.helper.as_path())] {
        assert_eq!(fakes.run(&Choice::Attach(name("work")), hook), 0);
        assert_eq!(lines_of(&fakes.path("zellij-argv")), ATTACH_WORK);
    }
    assert!(wait_for_file(&fakes.path("helper-finished"), 5000));
}

// ---- --after-resurrect -------------------------------------------------------------------

#[test]
fn after_resurrect_argv_is_start_held_with_the_session_name() {
    let cmd = after_resurrect_command(Path::new("/opt/ourio/ourio-hermes"), &name("work-1"));
    assert_eq!(cmd.get_program(), Path::new("/opt/ourio/ourio-hermes"));
    assert_eq!(args_of(&cmd), ["start-held", "--session", "work-1"]);
}

#[test]
fn only_an_attach_to_an_exited_session_needs_the_helper() {
    let attach = Choice::Attach(name("work"));
    assert!(needs_after_resurrect(&attach, Some(SessionState::Exited)));
    assert!(!needs_after_resurrect(&attach, Some(SessionState::Running)));
    assert!(!needs_after_resurrect(&attach, Some(SessionState::Current)));
    assert!(!needs_after_resurrect(&attach, None));
    for other in [
        Choice::Create(None),
        Choice::Create(Some(name("work"))),
        Choice::Shell,
    ] {
        assert!(!needs_after_resurrect(&other, Some(SessionState::Exited)));
    }
}

#[test]
fn the_helper_starts_before_the_client_with_null_streams_and_is_not_waited_for() {
    let fakes = Fakes::new(0);
    std::fs::write(fakes.path("wait-for-helper"), "").unwrap();
    assert_eq!(
        fakes.run(&Choice::Attach(name("work")), Some(&fakes.helper)),
        0
    );
    // The call has returned (the client ran and ended) while the helper is still alive.
    assert!(
        !fakes.path("helper-finished").exists(),
        "the helper was waited for"
    );
    // The helper had started before the client ended, and was still running then.
    assert_eq!(
        lines_of(&fakes.path("helper-started-at-attach")),
        ["started"],
        "the helper was not started before the Zellij client ended"
    );
    assert_eq!(lines_of(&fakes.path("helper-state-at-attach")), ["running"]);

    assert!(wait_for_file(&fakes.path("helper-finished"), 5000));
    assert_eq!(
        lines_of(&fakes.path("helper-argv")),
        ["start-held", "--session", "work"]
    );
    assert_eq!(
        lines_of(&fakes.path("helper-fds")),
        ["/dev/null", "/dev/null", "/dev/null"]
    );
}

#[test]
fn the_helper_never_starts_for_a_new_session_or_the_shell_path() {
    let fakes = Fakes::new(0);
    for choice in [Choice::Create(None), Choice::Create(Some(name("work")))] {
        assert_eq!(fakes.run(&choice, Some(&fakes.helper)), 0);
    }
    assert!(!wait_for_file(&fakes.path("helper-started"), 400));
    assert!(!fakes.path("helper-argv").exists());
}

#[test]
fn a_helper_that_fails_or_does_not_exist_changes_nothing() {
    let failing = Fakes::new(9);
    assert_eq!(
        failing.run(&Choice::Attach(name("work")), Some(&failing.helper)),
        0
    );
    assert_eq!(lines_of(&failing.path("zellij-argv")), ATTACH_WORK);
    assert!(wait_for_file(&failing.path("helper-finished"), 5000));

    let absent = Fakes::new(0);
    for missing in [
        absent.path("no-such-program"),
        PathBuf::from("no-such-program-on-path-xyz"),
        absent.dir.path().to_path_buf(),
    ] {
        assert_eq!(absent.run(&Choice::Attach(name("work")), Some(&missing)), 0);
        assert_eq!(lines_of(&absent.path("zellij-argv")), ATTACH_WORK);
    }
    assert!(!absent.path("helper-argv").exists());
}

#[test]
fn a_program_that_is_not_an_absolute_path_is_never_started() {
    let fakes = Fakes::new(0);
    // A relative path that does lead to the fake helper from the current directory.
    let cwd = std::env::current_dir().unwrap();
    let mut relative = PathBuf::new();
    for _ in cwd.components().skip(1) {
        relative.push("..");
    }
    relative.push(
        fakes
            .helper
            .canonicalize()
            .unwrap()
            .strip_prefix("/")
            .unwrap(),
    );
    assert!(relative.is_relative() && relative.is_file(), "{relative:?}");

    assert_eq!(fakes.run(&Choice::Attach(name("work")), Some(&relative)), 0);
    assert_eq!(lines_of(&fakes.path("zellij-argv")), ATTACH_WORK);
    assert!(!wait_for_file(&fakes.path("helper-started"), 400));
    assert!(!fakes.path("helper-argv").exists());
}

// ---- --new-when-empty --------------------------------------------------------------------

#[test]
fn the_picker_is_skipped_only_with_the_option_and_a_listing_that_is_empty() {
    assert!(should_skip_picker_when_empty(true, Some(0)));
    // Sessions exist: always ask.
    assert!(!should_skip_picker_when_empty(true, Some(1)));
    assert!(!should_skip_picker_when_empty(true, Some(40)));
    // The listing failed: it is not known that nothing exists, so the picker shows the error.
    assert!(!should_skip_picker_when_empty(true, None));
    // Without the option nothing changes.
    for count in [None, Some(0), Some(1)] {
        assert!(!should_skip_picker_when_empty(false, count));
    }
}
