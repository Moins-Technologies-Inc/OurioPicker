//! PICK-004: deleting an exited session from the picker (confirmation, cancel, refusal) and the
//! `zellij delete-session` invocation behind it.

mod pty_support;

use std::path::Path;

use ouro_terminal_picker::{
    Age, Choice, DeleteError, Key, Mode, Picker, RowDetails, Session, SessionName, SessionRow,
    SessionState, Step, delete_session, delete_session_command,
};
use pty_support::{lines_of, write_exec};
use tempfile::TempDir;

fn row(name: &str, state: SessionState) -> SessionRow {
    SessionRow {
        session: Session {
            name: SessionName::new(name).unwrap(),
            state,
        },
        details: RowDetails {
            age: Some(Age::from_secs(120)),
            ..RowDetails::default()
        },
    }
}

/// current, running, then two exited sessions.
fn sample() -> Picker {
    Picker::with_rows(
        vec![
            row("here", SessionState::Current),
            row("live", SessionState::Running),
            row("work", SessionState::Exited),
            row("older-work", SessionState::Exited),
        ],
        None,
    )
}

fn name(raw: &str) -> SessionName {
    SessionName::new(raw).unwrap()
}

fn on_work() -> Picker {
    let mut picker = sample();
    picker.handle(Key::Down);
    picker.handle(Key::Down);
    assert_eq!(picker.selected(), 2);
    picker
}

// ---- state machine -----------------------------------------------------------------------

#[test]
fn delete_on_an_exited_session_asks_first() {
    let mut picker = on_work();
    assert_eq!(picker.handle(Key::Delete), Step::Continue);
    assert_eq!(picker.mode(), Mode::ConfirmDelete);
    let lines = picker.render_lines(40, 10);
    assert_eq!(lines[0], "Delete this session?");
    assert!(lines.iter().any(|l| l.contains("work")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("y: yes")), "{lines:?}");
    // The question fits the smallest supported size.
    let small = picker.render_lines(20, 5);
    assert!(small.len() <= 5 && small.iter().all(|l| l.chars().count() <= 20));
    assert_eq!(small[0], "Delete this session?");
}

#[test]
fn the_letter_d_asks_like_the_delete_key() {
    let mut picker = on_work();
    assert_eq!(picker.handle(Key::Char('d')), Step::Continue);
    assert_eq!(picker.mode(), Mode::ConfirmDelete);
}

#[test]
fn yes_requests_the_deletion_of_exactly_the_selected_session() {
    for yes in ['y', 'Y'] {
        let mut picker = on_work();
        picker.handle(Key::Delete);
        assert_eq!(picker.handle(Key::Char(yes)), Step::Delete(name("work")));
        assert_eq!(picker.mode(), Mode::List);
        // Nothing is removed from the list until the caller reports the result.
        assert_eq!(picker.sessions().len(), 4);
    }
}

#[test]
fn a_finished_deletion_removes_the_row_and_says_so() {
    let mut picker = on_work();
    picker.handle(Key::Delete);
    assert_eq!(picker.handle(Key::Char('y')), Step::Delete(name("work")));
    picker.finish_delete(&name("work"), true);
    let left: Vec<&str> = picker.sessions().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(left, ["here", "live", "older-work"]);
    assert_eq!(picker.selected(), 2);
    assert_eq!(picker.notice(), Some("Session deleted."));
    let lines = picker.render_lines(60, 12);
    assert!(lines.iter().any(|l| l == "Session deleted."), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains(" work ")), "{lines:?}");
    // The next key clears the notice.
    picker.handle(Key::Up);
    assert_eq!(picker.notice(), None);
}

#[test]
fn a_failed_deletion_keeps_the_row_and_says_so() {
    let mut picker = on_work();
    picker.handle(Key::Delete);
    picker.handle(Key::Char('y'));
    picker.finish_delete(&name("work"), false);
    assert_eq!(picker.sessions().len(), 4);
    assert_eq!(picker.notice(), Some("Could not delete the session."));
}

#[test]
fn deleting_the_last_row_keeps_the_selection_inside_the_list() {
    let mut picker = Picker::with_rows(vec![row("only", SessionState::Exited)], None);
    picker.handle(Key::Delete);
    assert_eq!(picker.handle(Key::Char('y')), Step::Delete(name("only")));
    picker.finish_delete(&name("only"), true);
    assert!(picker.sessions().is_empty());
    assert_eq!(picker.selected(), 0);
    // New session and Plain shell remain.
    assert_eq!(picker.handle(Key::Down), Step::Continue);
    assert_eq!(picker.handle(Key::Enter), Step::Done(Choice::Shell));
}

