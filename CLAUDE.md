# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

MacuumCleaner: an original macOS system-maintenance app in Rust. The repo is currently a **skeleton**: types and trait shapes exist, but scanner bodies are stubs (`scan_stub` returning empty reports, or `Err(ScanError::NotImplemented(..))`). Nothing scans or deletes real files yet. Build modules out one at a time, starting with `overview` and `cleanup` (per SPEC §7).

[docs/SPEC.md](docs/SPEC.md) is the source of truth for module behavior (§5), data model (§4.1), and safety rules (§4.3). Read the relevant section before implementing a module. The spec was written from black-box observation of the category of app. Do not copy code, strings, assets, branding or license-check logic from any other cleaner product.

## Commands

Cargo workspace (`crates/macuumcleaner-core`, `crates/macuumcleaner-cli`). Run from the repo root:

```bash
cargo build                                   # whole workspace
cargo test                                    # all tests (none exist yet)
cargo test -p macuumcleaner-core <test_name>       # single test
cargo clippy --workspace --all-targets
cargo run -p macuumcleaner-cli -- overview         # also: duplicates [root], list-apps
```

The repo is under git. `.gitignore` ignores `target` but not `Cargo.lock` or `.DS_Store`.

## Architecture

- **`macuumcleaner-core`**: all scanning/cleaning logic, no UI dependency. One module per feature in the spec (`overview`, `cleanup`, `speedup`, `uninstaller`, `file_manager`, `duplicates`, `hidden_files`, `disk_map`, `browser_extensions`, `licensing`, `permissions`), plus shared `model`, `scan_context`, `skip_list`.
- **`macuumcleaner-cli`**: thin clap-based dev harness that calls into core. It exists so the engine can be built and tested before the UI exists. The chosen UI shell is native SwiftUI calling the Rust core via a C ABI/uniffi binding (SPEC §2), so keep core's public API FFI-friendly. Don't put logic in the CLI.

Key cross-file contracts (defined in [lib.rs](crates/macuumcleaner-core/src/lib.rs) and [model.rs](crates/macuumcleaner-core/src/model.rs)):

- `Scanner` trait (`id()` + `scan(&ScanContext) -> ScanReport`) and `Remover` trait (`remove(&[ScanItem], &RemoveOptions)`) are deliberately separate. Scanning must never delete. Removal is a distinct, user-confirmed step and defaults to move-to-Trash (`RemoveOptions::move_to_trash = true`).
- Every scanner returns a `ScanReport` wrapping a `ScanCategory` of `ScanItem`s. Each `ScanItem` carries a `reason` string and a `safe_to_remove` hint that only sets default checkbox state; it is not authorization.
- `ScanContext` is injected into every scan. `root` is the real home dir in production and a `tempfile::TempDir` in tests, which is how dry-run and testing without touching the real file system works. It also carries the `SkipList` (check `ctx.is_skipped(path)` before listing an item as removable) and `has_full_disk_access` (degrade gracefully when false rather than erroring).
- `cleanup` is split into independent sub-scanners (`CachesScanner`, `LogsScanner`, `TrashScanner`, `UpdaterLeftoversScanner`, `UnusedLanguagesScanner`) with ids like `cleanup.caches`, so the UI can toggle each separately. They currently all route through a shared `scan_stub`.
- `ScanError` and `RemoveError` live in `lib.rs`. `RemoveError::SkipListed` is the refusal path for skip-listed items.

Safety rules from SPEC §4.3 to preserve in any implementation: skip list checked before anything is shown as removable; stay within the home directory unless Full Disk Access is granted; every scanner must be runnable against a virtual root.

`duplicates` is specced as two-pass (group by size, then blake3 hash same-size groups, then byte-compare to confirm). `blake3`, `walkdir` and `thiserror` are already core dependencies.

## Progress log & resume guide (keep updated after every task)

**Env:** Homebrew rust/llvm were reinstalled (rustc 1.100.1) and re-pinned; the old libz3 workaround is no longer needed.

**Parallel-work rules:** one agent per module file; agents must not edit `CLAUDE.md`, `lib.rs`, `Cargo.toml` or `macuumcleaner-cli/src/main.rs` (the coordinator does). Shared helper: `fsutil::dir_size`. Deps already added: `libc`, `plist`, `walkdir`, `blake3`, `thiserror`; dev: `tempfile`.

