//! PICK-004: where a session name ends on a line of `zellij list-sessions --no-formatting`.
//!
//! Zellij accepts session names that the picker does not (a space, for example). Such a
//! session must never be shown, attached to or deleted under the name of another session: its
//! line is skipped, in both parsers.

use ouro_terminal_picker::{
    Age, Key, Picker, Session, SessionName, SessionRow, SessionState, Step, parse_session_rows,
    parse_sessions,
};

/// The listing of the review: an older session whose name starts with the whole name of a
/// newer one, followed by a space.
const SPACE_AND_PREFIX: &str = "\
notes old [Created 9s ago] (EXITED - attach to resurrect)
notes [Created 2s ago] (EXITED - attach to resurrect)
";

fn row_summary(rows: &[SessionRow]) -> Vec<(&str, SessionState, Option<Age>)> {
    rows.iter()
        .map(|r| (r.session.name.as_str(), r.session.state, r.details.age))
        .collect()
}

fn session_summary(sessions: &[Session]) -> Vec<(&str, SessionState)> {
    sessions
        .iter()
        .map(|s| (s.name.as_str(), s.state))
        .collect()
}

#[test]
fn a_name_with_a_space_never_becomes_the_session_named_by_its_first_word() {
    let rows = parse_session_rows(SPACE_AND_PREFIX);
    // One row, and its age is the one of the session called `notes` (2 s), not the 9 s of the
    // session called `notes old`.
    assert_eq!(
        row_summary(&rows),
        [("notes", SessionState::Exited, Some(Age::from_secs(2)))]
    );
    assert_eq!(
        session_summary(&parse_sessions(SPACE_AND_PREFIX)),
        [("notes", SessionState::Exited)]
    );
}

#[test]
fn the_state_of_a_row_is_the_one_of_its_own_session() {
    // `notes old` is exited, `notes` is running: the row must not say `notes` is exited.
    let listing = "\
notes old [Created 9s ago] (EXITED - attach to resurrect)
notes [Created 2s ago] 
";
    assert_eq!(
        row_summary(&parse_session_rows(listing)),
        [("notes", SessionState::Running, Some(Age::from_secs(2)))]
    );
    assert_eq!(
        session_summary(&parse_sessions(listing)),
        [("notes", SessionState::Running)]
    );
}

#[test]
fn a_session_whose_name_is_not_a_valid_session_name_is_not_shown() {
    for listing in [
        "notes old [Created 9s ago] (EXITED - attach to resurrect)\n",
        "notes old [Created 9s ago] \n",
        "notes old [Created 9s ago] (current)\n",
        "notes\told [Created 9s ago] \n",
        "notes  [Created 9s ago] \n",
        " notes [Created 9s ago] \n",
        "notes (EXITED - attach to resurrect) [Created 9s ago] \n",
        "caf\u{e9} [Created 9s ago] \n",
        " [Created 9s ago] \n",
        "[Created 9s ago] \n",
    ] {
        assert!(parse_session_rows(listing).is_empty(), "{listing:?}");
        assert!(parse_sessions(listing).is_empty(), "{listing:?}");
    }
}

#[test]
fn the_last_created_marker_of_a_line_ends_the_name() {
    // A session may be called `notes [Created 1s ago] (EXITED - attach to resurrect)`: the
    // text Zellij appends starts at the last ` [Created `, so that line names no valid session.
    let listing = "\
notes [Created 1s ago] (EXITED - attach to resurrect) [Created 5s ago] 
notes [Created 7s ago] 
";
    assert_eq!(
        row_summary(&parse_session_rows(listing)),
        [("notes", SessionState::Running, Some(Age::from_secs(7)))]
    );
    assert_eq!(
        session_summary(&parse_sessions(listing)),
        [("notes", SessionState::Running)]
    );
}

#[test]
fn the_first_line_of_a_name_gives_both_its_state_and_its_age() {
    let listing = "\
good [Created 4s ago] 
good [Created 5s ago] (EXITED - attach to resurrect)
";
    assert_eq!(
        row_summary(&parse_session_rows(listing)),
        [("good", SessionState::Running, Some(Age::from_secs(4)))]
    );
    let listing = "\
good [Created 3h ago] (EXITED - attach to resurrect)
good [Created 5s ago] (EXITED - attach to resurrect)
";
    assert_eq!(
        row_summary(&parse_session_rows(listing)),
        [("good", SessionState::Exited, Some(Age::from_secs(3 * 3600)))]
    );
}

#[test]
fn a_line_without_the_created_marker_is_a_name_and_at_most_a_state() {
    // Zellij 0.46.1 always prints `[Created ... ago]`. A line without it is read as the name
    // alone, followed by nothing or by one of the two state texts; anything else is skipped.
    let listing = "\
plain
odd (EXITED - attach to resurrect)
cur (current)
notes old
notes old (EXITED - attach to resurrect)
notes (unknown state)
";
    assert_eq!(
        row_summary(&parse_session_rows(listing)),
        [
            ("plain", SessionState::Running, None),
            ("cur", SessionState::Current, None),
            ("odd", SessionState::Exited, None),
        ]
    );
    assert_eq!(
        session_summary(&parse_sessions(listing)),
        [
            ("plain", SessionState::Running),
            ("cur", SessionState::Current),
            ("odd", SessionState::Exited),
        ]
    );
}

#[test]
fn delete_asks_for_and_names_only_the_session_the_row_was_built_from() {
    let mut picker = Picker::with_rows(parse_session_rows(SPACE_AND_PREFIX), None);
    assert_eq!(picker.render_lines(80, 24)[1], "> notes [exited] 2s");
    assert_eq!(picker.handle(Key::Delete), Step::Continue);
    assert_eq!(
        picker.handle(Key::Char('y')),
        Step::Delete(SessionName::new("notes").unwrap())
    );
}