#[test]
fn every_cancel_path_deletes_nothing() {
    for cancel in [
        Key::Char('n'),
        Key::Char('N'),
        Key::Esc,
        Key::Enter,
        Key::Backspace,
        Key::Up,
        Key::Down,
        Key::Delete,
        Key::Char('d'),
        Key::Char('x'),
        Key::Char(' '),
    ] {
        let mut picker = on_work();
        picker.handle(Key::Delete);
        assert_eq!(picker.handle(cancel), Step::Continue, "{cancel:?}");
        assert_eq!(picker.mode(), Mode::List, "{cancel:?}");
        assert_eq!(picker.sessions().len(), 4, "{cancel:?}");
        assert_eq!(picker.selected(), 2, "{cancel:?}");
    }
}

#[test]
fn ctrl_c_in_the_question_opens_the_shell_and_deletes_nothing() {
    let mut picker = on_work();
    picker.handle(Key::Delete);
    assert_eq!(picker.handle(Key::CtrlC), Step::Done(Choice::Shell));
    assert_eq!(picker.sessions().len(), 4);
}

#[test]
fn a_running_or_current_session_cannot_be_deleted() {
    for index in [0, 1] {
        for key in [Key::Delete, Key::Char('d')] {
            let mut picker = sample();
            for _ in 0..index {
                picker.handle(Key::Down);
            }
            assert_eq!(picker.handle(key), Step::Continue);
            assert_eq!(
                picker.mode(),
                Mode::List,
                "no question for a running session"
            );
            assert_eq!(
                picker.notice(),
                Some("Running sessions cannot be deleted here.")
            );
            // A following 'y' must not delete anything either.
            assert_eq!(picker.handle(Key::Char('y')), Step::Continue);
            assert_eq!(picker.sessions().len(), 4);
        }
    }
}

#[test]
fn delete_does_nothing_on_the_other_entries() {
    let mut rows = Vec::new();
    for i in 0..17 {
        rows.push(row(&format!("old-{i}"), SessionState::Exited));
    }
    // Entries after the 15 sessions: "older" (15), New session (16), Plain shell (17).
    for index in [15, 16, 17] {
        let mut picker = Picker::with_rows(rows.clone(), None);
        for _ in 0..index {
            picker.handle(Key::Down);
        }
        assert_eq!(picker.selected(), index);
        assert_eq!(picker.handle(Key::Delete), Step::Continue);
        assert_eq!(picker.mode(), Mode::List, "entry {index}");
        assert_eq!(picker.handle(Key::Char('y')), Step::Continue);
        assert_eq!(picker.sessions().len(), 17);
    }
}

#[test]
fn the_session_state_can_be_asked_by_name() {
    let picker = sample();
    assert_eq!(
        picker.session_state(&name("work")),
        Some(SessionState::Exited)
    );
    assert_eq!(
        picker.session_state(&name("live")),
        Some(SessionState::Running)
    );
    assert_eq!(picker.session_state(&name("absent")), None);
}

// ---- the zellij invocation ---------------------------------------------------------------

#[test]
fn delete_session_argv_is_the_validated_name_and_never_force() {
    let cmd = delete_session_command(Path::new("/usr/bin/zellij"), &name("work-1_a.b"));
    assert_eq!(cmd.get_program(), Path::new("/usr/bin/zellij"));
    let args: Vec<String> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["delete-session", "work-1_a.b"]);
}

#[test]
fn delete_session_runs_zellij_by_argv_and_reports_the_result() {
    let dir = TempDir::new().unwrap();
    let log = dir.path().join("calls.txt");
    let fake = write_exec(
        dir.path(),
        "zellij",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\necho 'Session: \"x\" successfully deleted.'\n\
             [ \"$2\" = refuse ] && exit 1\nexit 0\n",
            log.display()
        ),
    );
    assert!(delete_session(&fake, &name("work")).is_ok());
    let refused = delete_session(&fake, &name("refuse")).unwrap_err();
    assert!(
        matches!(refused, DeleteError::Failed { status: Some(1) }),
        "{refused:?}"
    );
    assert_eq!(
        lines_of(&log),
        ["delete-session work", "delete-session refuse"]
    );

    let missing = delete_session(&dir.path().join("no-such-zellij"), &name("work")).unwrap_err();
    assert!(matches!(missing, DeleteError::Spawn { .. }), "{missing:?}");
    // The error text never carries the session name.
    assert!(!refused.to_string().contains("refuse"), "{refused}");
}
