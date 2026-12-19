//! Pure state machine of the in-terminal session picker.
//!
//! The entries below the sessions ("older", New session, Plain shell), the delete question and
//! the row details are in `picker_actions.rs`; the text layout is in `picker_view.rs`.

use crate::launch::Choice;
use crate::name::SessionName;
use crate::rows::RowDetails;
use crate::sessions::Session;

const MAX_PROMPT_BUFFER: usize = 256;

/// Logical key press consumed by [`Picker::handle`].
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::Key;
///
/// assert_ne!(Key::Enter, Key::Esc);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Move selection up.
    Up,
    /// Move selection down.
    Down,
    /// Confirm the highlighted item or session name.
    Enter,
    /// Cancel prompt back to list, or pick plain shell from list.
    Esc,
    /// Delete the last character in the name prompt.
    Backspace,
    /// Printable character input.
    Char(char),
    /// Ctrl-C anywhere picks plain shell.
    CtrlC,
    /// The Delete key: ask whether the highlighted exited session is to be deleted.
    Delete,
}

/// Active screen mode inside [`Picker`].
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::Mode;
///
/// assert_ne!(Mode::List, Mode::NamePrompt);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Selecting from existing sessions, New session, or Plain shell.
    List,
    /// Typing an optional name for a new Zellij session.
    NamePrompt,
    /// Asking whether the highlighted exited session is to be deleted.
    ConfirmDelete,
}

/// Result of feeding one [`Key`] into [`Picker::handle`].
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{Choice, Step};
///
/// assert_eq!(Step::Done(Choice::Shell), Step::Done(Choice::Shell));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Keep running the picker UI.
    Continue,
    /// Exit the picker and execute the selected [`Choice`].
    Done(Choice),
    /// Delete this exited session, then report the result with [`Picker::finish_delete`].
    Delete(SessionName),
}

/// Pure, terminal-independent picker state machine.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{Choice, Key, Picker, Step};
///
/// let mut picker = Picker::new(Vec::new(), None);
/// assert_eq!(picker.handle(Key::Esc), Step::Done(Choice::Shell));
/// ```
#[derive(Debug)]
pub struct Picker {
    pub(crate) sessions: Vec<Session>,
    /// What each row shows besides name and state; same length and order as `sessions`.
    pub(crate) details: Vec<RowDetails>,
    pub(crate) list_error: Option<String>,
    pub(crate) selected: usize,
    pub(crate) mode: Mode,
    pub(crate) input: String,
    pub(crate) validation_error: Option<String>,
    /// Whether the "older" entry was used, so every session is listed.
    pub(crate) expanded: bool,
    /// One line shown in place of the key help until the next key.
    pub(crate) notice: Option<&'static str>,
}

impl Picker {
    /// Construct a new picker with discovered sessions and an optional listing error.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::{Mode, Picker};
    ///
    /// let picker = Picker::new(Vec::new(), None);
    /// assert_eq!(picker.mode(), Mode::List);
    /// assert_eq!(picker.selected(), 0);
    /// ```
    pub fn new(sessions: Vec<Session>, list_error: Option<String>) -> Self {
        Self {
            details: vec![RowDetails::default(); sessions.len()],
            sessions,
            list_error,
            selected: 0,
            mode: Mode::List,
            input: String::new(),
            validation_error: None,
            expanded: false,
            notice: None,
        }
    }

    /// Current picker mode.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::{Mode, Picker};
    ///
    /// assert_eq!(Picker::new(Vec::new(), None).mode(), Mode::List);
    /// ```
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Currently highlighted entry: the shown sessions first, then "older" when sessions are
    /// hidden, then New session and Plain shell.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// assert_eq!(Picker::new(Vec::new(), None).selected(), 0);
    /// ```
    pub const fn selected(&self) -> usize {
        self.selected
    }

    /// Current text in the new-session name prompt.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// assert_eq!(Picker::new(Vec::new(), None).input(), "");
    /// ```
    pub fn input(&self) -> &str {
        &self.input
    }

