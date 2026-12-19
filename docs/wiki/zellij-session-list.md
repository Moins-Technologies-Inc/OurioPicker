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

1. **The listing is read raw:** stdout is used as Zellij wrote it. No escape sequence is removed before the names are read, because Zellij 0.46.1 accepts a session name that holds one and prints it as it is: removing it would turn `no<ESC>[0mtes` into `notes`. CSI and OSC sequences are stripped only from the copies used to recognise the "no sessions" message and to build the error detail of a failed call. If Zellij ever wrote formatting on every line despite `--no-formatting`, the picker would show no session rather than a wrong one.
2. **Empty-list handling:** empty stdout on exit `0`, or `"No active zellij sessions found."` as the whole of stdout or stderr (including exit `1` with empty stdout), returns an empty listing rather than an error. `--new-when-empty` acts on that only: a listing that holds text but gives no row (every session has a name the picker does not accept) shows the picker with its empty list.
3. **Trust boundary on names:** one reader, `src/listing.rs`, serves both parsers (`parse_sessions`, `parse_session_rows`). It splits the raw listing at line feeds and reports a session for a line only when all of this holds:
   - the line holds ` [Created `; the name is the whole text before the last one (so a name that itself holds that text cannot shorten it), with nothing trimmed;
   - the line ends with a line feed. Text after the last line feed of the listing is not a line: it names nothing, and a name on it still counts for the "two lines" rule below;
   - the line holds no control character (an escape sequence, a carriage return, a tab, any C0 or C1 character);
   - the line before it held ` [Created ` too. A line without it, an empty line included, names nothing and the next line that has it is discarded: the two are the parts of one name with a line break (`x<LF>notes` prints `x`, then `notes [Created ...]`);
   - the name passes `SessionName::new` (`1..=64` ASCII characters from `[A-Za-z0-9._-]`, not starting with `-` or `.`);
   - no other line of the listing carries that name before its last ` [Created `, whether that other line was trusted or not. Zellij lists each session once, so a name on two lines gives no row at all (not "the first one counts").

   Measured with Zellij 0.46.1 on disposable sessions (2026-12-19, private socket, cache, configuration and temporary directory): names with a space (`sp ace`), an escape sequence (`no<ESC>[0mtes`) and a line break (`x<LF>lb`) are all created and listed as they are, running and exited. None of them got a row. With `no<ESC>[0mtes` exited beside a running `notes`, the picker showed one row, `notes [running]`; `d` then `y` on it deleted nothing, and Enter with `--after-resurrect` attached without starting the program. With only such sessions listed, `--new-when-empty` showed the picker and created nothing.

   **Remaining limit:** a name of the form `zzz [Created 1s ago] <LF>foo` prints two complete, clean lines (`zzz [Created 1s ago] ` and `foo [Created 4s ago] `, the second with the EXITED text once the session has exited). They cannot be told from the lines of two sessions, in the first listing or in the one made at Enter (rule 8), so the picker shows rows `zzz` and `foo` for sessions that do not exist, unless a real session has one of those names (then that name is on two lines and gets no row; the real session is hidden, not misdescribed: measured with a real exited `foo`, only the other row was shown). Measured on such rows (Zellij 0.46.1, 2026-12-19, with a running session `foobar` beside the crafted one):
   - delete (`d`, `y`) on the exited row `foo`: nothing is deleted; `zellij delete-session foo` exits 2 with `Session: "foo" not found.`;
   - Enter on `foo` while the crafted session runs: `zellij attach --create foo` started a new session `foo`; `foobar` got no client. (`zellij attach foo`, the form used before, attached to `foobar`: Zellij took `foo` as the start of that name.)
   - Enter on `zzz` while the crafted session runs: a new session `zzz` was started; the crafted session, whose name starts with `zzz`, got no client;
   - Enter on `foo` with `--after-resurrect` once the crafted session has exited (the row is shown as exited): the program was started (`start-held --session foo`) and a new session `foo` was started, not a resurrected one; `foobar` got no client.
4. **State classification:** inspecting the remainder of the line after the ` [Created ` marker:
   - contains `(EXITED` -> `SessionState::Exited`
   - contains `(current)` -> `SessionState::Current`
   - otherwise -> `SessionState::Running`
5. **Ordering:** active sessions (`Running` and `Current`) are placed before `Exited` sessions while preserving Zellij's relative order within each group. The picker's rows (`parse_session_rows`, from 0.2.0) go further for the exited group: newest first, by the age parsed from the line (see "Age and order" below).
6. **Launch argv:** session names are never passed through a shell:
   - attach / resurrect, and create named: `zellij attach --create <name> options --on-force-close detach`
   - create unnamed: `zellij options --on-force-close detach`
   - attach never passes `--force-run-commands`: a resurrected session keeps its command panes waiting for Enter.

   Attach uses `--create` because that is the form in which Zellij takes the name exactly (see "Exact names" below). The cost: a session that no longer exists when the client starts is not reported as missing; a new session with that name is started.
