//! The check between Enter on a session row and the attach (PICK-004).
//!
//! The picker's list is read once, when the picker starts. By the time Enter is pressed the
//! session of the highlighted row may have ended, exited or been resurrected. That matters
//! more than a stale label: measured with Zellij 0.46.1, `zellij attach <name>` attaches to
//! the one running session whose name *starts with* `<name>` when no running or exited
//! session has exactly that name. With only `foobar` running, `zellij attach foo` attached
//! `foobar`: that is what Enter on a row `foo` did once the session `foo` had ended.
//!
//! So the sessions are listed again when Enter is pressed on a session row (never earlier:
//! the picker's start is not slowed), by the same bounded call and the same reader as the
//! first time. The row is opened only when [`check_listed`] passes. Otherwise nothing is
//! asked of Zellij, the `--after-resurrect` program is not started, and the picker goes on
//! with the new list and a one-line notice.
//!
//! The picker also attaches with `zellij attach --create <name>`, which takes the name
//! exactly (see [`zellij_command_with`](crate::zellij_command_with)).

use std::path::Path;

use thiserror::Error;

use crate::listing::read_listing;
use crate::name::SessionName;
use crate::rows::{SessionRow, parse_session_rows};
use crate::sessions::{SessionListError, SessionState, list_sessions_output_with};

/// Why Enter on a session row did not open the session. The text never holds the session
/// name.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::AttachRefusal;
///
/// assert_eq!(AttachRefusal::Gone.kind(), "gone");
/// assert!(AttachRefusal::Gone.notice().starts_with("That session is gone."));
/// assert!(AttachRefusal::ListFailed.to_string().contains("could not be read"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum AttachRefusal {
    /// The new listing has no row with exactly the chosen name.
    #[error("the session is no longer listed under that name")]
    Gone,
    /// The new listing shows the session exited where the row showed it alive, or the
    /// other way round.
    #[error("the session is no longer in the state the list showed")]
    StateChanged,
    /// The sessions could not be listed again (the call failed, or ran into its time or
    /// size limit), so nothing is known about the session.
    #[error("the session list could not be read again")]
    ListFailed,
}

impl AttachRefusal {
    /// The line the picker shows in place of its key help until the next key.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::AttachRefusal;
    ///
    /// assert_eq!(
    ///     AttachRefusal::StateChanged.notice(),
    ///     "That session changed. The list was refreshed."
    /// );
    /// ```
    pub const fn notice(self) -> &'static str {
        match self {
            Self::Gone => "That session is gone. The list was refreshed.",
            Self::StateChanged => "That session changed. The list was refreshed.",
            Self::ListFailed => "Could not check the session. Nothing was opened.",
        }
    }

    /// A fixed label of the reason, for structured logging.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::AttachRefusal;
    ///
    /// assert_eq!(AttachRefusal::ListFailed.kind(), "list-failed");
    /// ```
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Gone => "gone",
            Self::StateChanged => "state-changed",
            Self::ListFailed => "list-failed",
        }
    }
}

/// A refused Enter, with what the picker shows next.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{AttachRefusal, Picker, RefusedAttach, parse_session_rows};
///
/// let mut picker = Picker::with_rows(parse_session_rows("foo [Created 5s ago] \n"), None);
/// picker.refuse_attach(RefusedAttach {
///     refusal: AttachRefusal::Gone,
///     rows: Vec::new(),
///     list_error: None,
/// });
/// assert!(picker.sessions().is_empty());
/// ```
#[derive(Debug)]
pub struct RefusedAttach {
    /// Why the session was not opened.
    pub refusal: AttachRefusal,
    /// The rows of the new listing; none when it could not be read.
    pub rows: Vec<SessionRow>,
    /// The error of the new listing, when it could not be read.
    pub list_error: Option<String>,
}

/// Whether `state` is the exited one. Running and current sessions are both alive.
const fn is_exited(state: SessionState) -> bool {
    matches!(state, SessionState::Exited)
}

