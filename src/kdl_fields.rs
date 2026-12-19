//! A small reader for the few fields the picker needs from Zellij's saved session files.
//!
//! Zellij writes `session-metadata.kdl` and `session-layout.kdl` in KDL. The picker needs three
//! values from them: the session name, the number of tabs and the layout's directory. This
//! module scans the node structure (names, first string argument, nesting) and nothing else; it
//! is not a KDL parser. Syntax that Zellij's own writer never produces (raw strings, type
//! annotations, slash-dash comments, line continuations) is refused, and the caller then shows
//! the session by name and age only.

use std::iter::Peekable;
use std::str::Chars;

use thiserror::Error;

/// Nesting deeper than this is refused. Zellij's layouts stay far below it.
const MAX_DEPTH: usize = 128;

/// Why a saved session file could not be read.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{KdlFieldError, read_metadata_fields};
///
/// assert_eq!(
///     read_metadata_fields("name \"cut"),
///     Err(KdlFieldError::UnterminatedString)
/// );
/// ```
#[derive(Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum KdlFieldError {
    /// A quoted string has no closing quote.
    #[error("a quoted string is not closed")]
    UnterminatedString,
    /// A quoted string holds an escape this reader does not know.
    #[error("a quoted string holds an unknown escape")]
    InvalidEscape,
    /// A block is closed that was never opened, or the text ends inside a block.
    #[error("the braces do not match")]
    UnbalancedBraces,
    /// Blocks are nested deeper than this reader accepts.
    #[error("the blocks are nested too deeply")]
    TooDeep,
    /// The text uses syntax this reader does not read.
    #[error("the text uses syntax this reader does not read")]
    UnsupportedSyntax,
}

/// The fields read from a `session-metadata.kdl` file.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::read_metadata_fields;
///
/// let fields = read_metadata_fields("name \"work\"\ntabs {\n    tab {\n    }\n}\n")?;
/// assert_eq!(fields.name.as_deref(), Some("work"));
/// assert_eq!(fields.tabs, Some(1));
/// # Ok::<(), ouro_terminal_picker::KdlFieldError>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataFields {
    /// The string argument of the first top-level `name` node: the session name.
    pub name: Option<String>,
    /// The number of `tab` nodes in the top-level `tabs` block; `None` without such a block.
    pub tabs: Option<usize>,
}

/// The fields read from a `session-layout.kdl` file.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::read_layout_fields;
///
/// let fields = read_layout_fields("layout {\n    cwd \"/srv/app\"\n    tab\n    tab\n}\n")?;
/// assert_eq!(fields.cwd.as_deref(), Some("/srv/app"));
/// assert_eq!(fields.tabs, Some(2));
/// # Ok::<(), ouro_terminal_picker::KdlFieldError>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayoutFields {
    /// The string argument of the first `cwd` node directly inside `layout`: the directory all
    /// panes of the session share.
    pub cwd: Option<String>,
    /// The number of `tab` nodes directly inside `layout` (the `tab` nodes of swap layouts are
    /// deeper and do not count); `None` without a `layout` block.
    pub tabs: Option<usize>,
}

/// Read the session name and the tab count from the text of a `session-metadata.kdl` file.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::read_metadata_fields;
///
/// let fields = read_metadata_fields("connected_clients 0\n")?;
/// assert_eq!((fields.name, fields.tabs), (None, None));
/// # Ok::<(), ouro_terminal_picker::KdlFieldError>(())
/// ```
pub fn read_metadata_fields(text: &str) -> Result<MetadataFields, KdlFieldError> {
    let mut fields = MetadataFields::default();
    let mut name_seen = false;
    scan(text, &mut |ancestors, node, argument| match ancestors {
        [] if node == "name" && !name_seen => {
            name_seen = true;
            fields.name = argument.map(ToOwned::to_owned);
        }
        [] if node == "tabs" => {
            fields.tabs.get_or_insert(0);
        }
        [parent] if parent == "tabs" && node == "tab" => {
            fields.tabs = Some(fields.tabs.unwrap_or(0).saturating_add(1));
        }
        _ => {}
    })?;
    Ok(fields)
}

/// Read the directory and the tab count from the text of a `session-layout.kdl` file.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::read_layout_fields;
///
/// let fields = read_layout_fields("layout {\n    tab cwd=\"/not/this\" {\n        pane\n    }\n}\n")?;
/// assert_eq!((fields.cwd, fields.tabs), (None, Some(1)));
/// # Ok::<(), ouro_terminal_picker::KdlFieldError>(())
/// ```
pub fn read_layout_fields(text: &str) -> Result<LayoutFields, KdlFieldError> {
    let mut fields = LayoutFields::default();
    let mut cwd_seen = false;
    scan(text, &mut |ancestors, node, argument| match ancestors {
        [] if node == "layout" => {
            fields.tabs.get_or_insert(0);
        }
        [parent] if parent == "layout" && node == "cwd" && !cwd_seen => {
            cwd_seen = true;
            fields.cwd = argument.map(ToOwned::to_owned);
        }
        [parent] if parent == "layout" && node == "tab" => {
            fields.tabs = Some(fields.tabs.unwrap_or(0).saturating_add(1));
        }
        _ => {}
    })?;
    Ok(fields)
}

/// The node being read: its name, and its first argument when that is a string.
#[derive(Default)]
struct Node {
    name: Option<String>,
    first_argument: Option<String>,
    argument_seen: bool,
    property_value_expected: bool,
}

