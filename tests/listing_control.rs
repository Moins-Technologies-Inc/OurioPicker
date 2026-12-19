//! PICK-004: session names with control characters in `zellij list-sessions --no-formatting`.
//!
//! Zellij 0.46.1 accepts a session name that holds an escape sequence or a line break and
//! prints it as it is. The listing is therefore read raw: nothing is removed from it before
//! the names are read, a line with a control character names no session, a line without
//! ` [Created ` names no session and takes the next session line with it, and a name found on
//! more than one line gives no row at all.

use ouro_terminal_picker::{
    Age, Key, Picker, SessionName, SessionRow, SessionState, Step, parse_session_rows,
    parse_sessions,
};

const EXITED: &str = "(EXITED - attach to resurrect)";

fn row_summary(rows: &[SessionRow]) -> Vec<(&str, SessionState, Option<Age>)> {
    rows.iter()
        .map(|r| (r.session.name.as_str(), r.session.state, r.details.age))
        .collect()
}

fn session_names(listing: &str) -> Vec<String> {
    parse_sessions(listing)
        .iter()
        .map(|s| s.name.as_str().to_owned())
        .collect()
}

fn assert_no_session(listing: &str) {
    assert!(parse_session_rows(listing).is_empty(), "{listing:?}");
    assert!(parse_sessions(listing).is_empty(), "{listing:?}");
}

// ---- (a) an escape sequence in a name -----------------------------------------------------

#[test]
fn a_name_with_an_escape_sequence_is_not_the_name_without_it() {
    // The session is called `no<ESC>[0mtes`. It is not the session `notes`.
    for listing in [
        format!("no\x1b[0mtes [Created 9s ago] {EXITED}\n"),
        "no\x1b[0mtes [Created 9s ago] \n".to_owned(),
        "\x1b[32;1mnotes\x1b[0m [Created 9s ago] \n".to_owned(),
        "\x1b]0;title\x07notes [Created 9s ago] \n".to_owned(),
        "notes\x1b [Created 9s ago] \n".to_owned(),
    ] {
        assert_no_session(&listing);
    }
}

#[test]
fn a_real_session_keeps_its_own_state_beside_a_name_with_an_escape_sequence() {
    // `no<ESC>[0mtes` is exited and listed first; the real `notes` is running.
    let listing = format!("no\x1b[0mtes [Created 9s ago] {EXITED}\nnotes [Created 2s ago] \n");
    let rows = parse_session_rows(&listing);
    assert_eq!(
        row_summary(&rows),
        [("notes", SessionState::Running, Some(Age::from_secs(2)))]
    );
    assert_eq!(session_names(&listing), ["notes"]);

    // The row of the running `notes` cannot be deleted, and nothing asks to.
    let notes = SessionName::new("notes").unwrap();
    let mut picker = Picker::with_rows(rows, None);
    assert_eq!(picker.session_state(&notes), Some(SessionState::Running));
    assert_eq!(picker.handle(Key::Delete), Step::Continue);
    assert_eq!(picker.handle(Key::Char('y')), Step::Continue);
}

#[test]
fn a_control_character_anywhere_on_a_line_makes_it_name_nothing() {
    for listing in [
        "notes [Created 2s ago] \r\n",
        "notes [Created 2s\x07 ago] \n",
        "notes [Created 2s ago] \x1b[0m\n",
        "notes\x7f [Created 2s ago] \n",
        "notes [Created 2s ago]\u{85} \n",
        "notes\0 [Created 2s ago] \n",
    ] {
        assert_no_session(listing);
    }
    // The line after it is read normally.
    let listing = "notes [Created 2s ago] \r\nwork [Created 5s ago] \n";
    assert_eq!(session_names(listing), ["work"]);
}

// ---- (b) a line break in a name -----------------------------------------------------------

#[test]
fn a_name_with_a_line_break_gives_no_row_for_either_part() {
    // The session is called `x<LF>notes`: neither `x` nor `notes` exists.
    assert_no_session("x\nnotes [Created 3s ago] \n");
    assert_no_session(&format!("x\nnotes [Created 3s ago] {EXITED}\n"));
    // An empty first part, and several line breaks.
    assert_no_session("\nnotes [Created 3s ago] \n");
    assert_no_session("x\ny\n\nnotes [Created 3s ago] \n");
}

#[test]
fn only_the_next_session_line_is_taken_by_a_line_without_the_marker() {
    let listing = "x\nnotes [Created 3s ago] \nwork [Created 5s ago] \n";
    assert_eq!(
        row_summary(&parse_session_rows(listing)),
        [("work", SessionState::Running, Some(Age::from_secs(5)))]
    );
    assert_eq!(session_names(listing), ["work"]);
}

#[test]
fn a_line_without_the_marker_names_no_session() {
    assert_no_session("plain\n");
    assert_no_session(&format!("odd {EXITED}\n"));
    assert_no_session("cur (current)\n");
    assert_no_session("x [Created\n");
}

// ---- (c) a name that holds a whole session line and a line break ---------------------------

#[test]
fn a_name_seen_on_two_lines_gives_no_row_at_all() {
    // A session called `cr [Created 1s ago] <LF>foo` prints two complete lines. Beside a real
    // `foo` the name `foo` is on two lines: none of them may be shown, whichever comes first.
    for listing in [
        format!("cr [Created 9s ago] \nfoo [Created 9s ago] \nfoo [Created 4s ago] {EXITED}\n"),
        format!("foo [Created 4h ago] {EXITED}\ncr [Created 9s ago] \nfoo [Created 9s ago] \n"),
    ] {
        let rows = parse_session_rows(&listing);
        assert_eq!(
            row_summary(&rows),
            [("cr", SessionState::Running, Some(Age::from_secs(9)))],
            "{listing:?}"
        );
        assert_eq!(session_names(&listing), ["cr"], "{listing:?}");
    }
    assert_no_session("good [Created 4s ago] \ngood [Created 5s ago] \n");
    assert_no_session("good [Created 4s ago] \ngood [Created 5s ago] \ngood [Created 6s ago] \n");
}

#[test]
fn a_line_that_names_nothing_still_counts_against_its_name() {
    // `x<LF>notes` beside a real `notes`: the name is on two lines, so it gets no row.
    assert_no_session(&format!(
        "x\nnotes [Created 3s ago] \nnotes [Created 8s ago] {EXITED}\n"
    ));
    // The same for a line that holds a control character after the name.
    assert_no_session("notes [Created 3s ago] \r\nnotes [Created 8s ago] \n");
}

#[test]
fn the_known_limit_a_crafted_name_alone_shows_rows_for_its_two_lines() {
    // Documented limit (README, "Limits"): without a real `foo`, the two complete lines of a
    // session called `cr [Created 1s ago] <LF>foo` cannot be told from two sessions.
    let listing = "cr [Created 1s ago] \nfoo [Created 4s ago] \n";
    assert_eq!(session_names(listing), ["cr", "foo"]);
}

// ---- nothing is trimmed ---------------------------------------------------------------------

#[test]
fn white_space_at_either_end_of_the_line_is_not_removed() {
    assert_no_session(" notes [Created 2s ago] \n");
    assert_no_session("\tnotes [Created 2s ago] \n");
    // Zellij ends the line of a running session with a space; more of them change nothing.
    assert_eq!(session_names("notes [Created 2s ago]   \n"), ["notes"]);
    assert_eq!(session_names("notes [Created 2s ago]\n"), ["notes"]);
}
