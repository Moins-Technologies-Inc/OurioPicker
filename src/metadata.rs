//! Tab count and directory of sessions, read from the files Zellij saves in its cache.
//!
//! Layout of the cache as Zellij 0.46.1 writes it (measured on disposable sessions):
//!
//! ```text
//! <cache>/zellij/contract_version_<n>/session_info/<id>/session-metadata.kdl
//! <cache>/zellij/contract_version_<n>/session_info/<id>/session-layout.kdl
//! ```
//!
//! `<id>` is a random identifier, not the session name. `session-metadata.kdl` holds the name
//! and the tabs; Zellij rewrites it while the session runs, leaves it behind when the server is
//! killed (a shutdown, a crash) and removes it when the session is ended on purpose.
//! `session-layout.kdl` holds the directory and stays for every session that can be resurrected.
//!
//! A folder is matched to a session through the name in its metadata file. A session that was
//! ended on purpose has no such file, so it gets no details and its row shows name and age only;
//! so does every session whenever anything here cannot be read.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::kdl_fields::{read_layout_fields, read_metadata_fields};
use crate::name::SessionName;

const METADATA_FILE: &str = "session-metadata.kdl";
const LAYOUT_FILE: &str = "session-layout.kdl";
const CONTRACT_PREFIX: &str = "contract_version_";
/// A larger file is not read. Saved metadata is a few kilobytes per tab.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// More folders than this are not looked at.
const MAX_FOLDERS: usize = 1024;

/// What Zellij's saved files say about one session.
///
/// The directory is the text from the file: clean it with
/// [`display_directory`](crate::display_directory) before showing it.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::SessionDetails;
///
/// let details = SessionDetails { tabs: Some(3), directory: None };
/// assert_eq!(details.tabs, Some(3));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionDetails {
    /// Number of tabs, when it is known and not zero.
    pub tabs: Option<usize>,
    /// The directory all panes of the session share, from the saved layout.
    pub directory: Option<String>,
}

/// Why the saved session files could not be used. Every case means "show name and age".
///
/// # Examples
///
/// ```
/// use std::path::Path;
/// use ouro_terminal_picker::{MetadataError, session_info_dir};
///
/// let err = session_info_dir(Path::new("/nonexistent/zellij")).unwrap_err();
/// assert!(matches!(err, MetadataError::NoSessionInfo));
/// ```
#[derive(Debug, Error)]
pub enum MetadataError {
    /// Neither `XDG_CACHE_HOME` nor `HOME` names an absolute directory.
    #[error("no cache directory is known")]
    NoCacheDir,
    /// The cache holds no `contract_version_<n>/session_info` directory.
    #[error("Zellij's cache holds no session metadata directory")]
    NoSessionInfo,
    /// The session metadata directory could not be listed.
    #[error("failed to read Zellij's session metadata directory: {source}")]
    Io {
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
}

/// Zellij's cache directory: `$XDG_CACHE_HOME/zellij`, else `$HOME/.cache/zellij`.
///
/// A variable that is empty or not an absolute path is ignored.
///
/// # Examples
///
/// ```
/// use std::ffi::OsStr;
/// use std::path::PathBuf;
/// use ouro_terminal_picker::zellij_cache_dir;
///
/// assert_eq!(
///     zellij_cache_dir(None, Some(OsStr::new("/srv/user"))),
///     Some(PathBuf::from("/srv/user/.cache/zellij"))
/// );
/// assert_eq!(zellij_cache_dir(None, None), None);
/// ```
pub fn zellij_cache_dir(xdg_cache_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    absolute(xdg_cache_home)
        .map(|cache| cache.join("zellij"))
        .or_else(|| absolute(home).map(|home| home.join(".cache").join("zellij")))
}

/// The value as a path when it is an absolute one.
fn absolute(value: Option<&OsStr>) -> Option<&Path> {
    value.map(Path::new).filter(|path| path.is_absolute())
}

/// The `session_info` directory of the newest `contract_version_<n>` inside `cache_dir`.
///
/// # Examples
///
/// ```
/// use std::path::Path;
/// use ouro_terminal_picker::session_info_dir;
///
/// assert!(session_info_dir(Path::new("/nonexistent/zellij")).is_err());
/// ```
pub fn session_info_dir(cache_dir: &Path) -> Result<PathBuf, MetadataError> {
    let entries = fs::read_dir(cache_dir).map_err(|_| MetadataError::NoSessionInfo)?;
    let mut newest: Option<(u64, PathBuf)> = None;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(version) = file_name
            .to_str()
            .and_then(|name| name.strip_prefix(CONTRACT_PREFIX))
            .and_then(|digits| digits.parse::<u64>().ok())
        else {
            continue;
        };
        let info = entry.path().join("session_info");
        if is_real_dir(&info) && newest.as_ref().is_none_or(|(best, _)| version > *best) {
            newest = Some((version, info));
        }
    }
    newest
        .map(|(_, info)| info)
        .ok_or(MetadataError::NoSessionInfo)
}

