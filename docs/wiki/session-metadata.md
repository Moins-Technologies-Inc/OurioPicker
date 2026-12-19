# Zellij saved session metadata (tab count and directory)

What the picker reads to show a tab count and a directory in a session row (PICK-004), how Zellij 0.46.1 stores it, and where the reading stops. Measured on 2026-12-19 with Zellij 0.46.1 on disposable sessions in a private socket, cache and configuration directory; the fixtures under `tests/fixtures/cache` are files from those sessions with placeholder paths.

## Where the files are

```text
<cache>/zellij/contract_version_<n>/session_index-<hash>.sqlite      (+ -wal, -shm while in use)
<cache>/zellij/contract_version_<n>/session_info/<id>/session-metadata.kdl
<cache>/zellij/contract_version_<n>/session_info/<id>/session-layout.kdl
```

`<cache>` is `$XDG_CACHE_HOME`, else `$HOME/.cache`. `<n>` was 1. The picker reads the highest `<n>` that has a `session_info` directory.

## How a session name maps to its folder

- `<id>` is a random identifier of 12 hexadecimal characters, made when the session is created. It is also the name of the session's socket. It is **not** derived from the session name: the same name gave a different identifier in a second cache, and again after the session was deleted and created anew. A resurrected session keeps its identifier.
- The authoritative mapping is the table `sessions` of `session_index-<hash>.sqlite` (columns `name` (primary key), `folder`, `repo`, `worktree`, `branch`, `facts`, `created_at`, `last_used_at`, `id` (unique)). The database is in write-ahead-log mode.
- `session-metadata.kdl` also starts with the node `name "<session name>"`. Zellij keeps this file up to date while the session runs. It **stays** when the server is ended by a signal (measured: SIGKILL, SIGTERM, SIGHUP), which is what a shutdown or a crash does. It is **removed** when the session is ended with `zellij kill-session` (measured; quitting from inside Zellij was not measured and is expected to do the same); only `session-layout.kdl` is then left, and that file does not hold the name.

The picker uses the second route only: it reads the `name` of every `session-metadata.kdl` and matches it to the listed sessions. Consequences:

| Session | Metadata file | Row |
|---|---|---|
| Running, saved at least once | yes | name, age, tab count, directory |
| Running, not saved yet (first minute by default) | yes, no layout yet | name, age, tab count |
| Exited by a shutdown, a crash or a signal | yes (the last state) | name, age, tab count, directory |
| Exited on purpose (`zellij kill-session`) | no | name and age |

Reading the SQLite index would close the last gap. It is not done: it needs either a SQLite library (a large dependency with C code for one lookup) or the `sqlite3` program (measured: 3 ms per call; opening the database read-only creates `-shm` and `-wal` files next to it when Zellij has none open). This is an open decision, recorded in `CURRENT_WORK.md`.

## Which fields

- Tab count: the number of `tab` nodes inside the top-level `tabs` node of `session-metadata.kdl`. When that file has no `tabs` node, the number of `tab` nodes directly inside `layout` in `session-layout.kdl` (the `tab` nodes inside `swap_tiled_layout` are deeper and are not tabs). A count of zero is not shown.
- Directory: the string of the `cwd` node directly inside `layout` in `session-layout.kdl`. It is the directory all panes share (their common parent when they differ); panes then carry a relative `cwd` property. The picker shows it with `~` for the home directory.
- Strings are written with `\"` and `\\` escapes; other characters, including non-ASCII ones, are written as they are.

The index column `folder` is not used: it follows the working directory of the last client or command-line call, not the session's layout.

## The reader

`src/kdl_fields.rs` is a small reader for exactly these fields, not a KDL parser: it walks node names, the first string argument and the nesting, and understands quoted strings with escapes, properties, `//` and `/* */` comments. The maintained KDL crate was assessed and not added (resolved on 2026-12-19 under the dependency cooldown, normal dependencies only): `kdl` 6.7.1 is maintained and its licence (Apache-2.0) is allowed, but it adds six crates to a graph of 75 packages (`kdl`, `miette`, `num-traits`, `serde`, `unicode-width`, and `winnow` 0.7 beside the `winnow` 1.0 already present). That is out of proportion for three fields, against the rule to keep external crates minimal. Not checked: whether that crate reads Zellij's files as they are (they use bare `true`, which is KDL version 1). Syntax that Zellij's writer does not produce (raw strings, type annotations, `/-` comments, line continuations) is an error.

Limits of `src/metadata.rs`: files over 1 MiB and symbolic links (files, session folders, the `session_info` directory, the `contract_version_<n>` directory) are not read; at most 1024 folders are looked at; a folder whose metadata does not hold a valid session name is skipped; a name found in two folders gets no details. Every failure, for one folder or for the whole cache, leaves the affected rows at name and age. Every string is cleaned of control characters and escape sequences before it is shown (`strip_controls`).

A file is checked twice: by path before it is opened (a symbolic link is refused there), and again on the opened handle (a regular file within the size bound), because the path can come to name something else in between. The open does not wait (`O_NONBLOCK`), so a FIFO put in place of a session file cannot block the picker, and it does not follow a symbolic link in the last part of the path (`O_NOFOLLOW`), so a link put in place of a session file after the path check is not read. The values of both flags are written out for Linux on x86_64 and aarch64, since the standard library does not export them (`O_NOFOLLOW` differs between the two), and are left out on any other target. The directories above the `contract_version_<n>` directory (`<cache>` and `<cache>/zellij`) may be symbolic links: a cache directory that is a link is a common setup.

## Known limits

- A session that was ended with `zellij kill-session` shows name and age only. Zellij removes its `session-metadata.kdl`, the only file of the folder that holds the session name, so the remaining `session-layout.kdl` (tab count and directory) cannot be matched to the session. Sessions ended by a shutdown, a crash or a signal keep the file and show full details. Reading Zellij's SQLite index would close the gap; that is an open decision (see "How a session name maps to its folder").
- A session whose name the picker does not accept (a name with a space, for example) is not listed at all, so it gets no row to attach details to (see [Zellij session list format](zellij-session-list.md), rule 3).
