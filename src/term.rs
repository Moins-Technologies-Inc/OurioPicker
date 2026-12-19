//! Terminal raw-mode, alternate-screen lifecycle, panic restoration, and key mapping.

use std::env;
use std::io::{self, IsTerminal, Write};
use std::sync::Once;

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, SetAttribute};
use crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
    enable_raw_mode, size,
};
use crossterm::{execute, queue};
use thiserror::Error;

use crate::launch::Choice;
use crate::name::SessionName;
use crate::picker::{Key, Picker, Step};
use crate::recheck::RefusedAttach;
use crate::sessions::SessionState;

static PANIC_HOOK_ONCE: Once = Once::new();

/// Errors from terminal I/O during picker interaction.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::TerminalError;
///
/// let err = TerminalError::Io {
///     source: std::io::Error::from(std::io::ErrorKind::BrokenPipe),
/// };
/// assert!(err.to_string().contains("terminal I/O"));
/// ```
#[derive(Debug, Error)]
pub enum TerminalError {
    /// Underlying terminal read/write failure.
    #[error("terminal I/O error: {source}")]
    Io {
        /// Underlying OS error.
        #[source]
        source: io::Error,
    },
}

/// Map a [`crossterm::event::KeyEvent`] to a pure picker [`Key`].
///
/// Ignores key-release events so protocols that emit release events do not duplicate actions.
///
/// # Examples
///
/// ```
/// use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
/// use ouro_terminal_picker::{Key, map_key_event};
///
/// let ev = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
/// assert_eq!(map_key_event(ev), Some(Key::CtrlC));
/// ```
pub fn map_key_event(event: KeyEvent) -> Option<Key> {
    if event.kind == KeyEventKind::Release {
        return None;
    }

    if event.modifiers.contains(KeyModifiers::CONTROL) {
        return match event.code {
            KeyCode::Char('c' | 'C') => Some(Key::CtrlC),
            _ => None,
        };
    }

    if event.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }

    match event.code {
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        KeyCode::Enter => Some(Key::Enter),
        KeyCode::Esc => Some(Key::Esc),
        KeyCode::Backspace => Some(Key::Backspace),
        KeyCode::Delete => Some(Key::Delete),
        KeyCode::Char(ch) => Some(Key::Char(ch)),
        _ => None,
    }
}

/// Return `true` when both stdin and stdout are connected to an interactive terminal.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::is_interactive_tty;
///
/// let _ = is_interactive_tty();
/// ```
pub fn is_interactive_tty() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Return `true` when `NO_COLOR` is set and non-empty.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::no_color_enabled;
///
/// let _ = no_color_enabled();
/// ```
pub fn no_color_enabled() -> bool {
    env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
}

/// Best-effort restoration of main screen, cursor visibility, and cooked mode.
///
/// Safe to call multiple times or from a panic hook.
///
/// # Examples
///
/// ```no_run
/// use ouro_terminal_picker::restore_terminal;
///
/// restore_terminal();
/// ```
pub fn restore_terminal() {
    let _ = disable_raw_mode();
    let mut stdout = io::stdout();
    let _ = execute!(
        stdout,
        SetAttribute(Attribute::Reset),
        Show,
        LeaveAlternateScreen
    );
    let _ = stdout.flush();
}

/// Install a panic hook that restores the terminal before reporting a short notice.
///
/// # Examples
///
/// ```no_run
/// use ouro_terminal_picker::install_panic_hook;
///
/// install_panic_hook();
/// ```
pub fn install_panic_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|_info| {
            restore_terminal();
            let _ = writeln!(
                io::stderr(),
                "ouro-terminal-picker encountered an internal error; opening your shell."
            );
        }));
    });
}

/// RAII guard that enables raw mode and enters the alternate screen, restoring cooked mode
/// and the main screen unconditionally on drop (including during stack unwinding).
///
/// # Examples
///
/// ```no_run
/// use ouro_terminal_picker::TerminalGuard;
///
/// let _guard = TerminalGuard::enter()?;
/// # Ok::<(), ouro_terminal_picker::TerminalError>(())
/// ```
#[derive(Debug)]
pub struct TerminalGuard;

