//! Cleaning of text that comes from Zellij or from its files before it is shown.

use crate::sessions::strip_ansi;

/// Remove escape sequences, control characters and invisible direction marks from `input`.
///
/// Everything the picker shows that Zellij or one of its files supplied (a directory, an age, an
/// error message) passes through this function first, so no such text can move the cursor, clear
/// the screen, set the window title or reorder what is displayed.
///
/// Removed: ANSI CSI and OSC sequences and other escape sequences (as [`strip_ansi`] does), every
/// Unicode control character (C0, DEL and C1, so tab, carriage return and newline too), and the
/// zero-width and bidirectional formatting characters.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::strip_controls;
///
/// assert_eq!(strip_controls("/srv/\x1b[31mapp\x1b[0m\x07\r\n"), "/srv/app");
/// assert_eq!(strip_controls("caf\u{e9}"), "caf\u{e9}");
/// ```
pub fn strip_controls(input: &str) -> String {
    strip_ansi(input)
        .chars()
        .filter(|ch| !ch.is_control() && !is_invisible_format(*ch))
        .collect()
}

/// Zero-width and bidirectional formatting characters: invisible, and able to hide or reorder
/// the text around them.
const fn is_invisible_format(ch: char) -> bool {
    matches!(
        ch,
        '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{feff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_ordinary_text_of_any_script() {
        for text in ["", "plain", "~/code/app v2 (old)", "é ü ß", "日本語", "a b"] {
            assert_eq!(strip_controls(text), text);
        }
    }

    #[test]
    fn removes_every_c0_and_c1_control_character() {
        for code in (0..0x20_u32).chain(0x7f..0xa0) {
            let ch = char::from_u32(code).unwrap();
            if ch == '\x1b' {
                continue; // starts an escape sequence, which takes the next character with it
            }
            assert_eq!(strip_controls(&format!("a{ch}b")), "ab", "U+{code:04X}");
        }
    }

    #[test]
    fn is_idempotent() {
        let once = strip_controls("\x1b[1mx\x1b]0;t\x07y\u{202e}z\x1b");
        assert_eq!(once, "xyz");
        assert_eq!(strip_controls(&once), once);
    }
}
