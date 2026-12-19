# CURRENT_WORK: OurioPicker

Updated: 2026-12-19. Standard and main index live in OuroHub (`CURRENT_WORK.md`, `work/README.md`).

## State
- **PICK-004** (issue `#12`, branch `feature/12-pick-004-restore`, slice 2 of the hub plan `plans/ouro-terminal/OUR-041-session-restore.md`): **In progress, implemented, not reviewed, not merged.** Version `0.2.0`. See "PICK-004" below.
- **PICK-001** (`ouro-terminal-picker` v1) merged into `main` (OurioPicker#2, issue #1 closed, tag `v0.1.0`) and base Arch `PKGBUILD` merged (OurioPicker#4, issue #3 closed, `deeb657`); repository public (E252). Governing plan: OuroHub `plans/ouro-terminal-picker/PICK-001-session-picker.md`.
- **PICK-003** (`ouro-terminal-picker completions <shell>`, issue #6, PR #7): merged into `main` (`e889cbb`), using `clap_complete 4.6.12` (MIT OR Apache-2.0, zero extra transitive deps).
- **Binary allowlist:** `quality/binary-allow.txt` merged on `main` (`2b8d20e`) allowing the exact blob SHAs of both owner-accepted PNG icons (`ouro-terminal-picker.png` and `ouro-terminal-picker-dark.png`).
- **PICK-002** (issue `#5`, branch `feature/5-desktop-aur`, plan `docs/plans/PICK-002-desktop-and-aur.md`): **Ready for review (v0.1.1).** Merged `origin/main`, bundled both owner-accepted PNG icons verbatim, bumped crate version to `0.1.1` (syncing `Cargo.lock` offline on the workstation), unblocked `packaging/arch/PKGBUILD` (`pkgver=0.1.1`, `pkgrel=1`) to build from the single `v0.1.1` release tarball, generate Bash/Fish/Zsh completions from `./target/release/ouro-terminal-picker`, and install binary, `.desktop`, both pixmap icons, all three shell completions, LICENSE, README, and wiki docs. Regenerated `packaging/arch/.SRCINFO` via `makepkg --printsrcinfo`. Remaining post-merge step: tag `v0.1.1`, refresh the `sha512sums` placeholder and `.SRCINFO` to the published GitHub `v0.1.1.tar.gz` digest, and manually push `PKGBUILD` + `.SRCINFO` to AUR `master`.

## What exists
- Library crate `ouro_terminal_picker` (`src/lib.rs`, `unsafe_code = "forbid"`, edition 2024, `rust-version = "1.100"`, `rust-toolchain.toml` pinned to `1.100.0`, version `0.2.0` on `feature/12-pick-004-restore`, `0.1.1` on `main`):
  - `src/name.rs`, `src/sessions.rs`, `src/launch.rs`, `src/picker.rs`, `src/config/{mod,kitty,rio}.rs`, `src/term.rs`.
- Binary `ouro-terminal-picker` (`src/main.rs`): picker mode, `install`, `uninstall`, `print-config`, and `completions <shell>` (`bash`, `fish`, `zsh`, plus standard Clap `elvish`/`powershell`).
- Integration & PTY suites (`tests/cli_and_launch.rs`, `tests/completions.rs`, `tests/pty_smoke.rs`) and wiki docs (`docs/wiki/zellij-session-list.md`, `docs/wiki/terminal-wiring.md`, `docs/wiki/shell-completions.md`, `docs/wiki/aur-packaging.md`).
- Packaging (`feature/5-desktop-aur`): `packaging/desktop/ouro-terminal-picker.desktop`, `packaging/icons/ouro-terminal-picker.png`, `packaging/icons/ouro-terminal-picker-dark.png`, `packaging/arch/PKGBUILD` (`0.1.1-1`), `packaging/arch/.SRCINFO`, `packaging/tests/verify-desktop-and-aur.sh`.

## Verification (PICK-002 v0.1.1 on `feature/5-desktop-aur`)
- Laptop (light checks only):
  - `desktop-file-validate --warn-kde packaging/desktop/ouro-terminal-picker.desktop`: PASS (exit 0, 0 warnings).
  - `packaging/tests/verify-desktop-and-aur.sh`: PASS (all hermetic checks green, incl. `.SRCINFO` byte-sync and icon blob SHA verification against `quality/binary-allow.txt`).
  - Hub scans (`leakguard`, `secrets`, `privacy`, `binary-files`): PASS on every commit/push.
- Workstation (1.100.0, `nice -n 10`, `CARGO_BUILD_JOBS=8`, isolated target dir):
  - `cargo +1.100.0 fmt --all --check`, `cargo +1.100.0 clippy --locked --all-targets --all-features -- -D warnings`, `cargo +1.100.0 test --locked --all-features`, `RUSTDOCFLAGS="-D warnings" cargo +1.100.0 doc --locked --no-deps`, `cargo-deny`, `cargo-machete`, release completion generation (`bash`, `fish`, `zsh`), and full hub `scripts/check.sh push` gate: verified on the workstation before push.

## PICK-004 (session restore support, v0.2.0)
- What it adds: session rows with name, age, tab count and directory (fallback: name and age); running first, exited newest first, 15 rows then `Older (N more)`; `d`/Delete on an exited session with a yes/no question (`zellij delete-session <name>`, never `--force`, never for a running session); options `--after-resurrect <PROGRAM>` (started as `<PROGRAM> start-held --session <name>` for an exited session only, null streams, not waited for, failures ignored) and `--new-when-empty` (no session at all: new session without the picker). Attach to an exited session stays without `--force-run-commands` (now pinned by tests).
- New modules: `src/age.rs`, `src/sanitize.rs`, `src/kdl_fields.rs`, `src/metadata.rs`, `src/rows.rs`, `src/restore.rs`, `src/picker_actions.rs`, `src/picker_view.rs` (the layout code moved out of `src/picker.rs`, which shrank from 629 to 520 lines; `src/launch.rs` shrank from 635 to 606: `run_choice` now calls `restore::run_choice_with`). `tests/pty_smoke.rs` is untouched.
- New tests: `tests/restore_rows.rs`, `tests/restore_delete.rs`, `tests/restore_metadata.rs`, `tests/restore_launch.rs`, `tests/pty_restore.rs`, shared driver `tests/pty_support/mod.rs`, fixtures `tests/fixtures/cache` (files written by Zellij 0.46.1 for disposable sessions, placeholder paths). Written first; the first run failed on behaviour (61 of 72 new tests; the 11 that passed pin behaviour that already existed or guard against a wrong implementation, and each was checked with a mutant afterwards).
- T4 result (how Zellij stores what the rows need) and the reader's limits: `docs/wiki/session-metadata.md`. No new dependency.
- **Open decision (owner or orchestrator):** a session that was ended on purpose (`zellij kill-session`) keeps no file with its name, so its row shows name and age only. The name-to-folder mapping for it exists only in Zellij's SQLite index. Options: (A) leave it (current); (B) read the index with the `sqlite3` program when present (measured 3 ms; a read-only open can leave `-shm`/`-wal` files in Zellij's cache); (C) add a SQLite library crate. Sessions ended by a shutdown, a crash or a signal are not affected: they show full details.
- **Known consequence, out of scope here:** `packaging/tests/verify-desktop-and-aur.sh` expects version `0.1.1` in `Cargo.toml` and `PKGBUILD`; it fails until the release slice updates the package files. Package files were not touched.
- Verification on the workstation (toolchain 1.100.0, `nice -n 10`, `CARGO_BUILD_JOBS=8`, own target directory, `--locked`): `cargo fmt --all -- --check`, `cargo check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --no-fail-fast` (265 passed, 0 failed, 0 ignored: 54 library unit, 3 binary unit, 93 integration in 8 files, 115 documentation examples; before this change 152), `RUSTDOCFLAGS=-Dwarnings cargo doc --no-deps`, `cargo-deny 0.20.2` (ok; one warning, a yanked `pin-project-lite` already in the lock file), `cargo-machete 0.9.2` (none unused).
- Not verified: the picker against a real Zellij end to end (the tests use a fake `zellij`; real Zellij 0.46.1 was used for the T4 measurements only). Not reviewed yet.

## Next steps
0. PICK-004: fresh independent review of `feature/12-pick-004-restore`; decide the open point above; after the merge Ourio (`OUR-041` slice 3) can require `ouro-terminal-picker >= 0.2.0`.
1. Fresh independent review of `feature/5-desktop-aur` (issue `#5`).
2. Merge into `main` (`Closes #5`) after review PASS.
3. Tag `v0.1.1`, update `packaging/arch/PKGBUILD` `sha512sums` from the published GitHub `v0.1.1.tar.gz` tarball (via `aur-update-sha.py`), regenerate `.SRCINFO`, run a clean local `makepkg` build, and manually upload `PKGBUILD` + `.SRCINFO` to AUR `master`.
