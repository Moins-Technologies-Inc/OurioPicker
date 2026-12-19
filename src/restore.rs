//! Restore support (PICK-004): the program started after a resurrection, deleting an exited
//! session, and starting a new session when none exists.

use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use thiserror::Error;

use crate::bounded::{BoundedError, status_within};
use crate::launch::{Choice, LaunchError, exec_shell, zellij_command_with};
use crate::name::SessionName;
use crate::sessions::SessionState;

/// `zellij delete-session` ends within milliseconds; one that has not ended after this long is
/// ended, and the deletion fails with [`DeleteError::TimedOut`].
const DELETE_TIME_LIMIT: Duration = Duration::from_secs(5);

/// Failure of `zellij delete-session`. The text never holds the session name.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::DeleteError;
///
/// let err = DeleteError::Failed { status: Some(1) };
/// assert!(err.to_string().contains("delete-session"));
/// ```
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DeleteError {
    /// The `zellij` executable could not be started.
    #[error("failed to start zellij: {source}")]
    Spawn {
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
    /// `zellij delete-session` ended with a non-zero status, for example because the session is
    /// running (Zellij refuses that without `--force`, which is never passed) or is gone.
    #[error("zellij delete-session failed (status {status:?})")]
    Failed {
        /// Exit code, if the process ended normally.
        status: Option<i32>,
    },
    /// `zellij delete-session` had not ended when its time limit passed; it was ended. Whether
    /// the session still exists is not known.
    #[error("zellij delete-session did not finish within {limit:?}")]
    TimedOut {
        /// The time limit that passed.
        limit: Duration,
    },
}

/// Build `<program> start-held --session <name>` with null standard streams.
///
/// This is the command of the option `--after-resurrect <program>`: Ourio passes its helper,
/// which waits for the resurrected session and starts the panes it owns. The name is a validated
/// [`SessionName`] and goes in as one argument; no shell is involved.
///
/// # Examples
///
/// ```
/// use std::path::Path;
/// use ouro_terminal_picker::{SessionName, after_resurrect_command};
///
/// let cmd = after_resurrect_command(Path::new("/usr/bin/ourio-hermes"), &SessionName::new("work")?);
/// let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
/// assert_eq!(args, ["start-held", "--session", "work"]);
/// # Ok::<(), ouro_terminal_picker::NameError>(())
/// ```
pub fn after_resurrect_command(program: &Path, session: &SessionName) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(["start-held", "--session", session.as_str()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

/// Whether the `--after-resurrect` program is to be started for this choice: only for an attach
/// to a session that the list showed as exited. Never for a running session, a new session or
/// the shell.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::{Choice, SessionName, SessionState, needs_after_resurrect};
///
/// let attach = Choice::Attach(SessionName::new("work")?);
/// assert!(needs_after_resurrect(&attach, Some(SessionState::Exited)));
/// assert!(!needs_after_resurrect(&attach, Some(SessionState::Running)));
/// assert!(!needs_after_resurrect(&Choice::Create(None), Some(SessionState::Exited)));
/// # Ok::<(), ouro_terminal_picker::NameError>(())
/// ```
pub fn needs_after_resurrect(choice: &Choice, state: Option<SessionState>) -> bool {
    matches!(choice, Choice::Attach(_)) && state == Some(SessionState::Exited)
}

/// Start the `--after-resurrect` program without waiting for it. A failure is logged (without
/// the session name or the program) and otherwise ignored. A program that is not given as an
/// absolute path is not started: a bare name would be looked up on `PATH`, and a relative path
/// depends on the directory the picker was started in.
fn spawn_after_resurrect(program: &Path, session: &SessionName) -> Option<Child> {
    if !program.is_absolute() {
        tracing::warn!("after-resurrect program is not an absolute path; not started");
        return None;
    }
    match after_resurrect_command(program, session).spawn() {
        Ok(child) => {
            tracing::debug!("after-resurrect program started");
            Some(child)
        }
        Err(err) => {
            tracing::warn!(kind = ?err.kind(), "after-resurrect program could not be started");
            None
        }
    }
}

/// Run the selected [`Choice`] like [`run_choice`](crate::run_choice), and for an attach start
/// `after_resurrect` (see [`after_resurrect_command`]) just before the Zellij client runs.
///
/// The caller passes `after_resurrect` only when [`needs_after_resurrect`] says so. The program
/// is not waited for and its failure changes nothing; it is never started for
/// [`Choice::Create`] or [`Choice::Shell`], whatever is passed, and never when its path is not
/// an absolute one.
///
/// Nothing is checked here. The caller is to have made sure just before, with
/// [`recheck_attach`](crate::recheck_attach), that the session of a [`Choice::Attach`] is
/// still listed under exactly that name and, when `after_resurrect` is passed, still exited:
/// the binary does that when Enter is pressed and comes here only when the check passed.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
/// use ouro_terminal_picker::{Choice, SessionName, run_choice_with};
///
/// let attach = Choice::Attach(SessionName::new("work")?);
/// let helper = Path::new("/usr/bin/ourio-hermes");
/// let code = run_choice_with(&attach, Path::new("zellij"), Path::new("/bin/sh"), Some(helper))?;
/// assert_eq!(code, 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn run_choice_with(
    choice: &Choice,
    zellij_bin: &Path,
    shell: &Path,
    after_resurrect: Option<&Path>,
) -> Result<i32, LaunchError> {
    tracing::info!(
        kind = choice.kind(),
        session_name_len = choice.session_name_len(),
        "choice launched"
    );

    let Some(mut cmd) = zellij_command_with(zellij_bin, choice) else {
        return Err(exec_shell(shell));
    };

    let helper = match (choice, after_resurrect) {
        (Choice::Attach(name), Some(program)) => spawn_after_resurrect(program, name),
        _ => None,
    };

    let status = cmd.status();

    // Collect the helper if it has already ended; never wait for it.
    if let Some(mut child) = helper {
        let _ = child.try_wait();
    }

    let status = match status {
        Ok(status) => status,
        Err(source) => {
            tracing::warn!(error = %source, "zellij fallback");
            eprintln!("Could not start Zellij ({source}); opening your shell.");
            return Err(exec_shell(shell));
        }
    };

    if status.success() {
        return Ok(0);
    }

    let code = status
        .code()
        .or_else(|| status.signal().map(|sig| 128 + sig))
        .unwrap_or(1);
    tracing::warn!(status = code, "zellij fallback");
    eprintln!("Zellij exited with status {code}; opening your shell.");
    Err(exec_shell(shell))
}

/// Build `zellij delete-session <name>`: the validated name as one argument, never `--force`.
///
/// Without `--force` Zellij itself refuses to delete a session that is running.
///
/// # Examples
///
/// ```
/// use std::path::Path;
/// use ouro_terminal_picker::{SessionName, delete_session_command};
///
/// let cmd = delete_session_command(Path::new("zellij"), &SessionName::new("work")?);
/// let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
/// assert_eq!(args, ["delete-session", "work"]);
/// # Ok::<(), ouro_terminal_picker::NameError>(())
/// ```
pub fn delete_session_command(zellij_bin: &Path, name: &SessionName) -> Command {
    let mut cmd = Command::new(zellij_bin);
    cmd.args(["delete-session", name.as_str()]);
    cmd
}

/// Delete an exited session with `zellij delete-session <name>`.
///
/// Zellij's output is discarded, so it cannot disturb the picker's screen. The call has a time
/// limit of 5 s: a `zellij` that has not ended by then is killed and the result is
/// [`DeleteError::TimedOut`], so a Zellij that hangs cannot hang the picker.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
/// use ouro_terminal_picker::{SessionName, delete_session};
///
/// delete_session(Path::new("zellij"), &SessionName::new("work")?)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn delete_session(zellij_bin: &Path, name: &SessionName) -> Result<(), DeleteError> {
    delete_session_within(zellij_bin, name, DELETE_TIME_LIMIT)
}

/// [`delete_session`] with the time limit given by the caller.
pub(crate) fn delete_session_within(
    zellij_bin: &Path,
    name: &SessionName,
    limit: Duration,
) -> Result<(), DeleteError> {
    let mut cmd = delete_session_command(zellij_bin, name);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = status_within(&mut cmd, limit).map_err(|err| match err {
        BoundedError::Io(source) => {
            tracing::warn!(kind = ?source.kind(), "session delete could not start");
            DeleteError::Spawn { source }
        }
        BoundedError::TimedOut => {
            let limit_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
            tracing::warn!(limit_ms, "session delete timed out; zellij was ended");
            DeleteError::TimedOut { limit }
        }
    })?;
    if status.success() {
        tracing::info!("session deleted");
        Ok(())
    } else {
        let status = status.code();
        tracing::warn!(status, "session delete failed");
        Err(DeleteError::Failed { status })
    }
}

/// Whether to start a new session without showing the picker: only with the option
/// `--new-when-empty`, and only when the session list was read and is empty (no running and no
/// exited session). `sessions` is `None` when the list could not be read; the picker then shows
/// the error as it always did.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::should_skip_picker_when_empty;
///
/// assert!(should_skip_picker_when_empty(true, Some(0)));
/// assert!(!should_skip_picker_when_empty(true, Some(2)));
/// assert!(!should_skip_picker_when_empty(true, None));
/// assert!(!should_skip_picker_when_empty(false, Some(0)));
/// ```
pub fn should_skip_picker_when_empty(new_when_empty: bool, sessions: Option<usize>) -> bool {
    new_when_empty && sessions == Some(0)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::time::Instant;

    use tempfile::TempDir;

    use super::*;

    /// An executable script, written without a write descriptor left open in this process.
    fn write_script(dir: &TempDir, body: &str) -> std::path::PathBuf {
        let path = dir.path().join("zellij");
        let mut child = Command::new("/bin/sh")
            .args(["-c", "cat > \"$1\" && chmod 0755 \"$1\"", "sh"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(body.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success());
        path
    }

    #[test]
    fn a_delete_that_hangs_is_ended_at_the_time_limit() {
        let dir = TempDir::new().unwrap();
        let pid_file = dir.path().join("pid");
        let fake = write_script(
            &dir,
            &format!(
                "#!/bin/sh\necho $$ > '{}'\nexec /usr/bin/sleep 30\n",
                pid_file.display()
            ),
        );
        let name = SessionName::new("work").unwrap();
        let limit = Duration::from_millis(500);
        let started = Instant::now();
        let err = delete_session_within(&fake, &name, limit).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(matches!(err, DeleteError::TimedOut { limit: l } if l == limit));
        assert_eq!(
            err.to_string(),
            "zellij delete-session did not finish within 500ms"
        );
        // The fake zellij was killed and reaped: its process entry is gone.
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        assert!(!Path::new("/proc").join(pid.trim()).exists());
    }

    #[test]
    fn a_delete_within_the_limit_reports_the_exit_status() {
        let dir = TempDir::new().unwrap();
        let name = SessionName::new("work").unwrap();
        let ok = write_script(&dir, "#!/bin/sh\necho 'Session: deleted.'\nexit 0\n");
        assert!(delete_session(&ok, &name).is_ok());
        let dir = TempDir::new().unwrap();
        let refused = write_script(&dir, "#!/bin/sh\necho refused >&2\nexit 1\n");
        assert!(matches!(
            delete_session(&refused, &name),
            Err(DeleteError::Failed { status: Some(1) })
        ));
    }
}
