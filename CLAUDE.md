# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

MaccumCleaner: an original macOS system-maintenance app in Rust. The repo is currently a **skeleton**: types and trait shapes exist, but scanner bodies are stubs (`scan_stub` returning empty reports, or `Err(ScanError::NotImplemented(..))`). Nothing scans or deletes real files yet. Build modules out one at a time, starting with `overview` and `cleanup` (per SPEC §7).

[docs/SPEC.md](docs/SPEC.md) is the source of truth for module behavior (§5), data model (§4.1), and safety rules (§4.3). Read the relevant section before implementing a module. The spec was written from black-box observation of the category of app. Do not copy code, strings, assets, branding or license-check logic from any other cleaner product.

## Commands

Cargo workspace (`crates/maccumcleaner-core`, `crates/maccumcleaner-cli`). Run from the repo root:

```bash
cargo build                                   # whole workspace
cargo test                                    # all tests (none exist yet)
cargo test -p maccumcleaner-core <test_name>       # single test
cargo clippy --workspace --all-targets
cargo run -p maccumcleaner-cli -- overview         # also: duplicates [root], list-apps
```

The repo is under git. `.gitignore` ignores `target` but not `Cargo.lock` or `.DS_Store`.

## Architecture

- **`maccumcleaner-core`**: all scanning/cleaning logic, no UI dependency. One module per feature in the spec (`overview`, `cleanup`, `speedup`, `uninstaller`, `file_manager`, `duplicates`, `hidden_files`, `disk_map`, `browser_extensions`, `licensing`, `permissions`), plus shared `model`, `scan_context`, `skip_list`.
- **`maccumcleaner-cli`**: thin clap-based dev harness that calls into core. It exists so the engine can be built and tested before the UI exists. The chosen UI shell is native SwiftUI calling the Rust core via a C ABI/uniffi binding (SPEC §2), so keep core's public API FFI-friendly. Don't put logic in the CLI.

Key cross-file contracts (defined in [lib.rs](crates/maccumcleaner-core/src/lib.rs) and [model.rs](crates/maccumcleaner-core/src/model.rs)):

- `Scanner` trait (`id()` + `scan(&ScanContext) -> ScanReport`) and `Remover` trait (`remove(&[ScanItem], &RemoveOptions)`) are deliberately separate. Scanning must never delete. Removal is a distinct, user-confirmed step and defaults to move-to-Trash (`RemoveOptions::move_to_trash = true`).
- Every scanner returns a `ScanReport` wrapping a `ScanCategory` of `ScanItem`s. Each `ScanItem` carries a `reason` string and a `safe_to_remove` hint that only sets default checkbox state; it is not authorization.
- `ScanContext` is injected into every scan. `root` is the real home dir in production and a `tempfile::TempDir` in tests, which is how dry-run and testing without touching the real file system works. It also carries the `SkipList` (check `ctx.is_skipped(path)` before listing an item as removable) and `has_full_disk_access` (degrade gracefully when false rather than erroring).
- `cleanup` is split into independent sub-scanners (`CachesScanner`, `LogsScanner`, `TrashScanner`, `UpdaterLeftoversScanner`, `UnusedLanguagesScanner`) with ids like `cleanup.caches`, so the UI can toggle each separately. They currently all route through a shared `scan_stub`.
- `ScanError` and `RemoveError` live in `lib.rs`. `RemoveError::SkipListed` is the refusal path for skip-listed items.

Safety rules from SPEC §4.3 to preserve in any implementation: skip list checked before anything is shown as removable; stay within the home directory unless Full Disk Access is granted; every scanner must be runnable against a virtual root.

`duplicates` is specced as two-pass (group by size, then blake3 hash same-size groups, then byte-compare to confirm). `blake3`, `walkdir` and `thiserror` are already core dependencies.