/// Read the details of every session whose folder in `session_info` names it.
///
/// A folder that cannot be read, or that does not hold a valid session name, is skipped. When
/// two folders hold the same name, that name gets no details. Symbolic links are not followed.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
/// use ouro_terminal_picker::read_session_details;
///
/// let details = read_session_details(Path::new("/srv/cache/zellij/contract_version_1/session_info"))?;
/// println!("{} sessions with details", details.len());
/// # Ok::<(), ouro_terminal_picker::MetadataError>(())
/// ```
pub fn read_session_details(
    session_info: &Path,
) -> Result<HashMap<SessionName, SessionDetails>, MetadataError> {
    let entries = fs::read_dir(session_info).map_err(|source| MetadataError::Io { source })?;
    let mut details = HashMap::new();
    let mut ambiguous = HashSet::new();
    let mut skipped = 0_usize;

    for entry in entries.flatten().take(MAX_FOLDERS) {
        let folder = entry.path();
        if !is_real_dir(&folder) {
            continue;
        }
        let Some((name, session)) = read_folder(&folder) else {
            skipped += 1;
            continue;
        };
        if ambiguous.contains(&name) {
            continue;
        }
        if details.remove(&name).is_some() {
            ambiguous.insert(name);
        } else {
            details.insert(name, session);
        }
    }

    tracing::debug!(
        count = details.len(),
        skipped,
        ambiguous = ambiguous.len(),
        "session metadata read"
    );
    Ok(details)
}

/// Read the session details from the cache the environment names; nothing on any failure.
///
/// This is the picker's entry point: it never fails, because a row without details is still a
/// usable row (name and age).
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::load_session_details;
///
/// assert!(load_session_details(None, None).is_empty());
/// ```
pub fn load_session_details(
    xdg_cache_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> HashMap<SessionName, SessionDetails> {
    let loaded = zellij_cache_dir(xdg_cache_home, home)
        .ok_or(MetadataError::NoCacheDir)
        .and_then(|cache| session_info_dir(&cache))
        .and_then(|info| read_session_details(&info));
    match loaded {
        Ok(details) => details,
        Err(err) => {
            let reason = match err {
                MetadataError::NoCacheDir => "no cache directory",
                MetadataError::NoSessionInfo => "no session metadata directory",
                MetadataError::Io { .. } => "directory not readable",
            };
            tracing::debug!(reason, "session metadata not used");
            HashMap::new()
        }
    }
}

/// The session a folder belongs to and what its files say, or `None` when the folder does not
/// name a session.
fn read_folder(folder: &Path) -> Option<(SessionName, SessionDetails)> {
    let metadata = read_small_file(&folder.join(METADATA_FILE))
        .and_then(|text| read_metadata_fields(&text).ok())?;
    let name = SessionName::new(metadata.name.as_deref()?).ok()?;
    let layout = read_small_file(&folder.join(LAYOUT_FILE))
        .and_then(|text| read_layout_fields(&text).ok())
        .unwrap_or_default();
    let tabs = metadata.tabs.or(layout.tabs).filter(|count| *count > 0);
    Some((
        name,
        SessionDetails {
            tabs,
            directory: layout.cwd,
        },
    ))
}

/// Whether `path` is a directory itself, not a symbolic link to one.
fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// The UTF-8 text of a regular file of at most [`MAX_FILE_BYTES`]; `None` for anything else.
fn read_small_file(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (u64::try_from(text.len()).ok()? <= MAX_FILE_BYTES).then_some(text)
}
