//! OurioPicker (`ouro-terminal-picker`): in-terminal Zellij session picker
//! and terminal configuration helper for Kitty and Rio/Ourio.

pub mod age;
mod bounded;
pub mod config;
pub mod kdl_fields;
pub mod launch;
mod listing;
pub mod metadata;
pub mod name;
pub mod picker;
mod picker_actions;
mod picker_view;
pub mod recheck;
pub mod restore;
pub mod rows;
pub mod sanitize;
pub mod sessions;
pub mod term;
mod width;

pub use age::Age;
pub use config::{ConfigError, ConfigPlan, FileOp, TerminalKind, apply_plan};
pub use kdl_fields::{
    KdlFieldError, LayoutFields, MetadataFields, read_layout_fields, read_metadata_fields,
};
pub use launch::{
    Choice, FALLBACK_SHELL, LaunchError, exec_shell, find_in_path, is_executable_file,
    parse_passwd_shell, resolve_shell, resolve_shell_with, resolve_shell_with_exe, run_choice,
    should_bypass_picker, zellij_command, zellij_command_with,
};
pub use listing::listing_is_blank;
pub use metadata::{
    MetadataError, SessionDetails, load_session_details, read_session_details, session_info_dir,
    zellij_cache_dir,
};
pub use name::{MAX_SESSION_NAME_LEN, NameError, SessionName};
pub use picker::{Key, Mode, Picker, Step};
pub use recheck::{AttachRefusal, RefusedAttach, check_listed, recheck_attach};
pub use restore::{
    DeleteError, after_resurrect_command, delete_session, delete_session_command,
    needs_after_resurrect, run_choice_with, should_skip_picker_when_empty,
};
pub use rows::{
    MAX_VISIBLE_SESSIONS, RowDetails, SessionRow, attach_details, display_directory,
    parse_session_rows, session_row_text,
};
pub use sanitize::strip_controls;
pub use sessions::{
    Session, SessionListError, SessionState, list_sessions, list_sessions_output_with,
    list_sessions_with, parse_sessions, strip_ansi,
};
pub use term::{
    TerminalError, TerminalGuard, install_panic_hook, is_interactive_tty, map_key_event,
    no_color_enabled, restore_terminal, run_tui, run_tui_checked, run_tui_with,
};
