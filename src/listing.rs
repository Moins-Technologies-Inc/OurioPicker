//! One line of `zellij list-sessions --no-formatting`: where the session name ends, the state
//! and the age text.
//!
//! Zellij 0.46.1 prints `<name> [Created <duration> ago]`, followed by nothing, by
//! ` (current)` or by ` (EXITED - attach to resurrect)`. It accepts names that
//! [`SessionName`] refuses, a name with a space among them, and prints them as they are. So a
//! name is never "the first word of the line": it is everything before the text Zellij appends,
//! and a line whose name is not a valid [`SessionName`] names no session the picker can show.
//! Read like this, such a line can never be taken for another session.

use crate::name::SessionName;
use crate::sessions::SessionState;

/// What Zellij appends directly to the session name.
const CREATED_MARK: &str = " [Created ";
/// The end of the age text.
const AGE_CLOSE: &str = " ago]";
const EXITED_SUFFIX: &str = " (EXITED - attach to resurrect)";
const CURRENT_SUFFIX: &str = " (current)";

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

/// Read one line of the listing (escape sequences already removed).
///
/// The name is the text before the **last** ` [Created ` of the line: neither the duration nor
/// the state text that follow can hold that marker, so the last one is the one Zellij wrote,
/// whatever the name holds. A line without the marker is a name alone, or a name followed by
/// exactly one of the two state texts. Nothing is trimmed from the name (leading white space
/// is part of it), and `None` is returned when it is not a valid [`SessionName`].
pub(crate) fn parse_listing_line(line: &str) -> Option<ListingLine<'_>> {
    let line = line.trim_end();
    let (raw_name, state, age_text) = match line.rsplit_once(CREATED_MARK) {
        Some((raw_name, rest)) => {
            let state = if rest.contains("(EXITED") {
                SessionState::Exited
            } else if rest.contains("(current)") {
                SessionState::Current
            } else {
                SessionState::Running
            };
            let age_text = rest.split_once(AGE_CLOSE).map(|(text, _)| text.trim());
            (raw_name, state, age_text)
        }
        None => {
            if let Some(raw_name) = line.strip_suffix(EXITED_SUFFIX) {
                (raw_name, SessionState::Exited, None)
            } else if let Some(raw_name) = line.strip_suffix(CURRENT_SUFFIX) {
                (raw_name, SessionState::Current, None)
            } else {
                (line, SessionState::Running, None)
            }
        }
    };
    let name = SessionName::new(raw_name).ok()?;
    Some(ListingLine {
        name,
        state,
        age_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Option<(String, SessionState, Option<&str>)> {
        parse_listing_line(line).map(|l| (l.name.as_str().to_owned(), l.state, l.age_text))
    }

    #[test]
    fn reads_the_three_line_forms_zellij_prints() {
        assert_eq!(
            read("work [Created 10days 7h 11m 4s ago] (EXITED - attach to resurrect)"),
            Some((
                "work".to_owned(),
                SessionState::Exited,
                Some("10days 7h 11m 4s")
            ))
        );
        assert_eq!(
            read("d580883b86d4 [Created 8s ago] "),
            Some(("d580883b86d4".to_owned(), SessionState::Running, Some("8s")))
        );
        assert_eq!(
            read("dev [Created 2h 3m 1s ago] (current)"),
            Some(("dev".to_owned(), SessionState::Current, Some("2h 3m 1s")))
        );
    }

    #[test]
    fn the_name_is_everything_before_the_last_created_marker() {
        assert_eq!(read("notes old [Created 9s ago] "), None);
        assert_eq!(read(" notes [Created 9s ago] "), None);
        assert_eq!(read("notes  [Created 9s ago] "), None);
        assert_eq!(read("a [Created 1s ago] [Created 2s ago] "), None);
        assert_eq!(read(" [Created 9s ago] "), None);
    }

    #[test]
    fn a_line_without_the_marker_is_a_name_and_at_most_one_state_text() {
        assert_eq!(
            read("plain"),
            Some(("plain".to_owned(), SessionState::Running, None))
        );
        assert_eq!(
            read("odd (EXITED - attach to resurrect)"),
            Some(("odd".to_owned(), SessionState::Exited, None))
        );
        assert_eq!(
            read("cur (current)"),
            Some(("cur".to_owned(), SessionState::Current, None))
        );
        for skipped in [
            "",
            "notes old",
            "notes (EXITED)",
            "notes old (current)",
            "x [Created",
        ] {
            assert_eq!(read(skipped), None, "{skipped:?}");
        }
    }

    #[test]
    fn an_unclosed_age_gives_no_age_text() {
        assert_eq!(
            read("work [Created 8s"),
            Some(("work".to_owned(), SessionState::Running, None))
        );
    }
}