/// Decide from a fresh raw `listing` whether the row `name`, shown in the state `shown`, may
/// be opened.
///
/// It may when the listing has a row with exactly that name (a longer name that starts with
/// it does not count) and that row is exited if and only if `shown` is. The listing is read
/// by the reader of [`parse_sessions`](crate::parse_sessions): a name that is on two lines,
/// or on a line that gives no row, is not there.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{AttachRefusal, SessionName, SessionState, check_listed};
///
/// let foo = SessionName::new("foo")?;
/// let exited = "foo [Created 2h ago] (EXITED - attach to resurrect)\nfoobar [Created 9s ago] \n";
/// assert_eq!(check_listed(exited, &foo, SessionState::Exited), Ok(()));
/// assert_eq!(
///     check_listed(exited, &foo, SessionState::Running),
///     Err(AttachRefusal::StateChanged)
/// );
/// // `foobar` is not `foo`.
/// assert_eq!(
///     check_listed("foobar [Created 9s ago] \n", &foo, SessionState::Running),
///     Err(AttachRefusal::Gone)
/// );
/// # Ok::<(), ouro_terminal_picker::NameError>(())
/// ```
pub fn check_listed(
    listing: &str,
    name: &SessionName,
    shown: SessionState,
) -> Result<(), AttachRefusal> {
    let Some(line) = read_listing(listing)
        .into_iter()
        .find(|line| &line.name == name)
    else {
        return Err(AttachRefusal::Gone);
    };
    if is_exited(line.state) != is_exited(shown) {
        return Err(AttachRefusal::StateChanged);
    }
    Ok(())
}

/// List the sessions again with `zellij_bin` and decide with [`check_listed`] whether the row
/// `name`, shown in the state `shown`, may be opened.
///
/// The listing is the bounded one of [`list_sessions_output_with`]: 5 s and 4 MiB. A listing
/// that fails is a refusal ([`AttachRefusal::ListFailed`]), never a pass. A refusal is logged
/// with its reason only.
///
/// A session can still end between this check and the attach that follows it; see
/// [`zellij_command_with`](crate::zellij_command_with) for what the attach does then.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
/// use ouro_terminal_picker::{SessionName, SessionState, recheck_attach};
///
/// let work = SessionName::new("work")?;
/// match recheck_attach(Path::new("/usr/bin/zellij"), &work, SessionState::Exited) {
///     Ok(()) => println!("still there, still exited"),
///     Err(refused) => println!("{}", refused.refusal.notice()),
/// }
/// # Ok::<(), ouro_terminal_picker::NameError>(())
/// ```
pub fn recheck_attach(
    zellij_bin: &Path,
    name: &SessionName,
    shown: SessionState,
) -> Result<(), RefusedAttach> {
    decide(list_sessions_output_with(zellij_bin), name, shown)
}

