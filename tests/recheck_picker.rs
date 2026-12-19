//! The picker after a refused Enter (PICK-004): the new list, the highlight and the notice.

use ouro_terminal_picker::{
    AttachRefusal, Choice, Key, Mode, Picker, RefusedAttach, SessionName, Step, parse_session_rows,
};

fn picker(listing: &str) -> Picker {
    Picker::with_rows(parse_session_rows(listing), None)
}

fn refused(refusal: AttachRefusal, listing: &str) -> RefusedAttach {
    RefusedAttach {
        refusal,
        rows: parse_session_rows(listing),
        list_error: None,
    }
}

fn names(picker: &Picker) -> Vec<&str> {
    picker
        .sessions()
        .iter()
        .map(|session| session.name.as_str())
        .collect()
}

const THREE: &str = "a [Created 1s ago] \nb [Created 2s ago] \nc [Created 3s ago] \n";

#[test]
fn the_list_becomes_the_new_one_with_its_details_and_states() {
    let mut picker = picker(THREE);
    let now = "b [Created 5m ago] (EXITED - attach to resurrect)\nz [Created 9s ago] \n";
    picker.refuse_attach(refused(AttachRefusal::Gone, now));
    assert_eq!(names(&picker), ["z", "b"]);
    let lines = picker.render_lines(60, 10);
    assert_eq!(lines[1], "> z [running] 9s");
    assert_eq!(lines[2], "  b [exited] 5m");
    assert_eq!(
        lines.last().map(String::as_str),
        Some("That session is gone. The list was refreshed.")
    );
    // The notice lasts until the next key, like every notice.
    assert_eq!(picker.handle(Key::Down), Step::Continue);
    assert_eq!(picker.notice(), None);
}

#[test]
fn the_highlight_follows_its_session_or_keeps_its_place() {
    // `b` was highlighted and is still listed, now first: the highlight goes with it.
    let mut picker = picker(THREE);
    picker.handle(Key::Down);
    picker.refuse_attach(refused(
        AttachRefusal::StateChanged,
        "b [Created 2s ago] \nc [Created 3s ago] \n",
    ));
    assert_eq!(picker.selected(), 0);
    assert_eq!(
        picker.notice(),
        Some("That session changed. The list was refreshed.")
    );
    assert_eq!(
        picker.handle(Key::Enter),
        Step::Done(Choice::Attach(SessionName::new("b").unwrap()))
    );

    // `c` (third) is gone: the highlight stays third, which is now New session.
    let mut picker = self::picker(THREE);
    picker.handle(Key::Down);
    picker.handle(Key::Down);
    picker.refuse_attach(refused(
        AttachRefusal::Gone,
        "a [Created 1s ago] \nb [Created 2s ago] \n",
    ));
    assert_eq!(picker.selected(), 2);
    assert_eq!(picker.handle(Key::Enter), Step::Continue);
    assert_eq!(picker.mode(), Mode::NamePrompt);

    // Nothing is listed any more: the highlight moves up to the last entry there is.
    let mut picker = self::picker(THREE);
    picker.handle(Key::Down);
    picker.handle(Key::Down);
    picker.refuse_attach(refused(AttachRefusal::Gone, ""));
    assert!(picker.sessions().is_empty());
    assert_eq!(picker.selected(), 1);
    assert_eq!(picker.handle(Key::Enter), Step::Done(Choice::Shell));
}

#[test]
fn a_listing_that_failed_empties_the_list_and_shows_its_error() {
    let mut picker = picker(THREE);
    picker.refuse_attach(RefusedAttach {
        refusal: AttachRefusal::ListFailed,
        rows: Vec::new(),
        list_error: Some("socket boom".to_owned()),
    });
    assert!(picker.sessions().is_empty());
    assert_eq!(picker.list_error(), Some("socket boom"));
    let lines = picker.render_lines(60, 10);
    assert_eq!(lines[1], "Could not list Zellij sessions: socket boom");
    assert_eq!(lines[2], "> New session (n)");
    assert_eq!(
        lines.last().map(String::as_str),
        Some("Could not check the session. Nothing was opened.")
    );

    // A later listing that works again clears the error.
    picker.refuse_attach(refused(AttachRefusal::Gone, THREE));
    assert_eq!(picker.list_error(), None);
    assert_eq!(names(&picker), ["a", "b", "c"]);
}

#[test]
fn a_session_now_behind_the_older_entry_does_not_keep_the_highlight() {
    // Sixteen running sessions: fifteen are shown, `s15` is behind "Older (1 more)".
    let many: String = (0..16)
        .map(|n| format!("s{n:02} [Created {}s ago] \n", n + 1))
        .collect();
    let mut picker = picker("s15 [Created 16s ago] \n");
    picker.refuse_attach(refused(AttachRefusal::StateChanged, &many));
    assert_eq!(picker.sessions().len(), 16);
    assert!(!picker.is_expanded());
    // The highlight stayed on the first entry; it did not land on the "older" entry.
    assert_eq!(picker.selected(), 0);
    assert_eq!(
        picker.handle(Key::Enter),
        Step::Done(Choice::Attach(SessionName::new("s00").unwrap()))
    );
}