    /// Current inline validation error in the name prompt, if any.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// assert!(Picker::new(Vec::new(), None).validation_error().is_none());
    /// ```
    pub fn validation_error(&self) -> Option<&str> {
        self.validation_error.as_deref()
    }

    /// Session-listing error message, if `zellij list-sessions` failed.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// let picker = Picker::new(Vec::new(), Some("socket error".to_owned()));
    /// assert_eq!(picker.list_error(), Some("socket error"));
    /// ```
    pub fn list_error(&self) -> Option<&str> {
        self.list_error.as_deref()
    }

    /// Discovered sessions held by this picker.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// assert!(Picker::new(Vec::new(), None).sessions().is_empty());
    /// ```
    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    /// Apply one [`Key`] event and return the next [`Step`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::{Choice, Key, Picker, Step};
    ///
    /// let mut picker = Picker::new(Vec::new(), None);
    /// assert_eq!(picker.handle(Key::Char('s')), Step::Done(Choice::Shell));
    /// ```
    pub fn handle(&mut self, key: Key) -> Step {
        self.notice = None;
        if key == Key::CtrlC {
            return Step::Done(Choice::Shell);
        }

        match self.mode {
            Mode::List => self.handle_list(key),
            Mode::NamePrompt => self.handle_prompt(key),
            Mode::ConfirmDelete => self.handle_confirm(key),
        }
    }