### Status (all batches merged: `cargo test --workspace` = 60 pass, clippy clean)
| Module | File | Status / API notes |
|---|---|---|
| overview | overview.rs | DONE. statvfs; `DiskOverview.category_breakdown` |
| cleanup (5 scanners) | cleanup.rs | DONE. 8 tests |
| remover | remover.rs | DONE. `FsRemover::new(skip_list, trash_dir)`; root/trash refusal = `RemoveError::Io(PermissionDenied)` |
| uninstaller | uninstaller.rs | DONE. `list_apps(ctx)`, `list_installed_apps()`, `find_leftovers(ctx,&app)`, `LeftoverScanner`; `list_apps_in(dirs,ctx)` added; scans `<root>/Applications` (+ `/Applications` only when root==$HOME), dedupes by bundle id |
| file_manager | file_manager.rs | DONE. `BiggestFilesScanner{limit,min_size_bytes}`, `scan_with_progress` |
| duplicates | duplicates.rs | DONE. `find_duplicates(ctx)`, `DuplicatesScanner` |
| disk_map | disk_map.rs | DONE. `build_disk_map(ctx, max_depth) -> DiskMapNode` |
| speedup | speedup.rs | DONE (read-only). `list_login_items`, `parse_vm_stat`, `get_memory_stats`; system dirs mapped under `<root>/system/Library/...` (convention to confirm) |
| browser_extensions | browser_extensions.rs | DONE (Chromium + `SafariSource`; Safari reader VERIFIED against a real Mac: single `AppExtensions/Extensions.plist` keyed `"<bundle id> (<TEAMID>)"`; no name/version/enabled available; informational only (path is the shared plist, never removable); needs Full Disk Access). `ExtensionSource::list_extensions(&ctx)` |
| licensing, permissions | licensing.rs, permissions.rs | DONE. `TrialBackend` (14d), `ensure_full_disk_access()` |
| skip_list | skip_list.rs | DONE. `add` now returns `io::Result`; `save/load/default_path` |
| FFI | crates/macuumcleaner-ffi | DONE. C ABI (JSON in/out): `mc_scan(scanner_id, root)`, `mc_overview(root)`, `mc_remove(items_json, root, move_to_trash)`, `mc_free_string`; header `include/macuumcleaner.h`; catch_unwind on all; mc_remove re-checks skip list, trash = `<root>/.Trash`. mc_remove now validates every path: absolute, no `.`/`..`, parent canonicalized, strict descendant of canonical root (symlink escapes rejected); skip list matched in raw + canonical form (6 tests) |
| hidden_files | hidden_files.rs | DONE. `HiddenOrphansScanner` id "hidden_files"; broad allowlist; always safe_to_remove=false |
| CLI wiring | cli main.rs | DONE. Global `--root` (default $HOME); subcommands overview, cleanup [--only], duplicates, biggest, disk-map, login-items, extensions, leftovers, hidden, list-apps; every command honors the skip list; opt-in `cleanup --remove` / `duplicates --remove` (`--yes`, `--include-unsafe`, `--permanent`; default move-to-Trash; tests in cli/tests/remove.rs) |

### UI review findings (from screenshots of every tab)
Fixed: usage-ring red blob; scans lost on tab switch (models now owned by ContentView); blank list while scanning (now a progress message); duplicate-looking "Cache" rows (now "parent › name"); sparse files over-reported (Docker.raw showed 494 GB: `fsutil::size_on_disk` = min(len, blocks*512)); GB vs MB wording.
Items (a)-(e) DONE: FDA onboarding banner (`FDABanner.swift`); real Uninstaller (`UninstallerView.swift`, FFI `mc_list_apps`/`mc_leftovers`/`mc_remove_app`); async scans with progress + cancel (`mc_scan_start/status/result/cancel`, `ScanContext.cancel/progress`); Cleanup grouped by scanner/app with collapsible sections; build re-notarized (stapled, spctl accepted). Runtime click-through of the new screens is NOT yet done (only launch verified). A cancelled handle returns "unknown handle" from `mc_scan_status` (Swift treats it as cancelled).

Keyword search + sort (size/path) implemented on all list tabs (`SearchSortBar`, `ScanModel.query/sortKey`); SPEC §4.4. Removal only acts on selected AND visible items. Biggest Files is now removable (nothing pre-selected). Not yet GUI-verified.

**Release policy:** do NOT notarize or release until every feature is complete (user decision). Notarize once, at the very end.

Coming-soon tabs now built (compiled + launch only; NOT yet clicked through): Hidden Files, Browser Extensions (list-only, no removal), Speedup (login items + memory; FFI `mc_login_items`/`mc_memory_stats`), Disk Map (treemap; FFI `mc_disk_map`, 50 children/node cap + "Other"). Duplicates now start unticked with "Select all extras".

**Branching:** work directly on `main` (user decision, 2026-12-10); push only when asked.

**UI:** Bento is the standard UI on `main`. The old Base UI (tag `base-ui`, branch `feature/core-modules`) was removed; it remains in git history.

**Session end (2026-12-10):** all module tabs built and user-tested (Uninstaller incl. admin + batch, Trash button, Hidden Files, FDA card). Bento UI approved and merged to `main`. SPEC §4.5/§4.6 document removal/Trash/admin rules and the UI.

### Next
1. Click through Speedup, Disk Map and Browser Extensions tabs.
2. v0.1 scope: suggested = overview, cleanup, uninstaller, biggest files, duplicates (others "Coming soon") — awaiting user OK.
3. Before public release: trademark/App Store name check, icon, DMG packaging, privacy stance (SPEC §6), re-notarize.

**Icon:** "Vacuum Mac" (Midnight style): `app/Resources/AppIcon.svg` is the master; `scripts/make_icon.sh` regenerates `AppIcon.icns`/`.png`; `build_app.sh` bundles it.

**Release v0.1.0 (published):** signed and notarized DMG on GitHub Releases; Homebrew tap `git-maniam/homebrew-macuumcleaner` (cask `macuumcleaner`). For a new release bump version in `build_app.sh`, `release.sh`, `make_dmg.sh`, then update the cask version and sha256.
