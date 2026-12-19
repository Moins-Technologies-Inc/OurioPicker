//! The output of `zellij list-sessions --no-formatting`: which of its lines name a session,
//! where the name ends, the state and the age text.
//!
//! Zellij 0.46.1 prints `<name> [Created <duration> ago]`, followed by nothing, by
//! ` (current)` or by ` (EXITED - attach to resurrect)`, and a line feed. It accepts names that
//! [`SessionName`] refuses and prints them as they are: a name with a space, with an escape
//! sequence, with a line break. So the listing is read raw, by one reader for both parsers,
//! and a session is reported only when all of this holds:
//!
//! - its line holds ` [Created `, and the name is the whole text before the last one;
//! - its line ends with a line feed (measured: Zellij 0.46.1 ends every line with one, the
//!   last line too, so text after the last line feed was cut short);
//! - the line holds no control character (an escape sequence is not removed first: a name
//!   with one in it is another name, and it is refused);
//! - the line before it held ` [Created ` too (a line without it is the first part of a name
//!   with a line break, and the next session line is the rest of that name);
//! - the name is a valid [`SessionName`], with nothing trimmed from it;
//! - no other line of the listing has that name (Zellij lists a session once, so a name seen
//!   twice comes from a crafted name; neither line is trusted).
//!
//! When in doubt a line gives no session: a missing row is safe, a row that stands for
//! another session is not.

use std::collections::HashMap;

use crate::name::SessionName;
use crate::sessions::SessionState;

/// What Zellij appends directly to the session name.
const CREATED_MARK: &str = " [Created ";
/// The end of the age text.
const AGE_CLOSE: &str = " ago]";

/// A session line that names a valid session.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ListingLine<'a> {
    /// The validated name: the whole text before what Zellij appended.
    pub(crate) name: SessionName,
    /// The state the line shows.
    pub(crate) state: SessionState,
    /// The text between `[Created ` and ` ago]`, when the line holds both.
    pub(crate) age_text: Option<&'a str>,
}

/// The sessions of a raw listing, in the order of their lines (rules: the module text).
///
/// `raw` is what Zellij wrote, with nothing removed. It is split at line feeds only, so a
/// carriage return stays on its line and makes that line name nothing. Text after the last
/// line feed is not a line: it was cut short, and it names nothing.
pub(crate) fn read_listing(raw: &str) -> Vec<ListingLine<'_>> {
    let mut sessions = Vec::new();
    // How many lines carry each text before their last marker, trusted or not.
    let mut lines_with_name: HashMap<&str, usize> = HashMap::new();
    let mut after_a_line_without_marker = false;

    for piece in raw.split_inclusive('\n') {
        let Some(line) = piece.strip_suffix('\n') else {
            // Only the last piece can lack its line feed. A name on it still counts as
            // listed once more, so the same name on a whole line is not trusted either.
            if let Some((raw_name, _)) = piece.rsplit_once(CREATED_MARK) {
                *lines_with_name.entry(raw_name).or_default() += 1;
            }
            continue;
        };
        let Some((raw_name, rest)) = line.rsplit_once(CREATED_MARK) else {
            after_a_line_without_marker = true;
            continue;
        };
        let rest_of_a_broken_name = std::mem::take(&mut after_a_line_without_marker);
        *lines_with_name.entry(raw_name).or_default() += 1;
        if rest_of_a_broken_name || line.chars().any(char::is_control) {
            continue;
        }
        if let Ok(name) = SessionName::new(raw_name) {
            sessions.push(ListingLine {
                name,
                state: state_of(rest),
                age_text: rest.split_once(AGE_CLOSE).map(|(text, _)| text.trim()),
            });
        }
    }

    sessions.retain(|session| lines_with_name.get(session.name.as_str()) == Some(&1));
    sessions
}

/// The state shown by the text that follows the marker.
fn state_of(rest: &str) -> SessionState {
    if rest.contains("(EXITED") {
        SessionState::Exited
    } else if rest.contains("(current)") {
        SessionState::Current
    } else {
        SessionState::Running
    }
}

