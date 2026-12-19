//! Picker entries, row details and the delete question (PICK-004).
//!
//! These are methods of [`Picker`]; they live here so that `picker.rs` keeps to the state
//! machine of the list and the name prompt.

use crate::launch::Choice;
use crate::name::SessionName;
use crate::picker::{Key, Mode, Picker, Step};
use crate::recheck::RefusedAttach;
use crate::rows::{MAX_VISIBLE_SESSIONS, SessionRow};
use crate::sessions::SessionState;

const NOTICE_RUNNING: &str = "Running sessions cannot be deleted here.";
const NOTICE_DELETED: &str = "Session deleted.";
const NOTICE_DELETE_FAILED: &str = "Could not delete the session.";

/// What an index of the list stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    /// The session at this position of the picker's session list.
    Session(usize),
    /// The entry that reveals the sessions beyond the first fifteen.
    Older,
    /// "New session".
    NewSession,
    /// "Plain shell".
    Shell,
}

impl Picker {
    /// Construct a picker from rows that carry their details (age, tab count, directory).
    ///
    /// The rows are shown in the order given; [`parse_session_rows`](crate::parse_session_rows)
    /// produces the picker's order (running first, then exited, newest first). At most
    /// [`MAX_VISIBLE_SESSIONS`] rows are shown until the "older" entry is used.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::{Picker, parse_session_rows};
    ///
    /// let rows = parse_session_rows("work [Created 2h ago] (EXITED - attach to resurrect)\n");
    /// let picker = Picker::with_rows(rows, None);
    /// assert_eq!(picker.render_lines(40, 10)[1], "> work [exited] 2h");
    /// ```
    pub fn with_rows(rows: Vec<SessionRow>, list_error: Option<String>) -> Self {
        let (sessions, details): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .map(|row| (row.session, row.details))
            .unzip();
        let mut picker = Self::new(sessions, list_error);
        picker.details = details;
        picker
    }

    /// Whether the "older" entry was used, so every session is listed.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// assert!(!Picker::new(Vec::new(), None).is_expanded());
    /// ```
    pub const fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// The one-line notice shown in place of the key help until the next key, if any.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// assert_eq!(Picker::new(Vec::new(), None).notice(), None);
    /// ```
    pub fn notice(&self) -> Option<&str> {
        self.notice
    }

    /// The state the list showed for the session called `name`, if it is in the list.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::{Picker, SessionName, SessionState, parse_session_rows};
    ///
    /// let rows = parse_session_rows("work [Created 2h ago] (EXITED - attach to resurrect)\n");
    /// let picker = Picker::with_rows(rows, None);
    /// assert_eq!(picker.session_state(&SessionName::new("work")?), Some(SessionState::Exited));
    /// assert_eq!(picker.session_state(&SessionName::new("other")?), None);
    /// # Ok::<(), ouro_terminal_picker::NameError>(())
    /// ```
    pub fn session_state(&self, name: &SessionName) -> Option<SessionState> {
        self.sessions
            .iter()
            .find(|session| &session.name == name)
            .map(|session| session.state)
    }

    /// Report the result of the deletion that [`Step::Delete`] asked for.
    ///
    /// When `deleted` is true the session leaves the list; either way a notice says what
    /// happened. Nothing is ever removed from the list without this call.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::{Key, Picker, SessionName, Step, parse_session_rows};
    ///
    /// let rows = parse_session_rows("work [Created 2h ago] (EXITED - attach to resurrect)\n");
    /// let mut picker = Picker::with_rows(rows, None);
    /// let work = SessionName::new("work")?;
    /// assert_eq!(picker.handle(Key::Delete), Step::Continue); // asks first
    /// assert_eq!(picker.handle(Key::Char('y')), Step::Delete(work.clone()));
    /// picker.finish_delete(&work, true);
    /// assert!(picker.sessions().is_empty());
    /// assert_eq!(picker.notice(), Some("Session deleted."));
    /// # Ok::<(), ouro_terminal_picker::NameError>(())
    /// ```
    pub fn finish_delete(&mut self, name: &SessionName, deleted: bool) {
        if !deleted {
            self.notice = Some(NOTICE_DELETE_FAILED);
            return;
        }
        if let Some(position) = self.sessions.iter().position(|s| &s.name == name) {
            self.sessions.remove(position);
            if position < self.details.len() {
                self.details.remove(position);
            }
        }
        self.selected = self.selected.min(self.total_items().saturating_sub(1));
        self.notice = Some(NOTICE_DELETED);
    }