7. **Time and size limits:** `zellij list-sessions` and `zellij delete-session` each get 5 s (`src/bounded.rs`). A call that has not ended by then is killed and reaped and reported as a failure (`SessionListError::TimedOut`, `DeleteError::TimedOut`), so a Zellij that hangs cannot hang the picker or leave the terminal in raw mode. Only that one process is killed; nothing waits for a process it may have started. The listing may hold at most 4 MiB on each output stream: past that the call is ended and fails with `SessionListError::OutputTooLarge`, and a stream that cannot be read to its end fails with `SessionListError::ReadFailed`. A listing is used whole or not at all. Both output streams are watched at once: the first one to fail or to pass the cap ends the call, whatever the other is doing.
8. **Check at Enter:** when Enter is pressed on a session row, the sessions are listed again (same call, same limits, same reader) and the row is opened only when the new listing has a row with exactly that name, exited if and only if the chosen row is shown as exited (`check_listed`, `recheck_attach` in `src/recheck.rs`). Otherwise nothing is asked of Zellij, the `--after-resurrect` program is not started, and the picker goes on with the rows of the new listing and a one-line notice; a listing that fails or runs into a limit counts as a refusal and is shown as the list error. The log line of a refusal holds the reason only (`gone`, `state-changed`, `list-failed`), never a name. The second listing is made at that Enter only: nothing is added to the start of the picker. What the check cannot see: the lines of a crafted name (rule 3, "Remaining limit"), and a session that ends in the few milliseconds between the listing and the attach. In both cases rule 6 applies: a new session with the name of the row is started, and for a row shown as exited the `--after-resurrect` program has been started for it; no other session is opened.

## Exact names (Zellij 0.46.1, measured 2026-12-19 on disposable sessions)

Zellij does not always take a session name exactly. Measured with sessions `foo` and `foobar`, each case on its own, with a private socket, cache, configuration and temporary directory; "opened" means the session got the client:

| Sessions | `zellij attach foo` | `zellij attach --create foo` |
|---|---|---|
| `foobar` running, no `foo` | **`foobar` opened** | new session `foo` started, `foobar` untouched |
| `foo` exited, `foobar` running | `foo` resurrected (also with `--force-run-commands`) | `foo` resurrected |
| `foo` running, `foobar` running | `foo` opened | `foo` opened |
| `foo` running, `foobar` exited | `foo` opened | not measured |
| `foo` exited, `foobar` exited | `foo` resurrected | not measured |
| `foobar` exited, no `foo` | exit 1, `No session with the name 'foo' found!` | not measured |
| crafted `zzz [Created 1s ago] <LF>foo` running, `foobar` running | **`foobar` opened** | new session `foo` started, `foobar` untouched |

So `zellij attach <name>` falls back to the one running session whose name starts with `<name>` only when no running and no exited session is called `<name>`; `--create` has no such fallback. The picker uses `--create` and checks at Enter (rule 8).

`zellij delete-session foo` takes the name exactly, and is never given `--force`:

| Sessions | `zellij delete-session foo` |
|---|---|
| `foobar` running, no `foo` | exit 2, `Session: "foo" not found.`; `foobar` still listed |
| `foobar` exited, no `foo` | exit 2, `Session: "foo" not found.`; `foobar` still listed |
| `foo` exited, `foobar` exited | `foo` deleted, `foobar` still listed |
| `foo` exited, `foobar` running | `foo` deleted, `foobar` still listed |
| `foo` running, `foobar` exited | exit 1, `A session by the name "foo" exists and is active, use --force to delete it.`; both still listed |

So the delete key needs no second listing: a name that is gone deletes nothing.

Every line of `zellij list-sessions --no-formatting` ended with a line feed, the last one too (running and exited lines, with and without `--reverse`). The reader therefore treats text after the last line feed as cut short: it names no session.

## Age and order (Zellij 0.46.1, measured 2026-12-19 on disposable sessions)

- Every line carries `[Created <duration> ago]`. The duration is a list of numbers with units, largest first: `10days 7h 11m 4s`, `1m 34s`, `8s` (`year`/`years`, `month`/`months`, `day`/`days`, `h`, `m`, `s`). A running session's line ends with a space after `ago]`.
- For a running session the duration counts from its creation. For an exited session it counted from the last time its layout was saved (it matched the age of its `session-layout.kdl` in the measurement), so it is the time since the session was last alive, to within one save interval.
- Zellij prints oldest first (largest duration first) and mixes running and exited sessions; `--reverse` prints newest first. The picker does not rely on that order for exited sessions: it sorts them by the parsed duration, smallest first. A line whose duration cannot be parsed keeps Zellij's text for display and sorts after the parsed ones.
- The picker shows the age with its largest unit only (`42s`, `11m`, `7h`, `10d`, `3mo`, `2y`).