impl TerminalGuard {
    /// Enter raw mode, switch to the alternate screen, and hide the cursor.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ouro_terminal_picker::TerminalGuard;
    ///
    /// let guard = TerminalGuard::enter()?;
    /// drop(guard);
    /// # Ok::<(), ouro_terminal_picker::TerminalError>(())
    /// ```
    pub fn enter() -> Result<Self, TerminalError> {
        enable_raw_mode().map_err(|source| TerminalError::Io { source })?;
        let mut stdout = io::stdout();
        if let Err(source) = execute!(stdout, EnterAlternateScreen, Hide) {
            let _ = disable_raw_mode();
            return Err(TerminalError::Io { source });
        }
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

fn draw(picker: &Picker, no_color: bool) -> Result<(), TerminalError> {
    let (width, height) = size().unwrap_or((80, 24));
    let lines = picker.render_lines(width, height);
    let mut stdout = io::stdout();

    queue!(stdout, MoveTo(0, 0), Clear(ClearType::All))
        .map_err(|source| TerminalError::Io { source })?;

    for (row_idx, line) in lines.iter().enumerate() {
        let row = u16::try_from(row_idx).unwrap_or(u16::MAX);
        queue!(stdout, MoveTo(0, row)).map_err(|source| TerminalError::Io { source })?;
        let is_selected = line.starts_with("> ");
        if !no_color && is_selected {
            queue!(stdout, SetAttribute(Attribute::Reverse))
                .map_err(|source| TerminalError::Io { source })?;
        }
        stdout
            .write_all(line.as_bytes())
            .map_err(|source| TerminalError::Io { source })?;
        if !no_color && is_selected {
            queue!(stdout, SetAttribute(Attribute::Reset))
                .map_err(|source| TerminalError::Io { source })?;
        }
    }

    stdout
        .flush()
        .map_err(|source| TerminalError::Io { source })?;
    Ok(())
}

/// Run the interactive alternate-screen TUI for `picker`, restoring the terminal on every exit.
///
/// A confirmed delete is refused (nothing is deleted); use [`run_tui_with`] to delete sessions.
///
/// # Examples
///
/// ```no_run
/// use ouro_terminal_picker::{Picker, run_tui};
///
/// let mut picker = Picker::new(Vec::new(), None);
/// let choice = run_tui(&mut picker)?;
/// println!("selected kind: {}", choice.kind());
/// # Ok::<(), ouro_terminal_picker::TerminalError>(())
/// ```
pub fn run_tui(picker: &mut Picker) -> Result<Choice, TerminalError> {
    run_tui_with(picker, &mut |_| false)
}

/// Run the TUI like [`run_tui`], calling `delete` when the user confirmed the deletion of an
/// exited session. `delete` returns whether the session is gone; the picker then drops the row
/// or says that it could not be deleted, and goes on.
///
/// Enter on a session row is not checked here; [`run_tui_checked`] does that.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
/// use ouro_terminal_picker::{Picker, SessionName, delete_session, run_tui_with};
///
/// let mut picker = Picker::new(Vec::new(), None);
/// let mut delete = |name: &SessionName| delete_session(Path::new("zellij"), name).is_ok();
/// let choice = run_tui_with(&mut picker, &mut delete)?;
/// println!("selected kind: {}", choice.kind());
/// # Ok::<(), ouro_terminal_picker::TerminalError>(())
/// ```
pub fn run_tui_with(
    picker: &mut Picker,
    delete: &mut dyn FnMut(&SessionName) -> bool,
) -> Result<Choice, TerminalError> {
    run_tui_checked(picker, delete, &mut |_, _| Ok(()))
}

/// Run the TUI like [`run_tui_with`], and call `check` when Enter is pressed on a session row,
/// with the name of the row and the state the row shows.
///
/// When `check` passes, the result is [`Choice::Attach`] for that row. When it refuses, the
/// picker takes the rows and the notice of the refusal
/// ([`Picker::refuse_attach`]) and goes on: nothing is returned for that Enter.
/// [`recheck_attach`](crate::recheck_attach) is the check the binary uses. `check` is called
/// for no other key and never before the first key.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
/// use ouro_terminal_picker::{
///     Picker, SessionName, SessionState, delete_session, recheck_attach, run_tui_checked,
/// };
///
/// let zellij = Path::new("/usr/bin/zellij");
/// let mut picker = Picker::new(Vec::new(), None);
/// let mut delete = |name: &SessionName| delete_session(zellij, name).is_ok();
/// let mut check =
///     |name: &SessionName, shown: SessionState| recheck_attach(zellij, name, shown);
/// let choice = run_tui_checked(&mut picker, &mut delete, &mut check)?;
/// println!("selected kind: {}", choice.kind());
/// # Ok::<(), ouro_terminal_picker::TerminalError>(())
/// ```
pub fn run_tui_checked(
    picker: &mut Picker,
    delete: &mut dyn FnMut(&SessionName) -> bool,
    check: &mut dyn FnMut(&SessionName, SessionState) -> Result<(), RefusedAttach>,
) -> Result<Choice, TerminalError> {
    let _guard = TerminalGuard::enter()?;
    let no_color = no_color_enabled();

    loop {
        draw(picker, no_color)?;
        match event::read().map_err(|source| TerminalError::Io { source })? {
            Event::Key(key_event) => {
                let Some(key) = map_key_event(key_event) else {
                    continue;
                };
                match picker.handle(key) {
                    Step::Done(Choice::Attach(name)) => {
                        // A row always has a state; without one nothing is opened.
                        let Some(shown) = picker.session_state(&name) else {
                            continue;
                        };
                        match check(&name, shown) {
                            Ok(()) => return Ok(Choice::Attach(name)),
                            Err(refused) => picker.refuse_attach(refused),
                        }
                    }
                    Step::Done(choice) => return Ok(choice),
                    Step::Delete(name) => {
                        let deleted = delete(&name);
                        picker.finish_delete(&name, deleted);
                    }
                    Step::Continue => {}
                }
            }
            Event::Resize(_, _) => {}
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

    use super::*;

    #[test]
    fn maps_navigation_prompt_and_ctrl_c_keys() {
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
            Some(Key::Up)
        );
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            Some(Key::Down)
        );
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Some(Key::Enter)
        );
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Some(Key::Esc)
        );
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
            Some(Key::Backspace)
        );
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE)),
            Some(Key::Char('n'))
        );
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Key::CtrlC)
        );
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Char('C'), KeyModifiers::CONTROL)),
            Some(Key::CtrlC)
        );
    }

    #[test]
    fn ignores_release_events_and_other_control_chords() {
        let release = KeyEvent {
            code: KeyCode::Enter,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Release,
            state: KeyEventState::NONE,
        };
        assert_eq!(map_key_event(release), None);
        assert_eq!(
            map_key_event(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            None
        );
    }
}
