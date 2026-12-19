# OurioPicker (`ouro-terminal-picker`)

Small in-terminal Zellij session picker that runs as a terminal's shell program (Kitty, Rio, Ourio).

When a terminal opens, `ouro-terminal-picker` lists existing Zellij sessions (running ones first, exited ones marked as resurrectable), offers creating a new named or unnamed session, or starting a plain shell. It also includes `install`, `uninstall`, `print-config`, and `completions` subcommands to wire Kitty and Rio/Ourio configurations safely and generate shell completions.

## The picker (from 0.2.0)

Each session row shows the name, the state, the age and, when Zellij's saved files give them, the tab count and the directory:

```text
Zellij sessions
> notes [running] 7s 1 tab
  work [exited] 2h 3 tabs ~/code/app
  scratch [exited] 4d
  New session (n)
  Plain shell (s/Esc)
Enter: open | n: new | d: delete | s/Esc: shell
```

- Order: running sessions first, then exited sessions, newest first. At most 15 sessions are listed; the entry `Older (N more)` reveals the rest.
- A row that cannot get its details shows name and age. A narrow terminal drops the directory first, then the tab count, then the age (the picker works from 20 columns by 5 rows).
- `d` or the Delete key on an exited session asks `Delete this session?`; only `y` runs `zellij delete-session <name>`. A running session cannot be deleted from the picker, and nothing is ever deleted automatically.
- Attaching to an exited session resurrects it without `--force-run-commands`: every restored command pane waits for Enter, as Zellij does by default.
- Enter on a session row lists the sessions again and opens the row only when the new listing still has a session with exactly that name, in the state the row shows (running or exited). Otherwise nothing is asked of Zellij, the `--after-resurrect` program is not started, and the picker goes on with the new list and a notice: `That session is gone. The list was refreshed.`, `That session changed. The list was refreshed.`, or `Could not check the session. Nothing was opened.` when the second listing fails or runs into its time or size limit. The sessions are listed again at that Enter only, never when the picker starts.
- A session is opened with `zellij attach --create <name>`, the form in which Zellij takes the name exactly. Measured with Zellij 0.46.1: without `--create`, `zellij attach foo` opens the one running session whose name starts with `foo` (for example `foobar`) when no running and no exited session is called `foo`; with `--create` it starts a new session `foo` in that case and leaves `foobar` alone. A running or an exited session `foo` is opened as `foo` in both forms, whatever longer names exist.

Limits:

- A session is shown only when its name is one the picker accepts: letters, digits, dot, dash and underscore, at most 64 characters, not starting with a dot or a dash. Zellij itself accepts more: a name with a space, with an escape sequence, with a line break. Such a session is not listed; use `zellij attach "<name>"` for it. The picker reads Zellij's listing as it is written and removes nothing from it before it reads a name, so a name with a space or an escape sequence is never shown, opened or deleted as the session whose name is what is left without them. A line that holds a control character gives no row, a line without ` [Created ` gives no row and takes the next session line with it, and a name that is on two lines of the listing gives no row at all.
- One case remains. A session can be given a name that itself holds a complete listing line followed by a line break (for example `zzz [Created 1s ago] <line break>foo`). Zellij then prints lines that cannot be told from real ones, at the start and again at Enter, and the picker shows rows for sessions that do not exist (`zzz` and `foo` in the example). When a real session has one of those names, that name is on two lines and gets no row, so the real session is hidden rather than shown with the wrong state. What such a row does, measured with Zellij 0.46.1: deleting it deletes nothing (`zellij delete-session` takes the name exactly and answers that the session is not found); opening it starts a new, empty session with the name of the row. It opens neither the crafted session nor a running session whose name starts with the name of the row. With `--after-resurrect`, the program is started for such a row when the row is shown as exited, although the session that opens is a new one and not a resurrected one. Only someone who can already create sessions for the same user can make such a name.
- A session can still end in the few milliseconds between the second listing and the attach. Zellij then starts a new session with the name of the row (see `zellij attach --create` above), and for a row shown as exited the `--after-resurrect` program has already been started. No other session is opened in its place.
- `--new-when-empty` starts a session without the picker only when Zellij lists nothing at all. When sessions exist but none of them gets a row, the picker is shown with an empty list.
- Zellij's listing is refused whole when it is larger than 4 MiB.
- A session that was ended with `zellij kill-session` shows name and age only: Zellij removes the file that holds its name, so its tab count and directory cannot be matched to it (details in [Zellij saved session metadata](docs/wiki/session-metadata.md)).
- Row width is counted in terminal columns: East Asian wide and full-width characters and emoji count as two, from a small table in `src/width.rs`. A terminal that draws some other character two columns wide can still wrap a row that holds it.
- `zellij list-sessions` and `zellij delete-session` each get 5 s. After that the call is ended: the picker shows `Could not list Zellij sessions: ...` (New session and Plain shell stay available) or `Could not delete the session.`, and goes on.

Options (without a subcommand):

| Option | Effect |
|---|---|
| `--after-resurrect <PROGRAM>` | When the chosen session is an exited one, and is still listed as exited when Enter is pressed, start `<PROGRAM> start-held --session <name>` just before the Zellij client runs: by argument list, with null standard streams, not waited for, failures ignored. Never for a row shown as running, and never for New session. `<PROGRAM>` must be an absolute path; a bare name or a relative path is refused with exit status 2. Ourio passes its helper here. |
| `--new-when-empty` | When Zellij lists no session at all (running or exited), start a new session without showing the picker. If the list cannot be read, the picker is shown with the error. |

Without these options no program is started and the picker is always shown, as in 0.1. The rows, the delete key, the check at Enter and `attach --create` described above apply with or without them.

## Documentation

- [Zellij session list format](docs/wiki/zellij-session-list.md)
- [Zellij saved session metadata](docs/wiki/session-metadata.md)
- [Terminal wiring (Kitty and Rio/Ourio)](docs/wiki/terminal-wiring.md)
- [Shell completions](docs/wiki/shell-completions.md)
- [Desktop launcher and AUR packaging](docs/wiki/aur-packaging.md)
- [PICK-002 plan (desktop launcher & AUR)](docs/plans/PICK-002-desktop-and-aur.md)
- [Feature matrix](FEATURES.md)
- [Current work](CURRENT_WORK.md)

## License

MIT — see [LICENSE](LICENSE).
