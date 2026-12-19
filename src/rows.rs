//! Session rows: what a row knows about a session, the order of the rows, and their text.

use std::collections::HashMap;

use crate::age::Age;
use crate::metadata::SessionDetails;
use crate::name::SessionName;
use crate::sanitize::strip_controls;
use crate::sessions::{Session, SessionState, parse_sessions, strip_ansi};

/// The picker shows at most this many session rows; the rest is behind the "older" entry.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::MAX_VISIBLE_SESSIONS;
///
/// assert_eq!(MAX_VISIBLE_SESSIONS, 15);
/// ```
pub const MAX_VISIBLE_SESSIONS: usize = 15;

/// A directory that does not fit is cut on the left, but never to fewer characters than this
/// (the cut marker included); below that it is left out.
const MIN_DIRECTORY_WIDTH: usize = 8;
/// An age that could not be parsed is kept as text of at most this many characters.
const MAX_AGE_TEXT: usize = 16;
const AGE_OPEN: &str = "[Created ";
const AGE_CLOSE: &str = " ago]";

/// What a row shows besides the session's name and state. Every field is optional: a row
/// without details is the fallback "name and age", or the name alone.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{Age, RowDetails};
///
/// let details = RowDetails { age: Some(Age::from_secs(90)), ..RowDetails::default() };
/// assert_eq!(details.tabs, None);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowDetails {
    /// Age from the session list, when Zellij's duration could be parsed.
    pub age: Option<Age>,
    /// Zellij's own age text, cleaned, when it could not be parsed.
    pub age_text: Option<String>,
    /// Number of tabs from the saved metadata.
    pub tabs: Option<usize>,
    /// Directory from the saved layout.
    pub directory: Option<String>,
}

/// A session with what its row shows.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{RowDetails, Session, SessionName, SessionRow, SessionState};
///
/// let row = SessionRow {
///     session: Session { name: SessionName::new("work")?, state: SessionState::Exited },
///     details: RowDetails::default(),
/// };
/// assert_eq!(row.session.name.as_str(), "work");
/// # Ok::<(), ouro_terminal_picker::NameError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    /// The session.
    pub session: Session,
    /// What is known about it.
    pub details: RowDetails,
}

/// Parse the output of `zellij list-sessions --no-formatting` into ordered rows with ages.
///
/// Names and states follow [`parse_sessions`]. Order: running and current sessions first, in
/// Zellij's order; then exited sessions, newest first (smallest age). Zellij lists oldest first
/// and mixes running and exited sessions, so the exited ones are sorted here by their age; those
/// whose age cannot be parsed come last, in reverse listing order.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{Age, parse_session_rows};
///
/// let rows = parse_session_rows("\
/// old [Created 3days ago] (EXITED - attach to resurrect)
/// live [Created 8s ago]
/// recent [Created 2h ago] (EXITED - attach to resurrect)
/// ");
/// let names: Vec<&str> = rows.iter().map(|r| r.session.name.as_str()).collect();
/// assert_eq!(names, ["live", "recent", "old"]);
/// assert_eq!(rows[0].details.age, Some(Age::from_secs(8)));
/// ```
pub fn parse_session_rows(listing: &str) -> Vec<SessionRow> {
    let mut ages = listing_ages(listing);
    let (mut running, mut exited): (Vec<SessionRow>, Vec<SessionRow>) = parse_sessions(listing)
        .into_iter()
        .map(|session| {
            let details = ages.remove(&session.name).unwrap_or_default();
            SessionRow { session, details }
        })
        .partition(|row| row.session.state != SessionState::Exited);
    exited.reverse();
    exited.sort_by_key(|row| (row.details.age.is_none(), row.details.age));
    running.append(&mut exited);
    running
}

/// The age of each session of a listing, by name; only the first line of a name counts.
fn listing_ages(listing: &str) -> HashMap<SessionName, RowDetails> {
    let mut ages = HashMap::new();
    for raw_line in listing.lines() {
        let clean = strip_ansi(raw_line);
        let mut parts = clean.trim().splitn(2, char::is_whitespace);
        let Some(Ok(name)) = parts.next().map(SessionName::new) else {
            continue;
        };
        if ages.contains_key(&name) {
            continue;
        }
        let text = parts.next().and_then(age_text);
        let details = match text.map(|text| (text, Age::parse_zellij(text))) {
            Some((_, Some(age))) => RowDetails {
                age: Some(age),
                ..RowDetails::default()
            },
            Some((text, None)) => RowDetails {
                age_text: Some(strip_controls(text).chars().take(MAX_AGE_TEXT).collect())
                    .filter(|kept: &String| !kept.is_empty()),
                ..RowDetails::default()
            },
            None => RowDetails::default(),
        };
        ages.insert(name, details);
    }
    ages
}

/// The text between `[Created ` and ` ago]` in the rest of a session line.
fn age_text(rest: &str) -> Option<&str> {
    let (_, after) = rest.split_once(AGE_OPEN)?;
    let (text, _) = after.split_once(AGE_CLOSE)?;
    Some(text.trim())
}