    /// Go on after a refused Enter (see [`recheck_attach`](crate::recheck_attach)): the list
    /// becomes the rows of the new listing, the list error becomes its error, and a notice
    /// says why nothing was opened.
    ///
    /// The highlight stays on the session it was on when that session is still shown;
    /// otherwise it stays at its position, or moves up to the last entry.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::{AttachRefusal, Picker, RefusedAttach, parse_session_rows};
    ///
    /// let rows = parse_session_rows("foo [Created 5s ago] \nfoobar [Created 9s ago] \n");
    /// let mut picker = Picker::with_rows(rows, None);
    /// picker.refuse_attach(RefusedAttach {
    ///     refusal: AttachRefusal::Gone,
    ///     rows: parse_session_rows("foobar [Created 9s ago] \n"),
    ///     list_error: None,
    /// });
    /// assert_eq!(picker.sessions().len(), 1);
    /// assert_eq!(picker.notice(), Some("That session is gone. The list was refreshed."));
    /// assert_eq!(picker.render_lines(40, 10)[1], "> foobar [running] 9s");
    /// ```
    pub fn refuse_attach(&mut self, refused: RefusedAttach) {
        let highlighted = match self.entry_at(self.selected) {
            Entry::Session(index) => self.sessions.get(index).map(|s| s.name.clone()),
            Entry::Older | Entry::NewSession | Entry::Shell => None,
        };
        let (sessions, details): (Vec<_>, Vec<_>) = refused
            .rows
            .into_iter()
            .map(|row| (row.session, row.details))
            .unzip();
        self.sessions = sessions;
        self.details = details;
        self.list_error = refused.list_error;
        self.mode = Mode::List;
        let still_shown = highlighted.and_then(|name| {
            let position = self.sessions.iter().position(|s| s.name == name)?;
            (position < self.visible_sessions()).then_some(position)
        });
        self.selected = still_shown
            .unwrap_or(self.selected)
            .min(self.total_items().saturating_sub(1));
        self.notice = Some(refused.refusal.notice());
    }

    /// Number of session rows in the list: all of them once "older" was used, else at most
    /// [`MAX_VISIBLE_SESSIONS`].
    pub(crate) fn visible_sessions(&self) -> usize {
        if self.expanded {
            self.sessions.len()
        } else {
            self.sessions.len().min(MAX_VISIBLE_SESSIONS)
        }
    }

    /// Number of sessions behind the "older" entry.
    pub(crate) fn hidden_sessions(&self) -> usize {
        self.sessions.len() - self.visible_sessions()
    }

    /// Index of "New session": after the session rows and the "older" entry, if there is one.
    pub(crate) fn new_session_index(&self) -> usize {
        self.visible_sessions() + usize::from(self.hidden_sessions() > 0)
    }

    /// Number of entries: session rows, "older" if any, New session, Plain shell.
    pub(crate) fn total_items(&self) -> usize {
        self.new_session_index() + 2
    }

    /// What the entry at `index` is.
    pub(crate) fn entry_at(&self, index: usize) -> Entry {
        let new_session = self.new_session_index();
        if index < self.visible_sessions() {
            Entry::Session(index)
        } else if index < new_session {
            Entry::Older
        } else if index == new_session {
            Entry::NewSession
        } else {
            Entry::Shell
        }
    }

    /// Enter on the highlighted entry.
    pub(crate) fn activate_selected(&mut self) -> Step {
        match self.entry_at(self.selected) {
            Entry::Session(index) => match self.sessions.get(index) {
                Some(session) => Step::Done(Choice::Attach(session.name.clone())),
                None => Step::Continue,
            },
            Entry::Older => {
                self.expanded = true;
                Step::Continue
            }
            Entry::NewSession => {
                self.enter_name_prompt();
                Step::Continue
            }
            Entry::Shell => Step::Done(Choice::Shell),
        }
    }

    /// The delete key on the highlighted entry: ask for an exited session, refuse for a running
    /// one, nothing for the other entries.
    pub(crate) fn request_delete(&mut self) {
        let Entry::Session(index) = self.entry_at(self.selected) else {
            return;
        };
        match self.sessions.get(index).map(|session| session.state) {
            Some(SessionState::Exited) => self.mode = Mode::ConfirmDelete,
            Some(SessionState::Running | SessionState::Current) => {
                self.notice = Some(NOTICE_RUNNING);
            }
            None => {}
        }
    }

    /// A key while the delete question is shown: only `y` deletes; every other key cancels.
    pub(crate) fn handle_confirm(&mut self, key: Key) -> Step {
        self.mode = Mode::List;
        if !matches!(key, Key::Char('y' | 'Y')) {
            return Step::Continue;
        }
        match self.sessions.get(self.selected) {
            Some(session) if session.state == SessionState::Exited => {
                Step::Delete(session.name.clone())
            }
            _ => Step::Continue,
        }
    }
}
