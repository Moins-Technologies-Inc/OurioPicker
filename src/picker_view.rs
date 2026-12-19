//! Text layout of the picker: the list, the name prompt and the delete question.
//!
//! Layout only produces plain lines; `term.rs` puts them on the screen.

use crate::picker::{Mode, Picker};
use crate::rows::{session_row_text, truncate};
use crate::sanitize::strip_controls;
use crate::sessions::SessionState;

const LIST_HELP: &str = "Enter: open | n: new | d: delete | s/Esc: shell";

impl Picker {
    /// Render the picker as plain, width-bounded lines suitable for terminals `20x5` and wider.
    ///
    /// No line takes more than `width` terminal columns (a wide character counts as two) and
    /// there are at most `height` lines.
    ///
    /// Uses text-only markers (`> `, `[current]`, `[running]`, `[exited]`) and no colour escapes.
    /// A session row shows name, state, age, tab count and directory as far as they are known
    /// and fit (see [`session_row_text`]). No line holds a control character: every text that
    /// came from Zellij or its files is cleaned with [`strip_controls`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Picker;
    ///
    /// let picker = Picker::new(Vec::new(), None);
    /// let lines = picker.render_lines(40, 10);
    /// assert!(!lines.is_empty());
    /// assert!(lines.len() <= 10);
    /// assert!(lines.iter().all(|l| l.chars().count() <= 40));
    /// ```
    pub fn render_lines(&self, width: u16, height: u16) -> Vec<String> {
        let max_w = usize::from(width.max(1));
        let max_h = usize::from(height.max(1));

        let lines = match self.mode {
            Mode::List => self.render_list(max_w, max_h),
            Mode::NamePrompt => self.render_prompt(max_w, max_h),
            Mode::ConfirmDelete => self.render_confirm(max_w, max_h),
        };
        // Last line of defence: whatever a line was built from, it reaches the terminal clean.
        lines.iter().map(|line| strip_controls(line)).collect()
    }

    fn render_list(&self, max_w: usize, max_h: usize) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(truncate("Zellij sessions", max_w));

        if let Some(err) = &self.list_error
            && max_h >= 4
        {
            lines.push(truncate(
                &format!("Could not list Zellij sessions: {}", strip_controls(err)),
                max_w,
            ));
        }

        let footer_budget = usize::from(max_h >= 5);
        let available_rows = max_h
            .saturating_sub(lines.len())
            .saturating_sub(footer_budget)
            .max(1);

        let all_rows = self.list_rows(max_w);
        let total = all_rows.len();
        let start = if total <= available_rows {
            0
        } else {
            let half = available_rows / 2;
            let ideal = self.selected.saturating_sub(half);
            ideal.min(total.saturating_sub(available_rows))
        };

        lines.extend(all_rows.into_iter().skip(start).take(available_rows));

        if footer_budget == 1 && lines.len() < max_h {
            lines.push(truncate(self.notice.unwrap_or(LIST_HELP), max_w));
        }

        lines.truncate(max_h);
        lines
    }

    /// One line per entry, each at most `max_w` columns: the shown sessions, "older" when
    /// sessions are hidden, New session, Plain shell.
    fn list_rows(&self, max_w: usize) -> Vec<String> {
        let marker = |index: usize| if index == self.selected { "> " } else { "  " };
        let visible = self.visible_sessions();
        let mut rows = Vec::with_capacity(self.total_items());

        let sessions = self.sessions.iter().zip(&self.details).take(visible);
        for (index, (session, details)) in sessions.enumerate() {
            let tag = match session.state {
                SessionState::Current => "[current]",
                SessionState::Running => "[running]",
                SessionState::Exited => "[exited]",
            };
            rows.push(session_row_text(
                marker(index),
                session.name.as_str(),
                tag,
                details,
                max_w,
            ));
        }

        let mut index = visible;
        let hidden = self.hidden_sessions();
        if hidden > 0 {
            let text = format!("{}Older ({hidden} more)", marker(index));
            rows.push(truncate(&text, max_w));
            index += 1;
        }
        let text = format!("{}New session (n)", marker(index));
        rows.push(truncate(&text, max_w));
        let text = format!("{}Plain shell (s/Esc)", marker(index + 1));
        rows.push(truncate(&text, max_w));
        rows
    }

    fn render_prompt(&self, max_w: usize, max_h: usize) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(truncate("New session name (blank = auto)", max_w));
        lines.push(truncate(&format!("> {}_", self.input), max_w));
        if let Some(err) = &self.validation_error {
            lines.push(truncate(err, max_w));
        }
        if lines.len() < max_h {
            lines.push(truncate("Enter: create | Esc: back", max_w));
        }
        lines.truncate(max_h);
        lines
    }

    fn render_confirm(&self, max_w: usize, max_h: usize) -> Vec<String> {
        let name = self
            .sessions
            .get(self.selected)
            .map_or("", |session| session.name.as_str());
        let mut lines = vec![
            truncate("Delete this session?", max_w),
            truncate(&format!("  {name}"), max_w),
            truncate("y: yes | n/Esc: no", max_w),
        ];
        lines.truncate(max_h);
        lines
    }
}