/// Add tab count and directory from Zellij's saved files to the rows they belong to.
///
/// A row whose session is not in `details` keeps what it has (name and age). The directory is
/// cleaned and shortened with [`display_directory`].
///
/// # Examples
///
/// ```
/// use std::collections::HashMap;
/// use ouro_terminal_picker::{SessionDetails, SessionName, attach_details, parse_session_rows};
///
/// let mut rows = parse_session_rows("work [Created 2h ago] (EXITED - attach to resurrect)\n");
/// let mut details = HashMap::new();
/// details.insert(
///     SessionName::new("work")?,
///     SessionDetails { tabs: Some(2), directory: Some("/srv/user/app".to_owned()) },
/// );
/// attach_details(&mut rows, &details, Some("/srv/user"));
/// assert_eq!(rows[0].details.tabs, Some(2));
/// assert_eq!(rows[0].details.directory.as_deref(), Some("~/app"));
/// # Ok::<(), ouro_terminal_picker::NameError>(())
/// ```
pub fn attach_details(
    rows: &mut [SessionRow],
    details: &HashMap<SessionName, SessionDetails>,
    home: Option<&str>,
) {
    for row in rows {
        if let Some(found) = details.get(&row.session.name) {
            row.details.tabs = found.tabs;
            row.details.directory = found
                .directory
                .as_deref()
                .map(|raw| display_directory(raw, home))
                .filter(|shown| !shown.is_empty());
        }
    }
}

/// A directory as a row shows it: cleaned with [`strip_controls`], without a trailing slash, and
/// with `~` for the home directory when `home` is an absolute path other than `/`.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::display_directory;
///
/// assert_eq!(display_directory("/srv/user/code/app/", Some("/srv/user")), "~/code/app");
/// assert_eq!(display_directory("/srv/other", Some("/srv/user")), "/srv/other");
/// assert_eq!(display_directory("/srv/\x1b[31mapp", None), "/srv/app");
/// ```
pub fn display_directory(raw: &str, home: Option<&str>) -> String {
    let clean = strip_controls(raw);
    let path = match clean.trim_end_matches('/') {
        "" if clean.starts_with('/') => "/",
        trimmed => trimmed,
    };
    let home = home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| h.starts_with('/'));
    match home.and_then(|h| path.strip_prefix(h)) {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

/// The text of one session row, at most `width` characters wide.
///
/// The full row is `<marker><name> <state> <age> <tab count> <directory>`. Details are added in
/// that order for as long as they fit, and the first one that does not fit ends the row: the
/// directory goes first, then the tab count, then the age. A directory that does not fit whole
/// keeps its end behind a `<` cut marker when at least 8 characters are left for it. Name and
/// state are never dropped; when even they do not fit, the row is cut with a `~` at the end.
/// Age text and directory are cleaned with [`strip_controls`] here, whatever their source.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{Age, RowDetails, session_row_text};
///
/// let details = RowDetails {
///     age: Some(Age::from_secs(7200)),
///     age_text: None,
///     tabs: Some(3),
///     directory: Some("~/code/app".to_owned()),
/// };
/// assert_eq!(
///     session_row_text("> ", "work", "[exited]", &details, 80),
///     "> work [exited] 2h 3 tabs ~/code/app"
/// );
/// // The smallest supported width: name, state and age.
/// assert_eq!(session_row_text("> ", "work", "[exited]", &details, 20), "> work [exited] 2h");
/// ```
pub fn session_row_text(
    marker: &str,
    name: &str,
    tag: &str,
    details: &RowDetails,
    width: usize,
) -> String {
    let mut line = format!("{marker}{name} {tag}");
    let mut used = line.chars().count();
    if used > width {
        return truncate(&line, width);
    }

    let age = details.age.map(Age::compact).or_else(|| {
        details
            .age_text
            .as_deref()
            .map(strip_controls)
            .filter(|text| !text.is_empty())
    });
    let tabs = details.tabs.map(|count| match count {
        1 => "1 tab".to_owned(),
        _ => format!("{count} tabs"),
    });
    for part in [age, tabs].into_iter().flatten() {
        let needed = part.chars().count() + 1;
        if used + needed > width {
            return line;
        }
        line.push(' ');
        line.push_str(&part);
        used += needed;
    }

    let directory = details.directory.as_deref().map(strip_controls);
    if let Some(directory) = directory.filter(|dir| !dir.is_empty()) {
        let room = width.saturating_sub(used + 1);
        let length = directory.chars().count();
        if length <= room {
            line.push(' ');
            line.push_str(&directory);
        } else if room >= MIN_DIRECTORY_WIDTH {
            line.push_str(" <");
            line.extend(directory.chars().skip(length - (room - 1)));
        }
    }
    line
}

/// `text` cut to `max_chars` characters, with a `~` in the last place when something was cut.
pub(crate) fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 1 {
        return text.chars().take(max_chars).collect();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('~');
    out
}