impl Node {
    /// Take the next value of the node. `text` is `Some` for a quoted string.
    fn accept(&mut self, bare: String, text: Option<String>, is_property_key: bool) {
        if self.property_value_expected {
            self.property_value_expected = false;
        } else if is_property_key {
            self.property_value_expected = true;
        } else if self.name.is_none() {
            self.name = Some(text.unwrap_or(bare));
        } else if !self.argument_seen {
            self.argument_seen = true;
            self.first_argument = text;
        }
    }
}

type Visit<'a> = dyn FnMut(&[String], &str, Option<&str>) + 'a;

/// Report the node read so far, if any, and start a new one.
fn finish(ancestors: &[String], node: &mut Node, visit: &mut Visit<'_>) {
    let done = std::mem::take(node);
    if let Some(name) = done.name {
        visit(ancestors, &name, done.first_argument.as_deref());
    }
}

/// Walk the nodes of `text`, calling `visit` with the names of the enclosing nodes, the node's
/// name and its first argument when that is a quoted string.
fn scan(text: &str, visit: &mut Visit<'_>) -> Result<(), KdlFieldError> {
    let mut chars = text.chars().peekable();
    let mut ancestors: Vec<String> = Vec::new();
    let mut node = Node::default();

    while let Some(ch) = chars.next() {
        match ch {
            '\n' | '\r' | ';' => finish(&ancestors, &mut node, visit),
            '\u{feff}' => {}
            ch if ch.is_whitespace() => {}
            '/' => match chars.next() {
                Some('/') => {
                    for next in chars.by_ref() {
                        if next == '\n' {
                            break;
                        }
                    }
                    finish(&ancestors, &mut node, visit);
                }
                Some('*') => skip_block_comment(&mut chars)?,
                _ => return Err(KdlFieldError::UnsupportedSyntax),
            },
            '"' => {
                let text = read_string(&mut chars)?;
                let is_key = chars.next_if_eq(&'=').is_some();
                node.accept(String::new(), Some(text), is_key);
            }
            '{' => {
                let Some(name) = node.name.clone() else {
                    return Err(KdlFieldError::UnsupportedSyntax);
                };
                finish(&ancestors, &mut node, visit);
                if ancestors.len() >= MAX_DEPTH {
                    return Err(KdlFieldError::TooDeep);
                }
                ancestors.push(name);
            }
            '}' => {
                finish(&ancestors, &mut node, visit);
                if ancestors.pop().is_none() {
                    return Err(KdlFieldError::UnbalancedBraces);
                }
            }
            '(' | ')' | '\\' | '=' => return Err(KdlFieldError::UnsupportedSyntax),
            first => {
                let mut bare = String::from(first);
                while let Some(next) = chars.next_if(|c| !ends_bare_value(*c)) {
                    bare.push(next);
                }
                if chars.peek() == Some(&'"') {
                    // A raw string (`r"…"`, `#"…"#`) or text glued to a string.
                    return Err(KdlFieldError::UnsupportedSyntax);
                }
                let is_key = chars.next_if_eq(&'=').is_some();
                node.accept(bare, None, is_key);
            }
        }
    }

    finish(&ancestors, &mut node, visit);
    if ancestors.is_empty() {
        Ok(())
    } else {
        Err(KdlFieldError::UnbalancedBraces)
    }
}

/// Whether `ch` ends an identifier, number or keyword.
fn ends_bare_value(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '{' | '}' | ';' | '=' | '"' | '(' | ')' | '\\' | '/')
}

/// Skip a `/* … */` comment (they nest); the opening `/*` is already consumed.
fn skip_block_comment(chars: &mut Peekable<Chars<'_>>) -> Result<(), KdlFieldError> {
    let mut depth = 1_usize;
    while let Some(ch) = chars.next() {
        if ch == '*' && chars.next_if_eq(&'/').is_some() {
            depth -= 1;
            if depth == 0 {
                return Ok(());
            }
        } else if ch == '/' && chars.next_if_eq(&'*').is_some() {
            depth += 1;
        }
    }
    Err(KdlFieldError::UnsupportedSyntax)
}

/// Read a quoted string; the opening quote is already consumed.
fn read_string(chars: &mut Peekable<Chars<'_>>) -> Result<String, KdlFieldError> {
    let mut out = String::new();
    loop {
        match chars.next().ok_or(KdlFieldError::UnterminatedString)? {
            '"' => return Ok(out),
            '\\' => out.push(read_escape(chars)?),
            ch => out.push(ch),
        }
    }
}

/// Read the escape after a backslash inside a quoted string.
fn read_escape(chars: &mut Peekable<Chars<'_>>) -> Result<char, KdlFieldError> {
    match chars.next().ok_or(KdlFieldError::UnterminatedString)? {
        'n' => Ok('\n'),
        'r' => Ok('\r'),
        't' => Ok('\t'),
        'b' => Ok('\u{8}'),
        'f' => Ok('\u{c}'),
        's' => Ok(' '),
        ch @ ('\\' | '"' | '/') => Ok(ch),
        'u' => {
            if chars.next() != Some('{') {
                return Err(KdlFieldError::InvalidEscape);
            }
            let mut code: u32 = 0;
            let mut digits = 0_usize;
            loop {
                let ch = chars.next().ok_or(KdlFieldError::UnterminatedString)?;
                if ch == '}' {
                    break;
                }
                let digit = ch.to_digit(16).ok_or(KdlFieldError::InvalidEscape)?;
                digits += 1;
                if digits > 6 {
                    return Err(KdlFieldError::InvalidEscape);
                }
                code = code * 16 + digit;
            }
            if digits == 0 {
                return Err(KdlFieldError::InvalidEscape);
            }
            char::from_u32(code).ok_or(KdlFieldError::InvalidEscape)
        }
        _ => Err(KdlFieldError::InvalidEscape),
    }
}