/// The decision of [`recheck_attach`] for a listing that was read, or was not.
pub(crate) fn decide(
    listing: Result<String, SessionListError>,
    name: &SessionName,
    shown: SessionState,
) -> Result<(), RefusedAttach> {
    let refused = match listing {
        Ok(listing) => match check_listed(&listing, name, shown) {
            Ok(()) => return Ok(()),
            Err(refusal) => RefusedAttach {
                refusal,
                rows: parse_session_rows(&listing),
                list_error: None,
            },
        },
        Err(err) => RefusedAttach {
            refusal: AttachRefusal::ListFailed,
            rows: Vec::new(),
            list_error: Some(err.to_string()),
        },
    };
    tracing::warn!(
        reason = refused.refusal.kind(),
        "session not opened after the second listing"
    );
    Err(refused)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn name(raw: &str) -> SessionName {
        SessionName::new(raw).unwrap()
    }

    const EXITED: &str = " (EXITED - attach to resurrect)";

    #[test]
    fn only_a_row_with_exactly_the_name_passes() {
        let foo = name("foo");
        let shown = SessionState::Running;
        assert_eq!(check_listed("foo [Created 1s ago] \n", &foo, shown), Ok(()));
        for without_foo in [
            "",
            "foobar [Created 1s ago] \n",
            "fo [Created 1s ago] \n",
            "foo.1 [Created 1s ago] \nfoo-2 [Created 1s ago] \nfoo_3 [Created 1s ago] \n",
            "Foo [Created 1s ago] \n",
            "xfoo [Created 1s ago] \n",
        ] {
            assert_eq!(
                check_listed(without_foo, &foo, shown),
                Err(AttachRefusal::Gone),
                "{without_foo:?}"
            );
        }
        // Beside a longer name, before it or after it, the exact one is found.
        for with_foo in [
            "foobar [Created 9s ago] \nfoo [Created 1s ago] \n",
            "foo [Created 1s ago] \nfoobar [Created 9s ago] \n",
        ] {
            assert_eq!(check_listed(with_foo, &foo, shown), Ok(()), "{with_foo:?}");
        }
    }

    #[test]
    fn a_name_the_reader_does_not_trust_is_not_there() {
        let foo = name("foo");
        let shown = SessionState::Running;
        for untrusted in [
            // On two lines.
            "foo [Created 1s ago] \nfoo [Created 2s ago] \n",
            // The rest of a name with a line break in it.
            "x\nfoo [Created 1s ago] \n",
            // A control character on its line.
            "foo [Created 1s ago] \r\n",
            // Cut short.
            "foo [Created 1s ago] ",
        ] {
            assert_eq!(
                check_listed(untrusted, &foo, shown),
                Err(AttachRefusal::Gone),
                "{untrusted:?}"
            );
        }
        // A name the picker does not accept that starts with the chosen one.
        let longer = "foo bar [Created 1s ago] \nfoo\u{1b}[0m [Created 1s ago] \n";
        assert_eq!(check_listed(longer, &foo, shown), Err(AttachRefusal::Gone));
    }

    #[test]
    fn the_row_must_be_exited_exactly_when_it_was_shown_exited() {
        let foo = name("foo");
        let running = "foo [Created 1s ago] \n".to_owned();
        let current = "foo [Created 1s ago] (current)\n".to_owned();
        let exited = format!("foo [Created 1s ago]{EXITED}\n");
        let alive = [SessionState::Running, SessionState::Current];
        for shown in alive {
            assert_eq!(check_listed(&running, &foo, shown), Ok(()));
            assert_eq!(check_listed(&current, &foo, shown), Ok(()));
            assert_eq!(
                check_listed(&exited, &foo, shown),
                Err(AttachRefusal::StateChanged)
            );
        }
        assert_eq!(check_listed(&exited, &foo, SessionState::Exited), Ok(()));
        for listing in [&running, &current] {
            assert_eq!(
                check_listed(listing, &foo, SessionState::Exited),
                Err(AttachRefusal::StateChanged)
            );
        }
    }

    #[test]
    fn a_refusal_carries_the_rows_of_the_new_listing() {
        let listing = format!("foobar [Created 9s ago] \nold [Created 2h ago]{EXITED}\n");
        let refused = decide(Ok(listing), &name("foo"), SessionState::Running).unwrap_err();
        assert_eq!(refused.refusal, AttachRefusal::Gone);
        assert_eq!(refused.list_error, None);
        let names: Vec<&str> = refused
            .rows
            .iter()
            .map(|row| row.session.name.as_str())
            .collect();
        assert_eq!(names, ["foobar", "old"]);
        assert!(decide(Ok(String::new()), &name("foo"), SessionState::Exited).is_err());
        let listing = "foo [Created 1s ago] \n".to_owned();
        assert!(decide(Ok(listing), &name("foo"), SessionState::Running).is_ok());
    }

    #[test]
    fn a_listing_that_failed_is_a_refusal_whatever_the_error() {
        let foo = name("foo");
        let limit = Duration::from_secs(5);
        let errors = [
            SessionListError::TimedOut { limit },
            SessionListError::OutputTooLarge { limit_bytes: 1 },
            SessionListError::CommandFailed {
                status: Some(2),
                detail: "socket boom".to_owned(),
            },
            SessionListError::SpawnFailed {
                source: std::io::Error::from(std::io::ErrorKind::NotFound),
            },
        ];
        for err in errors {
            let text = err.to_string();
            let refused = decide(Err(err), &foo, SessionState::Running).unwrap_err();
            assert_eq!(refused.refusal, AttachRefusal::ListFailed);
            assert!(refused.rows.is_empty());
            assert_eq!(refused.list_error, Some(text));
        }
        let err = SessionListError::TimedOut { limit };
        let refused = decide(Err(err), &foo, SessionState::Exited).unwrap_err();
        assert_eq!(refused.refusal, AttachRefusal::ListFailed);
    }

    #[test]
    fn a_second_listing_that_cannot_start_or_fails_is_a_refusal() {
        let foo = name("foo");
        let dir = tempfile::TempDir::new().unwrap();
        let missing = dir.path().join("no-such-zellij");
        for zellij in [missing.as_path(), Path::new("/usr/bin/false")] {
            for shown in [SessionState::Running, SessionState::Exited] {
                let refused = recheck_attach(zellij, &foo, shown).unwrap_err();
                assert_eq!(refused.refusal, AttachRefusal::ListFailed, "{zellij:?}");
                assert!(refused.list_error.is_some());
            }
        }
    }

    #[test]
    fn notices_and_labels_are_fixed_texts_without_a_name() {
        let all = [
            AttachRefusal::Gone,
            AttachRefusal::StateChanged,
            AttachRefusal::ListFailed,
        ];
        for refusal in all {
            assert!(refusal.notice().len() <= 48, "{refusal:?}");
            assert!(refusal.notice().is_ascii());
            assert!(!refusal.kind().contains(' '));
        }
        assert_eq!(
            AttachRefusal::Gone.notice(),
            "That session is gone. The list was refreshed."
        );
        assert_eq!(
            AttachRefusal::ListFailed.notice(),
            "Could not check the session. Nothing was opened."
        );
    }
}