    fn handle_list(&mut self, key: Key) -> Step {
        let last = self.total_items().saturating_sub(1);
        match key {
            Key::Up | Key::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
                Step::Continue
            }
            Key::Down | Key::Char('j') => {
                self.selected = (self.selected + 1).min(last);
                Step::Continue
            }
            Key::Enter => self.activate_selected(),
            Key::Char('n') => {
                self.selected = self.new_session_index();
                self.enter_name_prompt();
                Step::Continue
            }
            Key::Char('s') | Key::Esc => Step::Done(Choice::Shell),
            Key::Delete | Key::Char('d') => {
                self.request_delete();
                Step::Continue
            }
            Key::Backspace | Key::Char(_) | Key::CtrlC => Step::Continue,
        }
    }

    pub(crate) fn enter_name_prompt(&mut self) {
        self.mode = Mode::NamePrompt;
        self.input.clear();
        self.validation_error = None;
    }

    fn handle_prompt(&mut self, key: Key) -> Step {
        match key {
            Key::Enter => {
                if self.input.is_empty() {
                    return Step::Done(Choice::Create(None));
                }
                match SessionName::new(&self.input) {
                    Ok(name) => Step::Done(Choice::Create(Some(name))),
                    Err(err) => {
                        self.validation_error = Some(err.to_string());
                        Step::Continue
                    }
                }
            }
            Key::Esc => {
                self.mode = Mode::List;
                self.validation_error = None;
                Step::Continue
            }
            Key::Backspace => {
                let _ = self.input.pop();
                self.validation_error = None;
                Step::Continue
            }
            Key::Char(ch) => {
                if !ch.is_control() && self.input.chars().count() < MAX_PROMPT_BUFFER {
                    self.input.push(ch);
                    self.validation_error = None;
                }
                Step::Continue
            }
            Key::Up | Key::Down | Key::CtrlC | Key::Delete => Step::Continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::name::SessionName;
    use crate::sessions::SessionState;

    use super::*;

    fn sample_sessions() -> Vec<Session> {
        vec![
            Session {
                name: SessionName::new("alpha").unwrap(),
                state: SessionState::Current,
            },
            Session {
                name: SessionName::new("beta").unwrap(),
                state: SessionState::Running,
            },
            Session {
                name: SessionName::new("work").unwrap(),
                state: SessionState::Exited,
            },
        ]
    }

    #[test]
    fn list_navigation_up_down_and_jk_with_clamping() {
        let mut picker = Picker::new(sample_sessions(), None);
        // 3 sessions + New session (3) + Plain shell (4)
        assert_eq!(picker.selected(), 0);
        assert_eq!(picker.handle(Key::Up), Step::Continue);
        assert_eq!(picker.selected(), 0);
        assert_eq!(picker.handle(Key::Char('k')), Step::Continue);
        assert_eq!(picker.selected(), 0);

        assert_eq!(picker.handle(Key::Down), Step::Continue);
        assert_eq!(picker.selected(), 1);
        assert_eq!(picker.handle(Key::Char('j')), Step::Continue);
        assert_eq!(picker.selected(), 2);
        assert_eq!(picker.handle(Key::Down), Step::Continue);
        assert_eq!(picker.selected(), 3);
        assert_eq!(picker.handle(Key::Char('j')), Step::Continue);
        assert_eq!(picker.selected(), 4);
        assert_eq!(picker.handle(Key::Down), Step::Continue);
        assert_eq!(picker.selected(), 4);

        assert_eq!(picker.handle(Key::Char('k')), Step::Continue);
        assert_eq!(picker.selected(), 3);
    }

    #[test]
    fn enter_on_running_and_exited_sessions_returns_attach() {
        let mut picker = Picker::new(sample_sessions(), None);
        assert_eq!(
            picker.handle(Key::Enter),
            Step::Done(Choice::Attach(SessionName::new("alpha").unwrap()))
        );

        let mut picker = Picker::new(sample_sessions(), None);
        picker.handle(Key::Down);
        picker.handle(Key::Down);
        assert_eq!(
            picker.handle(Key::Enter),
            Step::Done(Choice::Attach(SessionName::new("work").unwrap()))
        );
    }

    #[test]
    fn enter_on_plain_shell_or_s_or_esc_or_ctrl_c_picks_shell() {
        let mut p1 = Picker::new(sample_sessions(), None);
        for _ in 0..4 {
            p1.handle(Key::Down);
        }
        assert_eq!(p1.handle(Key::Enter), Step::Done(Choice::Shell));

        let mut p2 = Picker::new(sample_sessions(), None);
        assert_eq!(p2.handle(Key::Char('s')), Step::Done(Choice::Shell));

        let mut p3 = Picker::new(sample_sessions(), None);
        assert_eq!(p3.handle(Key::Esc), Step::Done(Choice::Shell));

        let mut p4 = Picker::new(sample_sessions(), None);
        assert_eq!(p4.handle(Key::CtrlC), Step::Done(Choice::Shell));
    }

    #[test]
    fn shortcut_n_and_enter_on_new_session_open_name_prompt() {
        let mut p1 = Picker::new(sample_sessions(), None);
        assert_eq!(p1.handle(Key::Char('n')), Step::Continue);
        assert_eq!(p1.mode(), Mode::NamePrompt);
        assert_eq!(p1.selected(), 3);

        let mut p2 = Picker::new(sample_sessions(), None);
        for _ in 0..3 {
            p2.handle(Key::Down);
        }
        assert_eq!(p2.handle(Key::Enter), Step::Continue);
        assert_eq!(p2.mode(), Mode::NamePrompt);
    }

    #[test]
    fn name_prompt_creates_unnamed_on_empty_enter() {
        let mut picker = Picker::new(sample_sessions(), None);
        picker.handle(Key::Char('n'));
        assert_eq!(picker.handle(Key::Enter), Step::Done(Choice::Create(None)));
    }

    #[test]
    fn name_prompt_typing_backspace_and_valid_enter_creates_named() {
        let mut picker = Picker::new(sample_sessions(), None);
        picker.handle(Key::Char('n'));
        for ch in ['d', 'e', 'v', 'x'] {
            assert_eq!(picker.handle(Key::Char(ch)), Step::Continue);
        }
        assert_eq!(picker.handle(Key::Backspace), Step::Continue);
        assert_eq!(picker.input(), "dev");
        assert_eq!(
            picker.handle(Key::Enter),
            Step::Done(Choice::Create(Some(SessionName::new("dev").unwrap())))
        );
    }

    #[test]
    fn name_prompt_rejects_invalid_name_stays_in_prompt_and_clears_on_edit() {
        let mut picker = Picker::new(sample_sessions(), None);
        picker.handle(Key::Char('n'));
        picker.handle(Key::Char('-'));
        picker.handle(Key::Char('b'));
        assert_eq!(picker.handle(Key::Enter), Step::Continue);
        assert_eq!(picker.mode(), Mode::NamePrompt);
        assert_eq!(
            picker.validation_error(),
            Some("Use letters, digits, dot, dash, underscore (max 64).")
        );

        // Editing clears validation error
        picker.handle(Key::Backspace);
        assert!(picker.validation_error().is_none());
        picker.handle(Key::Backspace);
        picker.handle(Key::Backspace); // safe on empty
        picker.handle(Key::Char('o'));
        picker.handle(Key::Char('k'));
        assert_eq!(
            picker.handle(Key::Enter),
            Step::Done(Choice::Create(Some(SessionName::new("ok").unwrap())))
        );
    }

    #[test]
    fn name_prompt_esc_cancels_to_list_and_ctrl_c_picks_shell() {
        let mut picker = Picker::new(sample_sessions(), None);
        picker.handle(Key::Char('n'));
        picker.handle(Key::Char('-'));
        picker.handle(Key::Enter);
        assert!(picker.validation_error().is_some());

        assert_eq!(picker.handle(Key::Esc), Step::Continue);
        assert_eq!(picker.mode(), Mode::List);
        assert!(picker.validation_error().is_none());

        picker.handle(Key::Char('n'));
        picker.handle(Key::Char('a'));
        assert_eq!(picker.handle(Key::CtrlC), Step::Done(Choice::Shell));
    }

    #[test]
    fn list_error_still_allows_new_session_and_plain_shell() {
        let mut picker = Picker::new(Vec::new(), Some("socket unavailable".to_owned()));
        let lines = picker.render_lines(80, 12);
        let joined = lines.join("\n");
        assert!(joined.contains("Could not list Zellij sessions: socket unavailable"));
        assert!(joined.contains("New session"));
        assert!(joined.contains("Plain shell"));

        assert_eq!(picker.handle(Key::Down), Step::Continue);
        assert_eq!(picker.handle(Key::Enter), Step::Done(Choice::Shell));
    }

    #[test]
    fn render_fits_20x5_with_text_only_markers_and_scrolls_selection() {
        let mut picker = Picker::new(sample_sessions(), None);
        for _ in 0..4 {
            picker.handle(Key::Down);
        }
        let lines = picker.render_lines(20, 5);
        assert!(!lines.is_empty());
        assert!(lines.len() <= 5, "lines exceeded height 5: {lines:?}");
        for line in &lines {
            assert!(
                line.chars().count() <= 20,
                "line exceeded width 20: {line:?}"
            );
            assert!(!line.contains('\x1b'), "render_lines must have no ANSI");
        }
        assert!(
            lines.iter().any(|l| l.starts_with("> ")),
            "selected row must be visible with '> ' marker: {lines:?}"
        );
    }

    #[test]
    fn render_shows_exited_and_current_markers_and_prompt_state() {
        let mut picker = Picker::new(sample_sessions(), None);
        let list_view = picker.render_lines(80, 15).join("\n");
        assert!(list_view.contains("alpha"));
        assert!(list_view.contains("[current]"));
        assert!(list_view.contains("beta"));
        assert!(list_view.contains("[running]"));
        assert!(list_view.contains("work"));
        assert!(list_view.contains("[exited]"));

        picker.handle(Key::Char('n'));
        picker.handle(Key::Char('!'));
        picker.handle(Key::Enter);
        let prompt_view = picker.render_lines(80, 15).join("\n");
        assert!(prompt_view.contains("New session"));
        assert!(prompt_view.contains("Use letters, digits, dot, dash, underscore (max 64)."));
    }
}
