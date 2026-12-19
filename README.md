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

Limits:

- A session is shown only when its name is one the picker accepts: letters, digits, dot, dash and underscore, at most 64 characters, not starting with a dot or a dash. Zellij itself accepts more (a name with a space, for example). Such a session is not listed, and it is never shown, opened or deleted under the name of another session; use `zellij attach "<name>"` for it.
- A session that was ended with `zellij kill-session` shows name and age only: Zellij removes the file that holds its name, so its tab count and directory cannot be matched to it (details in [Zellij saved session metadata](docs/wiki/session-metadata.md)).
- Row width is counted in terminal columns: East Asian wide and full-width characters and emoji count as two, from a small table in `src/width.rs`. A terminal that draws some other character two columns wide can still wrap a row that holds it.
- `zellij list-sessions` and `zellij delete-session` each get 5 s. After that the call is ended: the picker shows `Could not list Zellij sessions: ...` (New session and Plain shell stay available) or `Could not delete the session.`, and goes on.

Options (without a subcommand):

| Option | Effect |
|---|---|
| `--after-resurrect <PROGRAM>` | When the chosen session is an exited one, start `<PROGRAM> start-held --session <name>` just before the Zellij client runs: by argument list, with null standard streams, not waited for, failures ignored. Never for a running or a new session. `<PROGRAM>` must be an absolute path; a bare name or a relative path is refused with exit status 2. Ourio passes its helper here. |
| `--new-when-empty` | When Zellij lists no session at all (running or exited), start a new session without showing the picker. If the list cannot be read, the picker is shown with the error. |

Without these options the behaviour is the one of 0.1.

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
