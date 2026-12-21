---
name: verify-updater-formal
description: Formal TLA+ verification of the portable self-update transaction in `src/updater.rs` (`PreparedInstall`, `DeferredPortableInstall`, `prepare_install`, `finish`, `rollback`, and `Drop`). Use when touching `src/updater.rs` or rollback/staging logic, or when checking updater safety invariants across failures and crashes.
---

# Formal Verification: Portable Updater Transaction (`src/updater.rs`)

Exhaustively checks every execution, rollback, unwind, and crash ordering of the portable binary swap in `src/updater.rs` using TLA+ and TLC.

Canonical TLA+ model files live in `.cursor/skills/verify-updater-formal/model/` (single source of truth across Cursor, Antigravity, Codex, and Claude Code):
- `.cursor/skills/verify-updater-formal/model/PortableUpdater.tla`
- `.cursor/skills/verify-updater-formal/model/PortableUpdater.cfg`
- `.cursor/skills/verify-updater-formal/model/PortableUpdater.view.mjs`

## Properties Verified

- **TypeOK:** Every modeled file slot (`stage`, `backup`, `dest`) and transaction flag stays in its valid domain.
- **RecoveryAlwaysPossible:** A failed update or crash never leaves the user without either a valid executable or a backup (`dest = "original" \/ backup = "original" \/ (committed /\ dest = "new")`).
- **NoUnlaunchedCommit:** Never marks `committed` before the new executable replaces `dest` and returns `Ok` from `launch`.
- **RollbackFailureRetainsBackup:** When `rollback` fails during `finish` and again during `Drop`, `Drop` returns early without deleting `backup`.
- **CleanDropNoOrphans:** Clean completion removes both `stage` and `backup` while leaving `dest` consistent with `committed`.
- **No deadlock in active transaction states.**

## Coverage & Sync Record

- **Last confirmed commit:** `f8c797f` (`origin/main`)
- **Covered files & symbols:** `src/updater.rs` (lines 258–417): `DeferredPortableInstall::{launch_and_finish, abort}`, `stage_portable_release`, `PreparedInstall::{finish, rollback}`, `Drop for PreparedInstall`, `prepare_install`, `install_release`.

## How to Run the Check

1. Run TLA+ / TLC (or pstack `/statechart`) on `.cursor/skills/verify-updater-formal/model/PortableUpdater.tla` with `--view .cursor/skills/verify-updater-formal/model/PortableUpdater.view.mjs` and `--out` pointing to a fresh directory outside the repo (e.g. `%TEMP%`).
2. **Pass (`exit 0`):** inspect `chart.mmd` and confirm transitions still match `src/updater.rs`.
3. **Counterexample (`exit 1`):** trace `report.md` against `src/updater.rs:258-417`. Fix `src/updater.rs` if the code allows the unsafe path (never weaken the TLA+ invariant); if `src/updater.rs` changed safely, update the model files and advance `Last confirmed commit` after re-verifying.