/// Whether a listing holds no text at all, which is how "no session exists" looks.
///
/// This is not the same as "the listing gave no row": a session whose name the picker does not
/// accept (a space, an escape sequence, a line break) prints a line and gets no row.
/// `--new-when-empty` starts a session without asking only for a blank listing.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{listing_is_blank, parse_session_rows};
///
/// assert!(listing_is_blank(""));
/// assert!(listing_is_blank("\n"));
///
/// let listing = "notes old [Created 9s ago] \n";
/// assert!(parse_session_rows(listing).is_empty());
/// assert!(!listing_is_blank(listing));
/// ```
pub fn listing_is_blank(listing: &str) -> bool {
    listing.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: &str) -> Vec<(String, SessionState, Option<&str>)> {
        read_listing(raw)
            .into_iter()
            .map(|l| (l.name.as_str().to_owned(), l.state, l.age_text))
            .collect()
    }

    type Read<'a> = Vec<(String, SessionState, Option<&'a str>)>;

    fn one(name: &str, state: SessionState, age: Option<&'static str>) -> Read<'static> {
        vec![(name.to_owned(), state, age)]
    }

    #[test]
    fn reads_the_three_line_forms_zellij_prints() {
        assert_eq!(
            read("work [Created 10days 7h 11m 4s ago] (EXITED - attach to resurrect)\n"),
            one("work", SessionState::Exited, Some("10days 7h 11m 4s"))
        );
        assert_eq!(
            read("d580883b86d4 [Created 8s ago] \n"),
            one("d580883b86d4", SessionState::Running, Some("8s"))
        );
        assert_eq!(
            read("dev [Created 2h 3m 1s ago] (current)\n"),
            one("dev", SessionState::Current, Some("2h 3m 1s"))
        );
    }

    #[test]
    fn the_name_is_everything_before_the_last_created_marker() {
        for skipped in [
            "notes old [Created 9s ago] ",
            " notes [Created 9s ago] ",
            "notes  [Created 9s ago] ",
            "a [Created 1s ago] [Created 2s ago] ",
            " [Created 9s ago] ",
        ] {
            assert!(read(&format!("{skipped}\n")).is_empty(), "{skipped:?}");
        }
    }

    #[test]
    fn a_line_without_the_marker_names_nothing() {
        // Zellij 0.46.1 always prints the marker, so such a line is never a whole session.
        for skipped in [
            "",
            "plain",
            "odd (EXITED - attach to resurrect)",
            "cur (current)",
            "notes old",
            "x [Created",
        ] {
            assert!(read(&format!("{skipped}\n")).is_empty(), "{skipped:?}");
        }
    }

    #[test]
    fn a_line_without_the_marker_takes_the_next_marker_line_only() {
        let raw = "x\nnotes [Created 1s ago] \nwork [Created 2s ago] \n";
        assert_eq!(read(raw), one("work", SessionState::Running, Some("2s")));
        // Several lines without the marker in a row still take one marker line, not more.
        let raw = "x\n\ny\nnotes [Created 1s ago] \nwork [Created 2s ago] \n";
        assert_eq!(read(raw), one("work", SessionState::Running, Some("2s")));
        // A marker line that was skipped for another reason takes nothing with it.
        let raw = "notes old [Created 1s ago] \nwork [Created 2s ago] \n";
        assert_eq!(read(raw), one("work", SessionState::Running, Some("2s")));
    }

    #[test]
    fn a_control_character_on_a_marker_line_names_nothing() {
        for skipped in [
            "no\x1b[0mtes [Created 1s ago] ",
            "notes [Created 1s ago] \r",
            "notes [Created 1s\x07 ago] ",
            "notes [Created 1s ago] \u{9b}",
        ] {
            assert!(read(&format!("{skipped}\n")).is_empty(), "{skipped:?}");
        }
    }

    #[test]
    fn a_name_on_more_than_one_line_is_dropped_wherever_the_lines_are() {
        assert!(read("a [Created 1s ago] \na [Created 2s ago] \n").is_empty());
        let raw = "a [Created 1s ago] \nb [Created 2s ago] \na [Created 3s ago] (current)\n";
        assert_eq!(read(raw), one("b", SessionState::Running, Some("2s")));
        // The second line counts even though it could never give a session itself.
        assert!(read("a [Created 1s ago] \nx\na [Created 2s ago] \n").is_empty());
        assert!(read("a [Created 1s ago] \na [Created 2s ago] \r\n").is_empty());
    }

    #[test]
    fn an_unclosed_age_gives_no_age_text() {
        assert_eq!(
            read("work [Created 8s\n"),
            one("work", SessionState::Running, None)
        );
    }

    #[test]
    fn a_last_line_without_a_line_feed_names_nothing() {
        // Zellij 0.46.1 ends every line of the listing with a line feed, the last one too. A
        // last line without one is text that was cut short, and so may its name be.
        for cut in [
            "work [Created 8s",
            "work [Created 8s ago] ",
            "work [Created 8s ago] (EXITED - attach to resurrect)",
            "wo [Created 8s ago] (current)",
        ] {
            assert!(read(cut).is_empty(), "{cut:?}");
            let after_a_whole_line = format!("live [Created 1s ago] \n{cut}");
            assert_eq!(
                read(&after_a_whole_line),
                one("live", SessionState::Running, Some("1s")),
                "{cut:?}"
            );
        }
        // The line feed is what makes the line whole.
        assert_eq!(
            read("work [Created 8s ago] \n"),
            one("work", SessionState::Running, Some("8s"))
        );
        // A name that a cut line carries too is on two lines: no row for it.
        assert!(read("work [Created 9s ago] \nwork [Created 8s").is_empty());
    }

    #[test]
    fn blank_means_no_text_and_not_no_session() {
        assert!(listing_is_blank(" \n\t\n"));
        assert!(!listing_is_blank("x"));
        assert!(!listing_is_blank("\n [Created 1s ago] \n"));
    }
}
