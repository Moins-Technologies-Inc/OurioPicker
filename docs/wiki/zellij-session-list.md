# Zellij session list format (`zellij list-sessions --no-formatting`)

This note documents the observed output of Zellij 0.46.0 (2026-11-25) and the parsing rules implemented in `ouro_terminal_picker::sessions`.

## Observed output (Zellij 0.46.0)

Single exited session (exit status `0`, stdout):

```text
work [Created 10days 7h 11m 22s ago] (EXITED - attach to resurrect)
```

Mixed running and exited sessions from an isolated test server (exit status `0`, stdout):

```text
work [Created 10days 7h 11m 4s ago] (EXITED - attach to resurrect)
d580883b86d4 [Created 8s ago]
```

Current active session (exit status `0`, stdout):

```text
dev [Created 2h 3m 1s ago] (current)
```

No sessions at all (verified under isolated `HOME`, `XDG_CACHE_HOME`, `XDG_CONFIG_HOME`, `XDG_RUNTIME_DIR`, and `ZELLIJ_SOCKET_DIR`):

- Exit status: `1`
- stdout: empty
- stderr: `No active zellij sessions found.`

Note: setting only `ZELLIJ_SOCKET_DIR` is not enough to isolate exited sessions because Zellij 0.46.0 also reads resurrection metadata from `$XDG_CACHE_HOME/zellij/`.

## Parsing rules

1. **Defensive ANSI stripping:** even though `--no-formatting` is passed, CSI (`ESC [ ...`) and OSC (`ESC ] ... BEL` / `ESC \`) sequences are stripped from stdout and stderr before parsing.
2. **Empty-list handling:** empty stdout on exit `0`, or `"No active zellij sessions found."` on stdout or stderr (including exit `1` with empty stdout), returns `Ok(Vec::new())` rather than an error.
3. **Trust boundary on names:** the name of a line is the whole text before the ` [Created ` that Zellij appends to it (the last one on the line, so a name that itself holds that text cannot shorten it), and it is validated through `SessionName::new` (`1..=64` ASCII characters from `[A-Za-z0-9._-]`, not starting with `-` or `.`). Nothing is trimmed from it. A line whose name fails validation is skipped; duplicate names keep the first occurrence. Zellij itself accepts more (measured with 0.46.1: a name with a space, such as `notes old`, is created and listed): such a session is not shown by the picker, and its line is never read as the session named by its first word (`notes`), which would show the wrong age and state for that row and offer it for deletion. A line without ` [Created ` (Zellij 0.46.1 always prints it) is read as a name alone, or a name followed by exactly ` (current)` or ` (EXITED - attach to resurrect)`. Both parsers (`parse_sessions`, `parse_session_rows`) use the same line reader, `src/listing.rs`.
4. **State classification:** inspecting the remainder of the line after the ` [Created ` marker:
   - contains `(EXITED` -> `SessionState::Exited`
   - contains `(current)` -> `SessionState::Current`
   - otherwise -> `SessionState::Running`
5. **Ordering:** active sessions (`Running` and `Current`) are placed before `Exited` sessions while preserving Zellij's relative order within each group. The picker's rows (`parse_session_rows`, from 0.2.0) go further for the exited group: newest first, by the age parsed from the line (see "Age and order" below).
6. **Launch argv:** session names are never passed through a shell:
   - attach / resurrect: `zellij attach <name> options --on-force-close detach`
   - create named: `zellij attach --create <name> options --on-force-close detach`
   - create unnamed: `zellij options --on-force-close detach`
   - attach never passes `--force-run-commands`: a resurrected session keeps its command panes waiting for Enter.
7. **Time limits:** `zellij list-sessions` and `zellij delete-session` each get 5 s (`src/bounded.rs`). A call that has not ended by then is killed and reaped and reported as a failure (`SessionListError::TimedOut`, `DeleteError::TimedOut`), so a Zellij that hangs cannot hang the picker or leave the terminal in raw mode. Only that one process is killed; nothing waits for a process it may have started.

## Age and order (Zellij 0.46.1, measured 2026-12-19 on disposable sessions)

- Every line carries `[Created <duration> ago]`. The duration is a list of numbers with units, largest first: `10days 7h 11m 4s`, `1m 34s`, `8s` (`year`/`years`, `month`/`months`, `day`/`days`, `h`, `m`, `s`). A running session's line ends with a space after `ago]`.
- For a running session the duration counts from its creation. For an exited session it counted from the last time its layout was saved (it matched the age of its `session-layout.kdl` in the measurement), so it is the time since the session was last alive, to within one save interval.
- Zellij prints oldest first (largest duration first) and mixes running and exited sessions; `--reverse` prints newest first. The picker does not rely on that order for exited sessions: it sorts them by the parsed duration, smallest first. A line whose duration cannot be parsed keeps Zellij's text for display and sorts after the parsed ones.
- The picker shows the age with its largest unit only (`42s`, `11m`, `7h`, `10d`, `3mo`, `2y`).
