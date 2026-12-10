# MacuumCleaner — Functional Specification (v0.1 draft)

## 1. Purpose and scope

This document specifies an **original** macOS system-maintenance application to be
built in Rust. It was written after a black-box review of the general
feature categories found in a popular commercial Mac-cleaning suite (menu labels,
localization-file category names, app bundle metadata) — not from any decompiled
source code. No code, assets, text strings, icons, or branding from that product
are reused anywhere here. Everything below — module names, data structures, UX
copy, architecture — is original and meant to be rewritten further as you build.

**Product name:** MacuumCleaner (crate/package prefix `macuumcleaner`). Avoid
names confusingly similar to existing products in this space.

### Non-goals
- Not a byte-for-byte clone. Feature *categories* are common to this whole class
  of utility (every "Mac cleaner" app has an uninstaller, a duplicate finder,
  etc.) — the implementation, UX, data model, and visual design here are ours.
- Not a kernel extension / system-extension project in v0.1. Everything below
  operates in user space with standard file-system and process APIs.

## 2. Target platform

- macOS 13+ (Ventura and later), Apple Silicon + Intel (universal binary).
- Core logic in Rust (`macuumcleaner-core`), reusable from any shell.
- UI shell: **decided — native SwiftUI** calling into `macuumcleaner-core` via a
  C ABI / `uniffi` binding. Gives a modern native look/feel and easy access to
  AppKit-only APIs (Full Disk Access prompts, Login Items API, NSWorkspace, etc.).
  Rust remains the preferred stack for all logic; the Swift layer is UI only.
  (Tauri was considered and not chosen.)
- The CLI crate (`macuumcleaner-cli`) lets you build and test the core engine
  independently of the UI.

## 3. High-level feature map

Based on the category structure observed (names below are our own labels, not
copied from any other product):

| Module | Purpose |
|---|---|
| `overview` | Dashboard: total/used/free disk space, a breakdown of space by our own category buckets, "space we could reclaim" estimate. |
| `cleanup` | Scans and removes safe-to-delete junk: caches, logs, old updater leftovers, trash, language files the user doesn't use, broken login items. Always shows a review list before deleting; nothing is removed without explicit confirmation. |
| `speedup` | Lists login items / launch agents & daemons the user can disable; shows memory pressure and top memory consumers; lets the user free inactive memory. |
| `uninstaller` | Lists installed applications; when the user removes one, also finds and offers to remove that app's leftover support files, caches, preferences, and launch agents ("leftovers"). |
| `file_manager` | Lightweight file browser focused on large/old/rarely-used files, with quick actions (reveal in Finder, move to Trash, add to skip list). |
| `biggest_files` | Finds the largest files/folders across chosen locations, sortable, with previews. |
| `duplicates` | Finds duplicate files by content hash (not just name/size), groups them, lets the user keep one copy per group. |
| `hidden_files` | Finds hidden files/folders left behind by uninstalled or misbehaving apps, outside the normal app-support locations. |
| `disk_map` | Visual treemap of disk usage by folder, for manual exploration. |
| `browser_extensions` | Lists installed extensions for supported browsers and lets the user disable/remove them. |
| `skip_list` | Cross-cutting: user-managed exclusion list — paths that scans should never touch or suggest for deletion. |
| `licensing` | Trial/paid state, license activation, feature gating for a free vs. pro tier. |
| `permissions` | Wraps the macOS permission dance (Full Disk Access, Automation/AppleEvents, Photos, etc.) with clear, honest explanations of *why* each is requested. |

## 4. Cross-cutting architecture

```
macuumcleaner/
├── crates/
│   ├── macuumcleaner-core/     # all scanning/cleaning logic, no UI dependency
│   └── macuumcleaner-cli/      # thin CLI over macuumcleaner-core, for dev/testing
└── docs/
    └── SPEC.md            # this file
```

### 4.1 Core data model (`macuumcleaner-core::model`)

```rust
/// A single file-system entity a scan has flagged.
pub struct ScanItem {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub kind: ItemKind,
    pub modified_at: SystemTime,
    pub reason: String,       // human-readable "why this is listed"
    pub safe_to_remove: bool, // heuristic confidence flag — UI should still ask
}

pub enum ItemKind {
    Cache, Log, TrashItem, Leftover, Duplicate, HiddenOrphan,
    LargeFile, LanguagePack, BrowserExtension, LoginItem,
}

/// Grouping used by every scanner module.
pub struct ScanCategory {
    pub id: &'static str,
    pub title: String,
    pub items: Vec<ScanItem>,
    pub total_size_bytes: u64,
}

/// Result returned by any scanner.
pub struct ScanReport {
    pub category: ScanCategory,
    pub scanned_paths: usize,
    pub duration: Duration,
}
```

### 4.2 Scanner trait

```rust
pub trait Scanner {
    /// Human-readable id, e.g. "cleanup.caches"
    fn id(&self) -> &'static str;
    /// Run the scan. Must never delete anything — scanning and acting are
    /// always separate steps so the UI can show a review screen.
    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError>;
}

pub trait Remover {
    /// Move the given items to Trash (preferred) or delete, per settings.
    /// Must respect the skip list and must be reversible where possible
    /// (Trash, not unlink, by default).
    fn remove(&self, items: &[ScanItem], opts: &RemoveOptions) -> Result<RemoveReport, RemoveError>;
}
```

### 4.3 Safety rules (apply to every module)
1. **Scan ≠ delete.** No scanner ever deletes; only an explicit, user-approved
   `Remover::remove` call does, and it defaults to moving to Trash.
2. **Skip list is checked everywhere**, before an item is even shown as
   removable.
3. **Nothing outside the user's home directory and explicitly-granted locations**
   is touched without Full Disk Access having been granted and explained.
4. **Dry-run mode** for every scanner, so the CLI and tests can run without
   touching the real file system (inject a virtual `ScanContext` root).

### 4.4 List-tab interaction rules (every tab that lists files or apps)
1. **Keyword search.** Each list tab has a search box. Space-separated words are
   AND-ed, case-insensitive, matched against the full path and the reason text
   (Uninstaller: app name and bundle path). Example: "Antigravity" narrows the
   list to everything belonging to that app.
2. **Remove only what matches.** While a keyword is active, removal acts only
   on items that are both selected and visible; hidden items are never touched,
   even if previously ticked. "Select all matches" / "Clear matches" operate on
   the visible set. The confirmation dialog states the filter.
3. **Sorting.** Every list can be sorted by size or by path, ascending or
   descending (default: size, largest first) so users can go after the largest
   items first. Uninstaller also offers name. Grouped views (Cleanup) sort rows
   within groups and sort app sub-groups by the same key.
4. **Duplicates start with nothing ticked.** A one-click "Select all extras"
   ticks every non-keeper copy (respecting the active keyword); "Clear" unticks all.
5. Search and sort are UI-layer concerns over the scan results; they never
   change what the scanners find or the safety rules in 4.3.
6. Removal remains opt-in: Biggest Files items are never pre-selected
   (`safe_to_remove=false`) but can now be moved to Trash after confirmation.

### 4.5 Removal, Trash and administrator rights (implemented)
1. **Trash is not a scan category.** It is never listed in Cleanup. Every tab that can
   remove files shows an **"Empty Trash <size>"** button next to "Move to Trash". The
   size is live: it refreshes on launch, when the app becomes active, and after every
   removal. Emptying is confirmed and permanent. Items macOS protects (root-owned)
   are offered a one-time **"Delete as administrator"** step. That step only accepts
   paths inside `~/.Trash`.
2. **Items already in the Trash are deleted for real**, never "moved to Trash"
   again.
3. **The app never runs as root.** When a normal move fails with permission denied
   (for example, a root-owned app in `/Applications`), the user is offered "Continue as
   administrator". The standard macOS password prompt (`osascript … with administrator
   privileges`) then moves only the validated bundle(s) to the user's Trash and
   `chown`s them back to the user. All paths are validated before the prompt and
   shell-quoted.
4. **Batch uninstall.** Several apps can be ticked and uninstalled together. Protected
   apps are moved behind **a single** password prompt. Only Safe leftovers are taken
   in a batch; Review-level leftovers need the single-app screen.
5. **Protected leftovers don't abort an uninstall.** Leftovers macOS refuses to touch
   (for example, app group containers without Full Disk Access) are skipped and
   reported. A failed rename never falls back to copy+delete unless the error is
   cross-device (`EXDEV`).
6. **Browser extensions are list-only** (user decision). They are removed through
   the browser's own settings. Safari extensions belong to their host app.

### 4.6 UI shell (implemented)
- SwiftUI, macOS 13+, in `app/`. Every module has a tab. Scans run asynchronously with
  progress and Cancel (`mc_scan_start/status/result/cancel`).
- **Full Disk Access** status is an always-visible card at the bottom of the sidebar:
  green "On" when granted; orange "Off" with Open Settings when not. It re-checks
  when the app becomes active.
- **Base UI** = git tag `base-ui` (plain sidebar plus a dashboard). **Bento UI** (branch
  `ui/bento`) replaces the dashboard with a home screen of live, clickable tiles: disk
  ring, cleanup estimate, Trash, live memory sparkline, disk-map thumbnail, apps,
  duplicates, biggest files, hidden files, extensions, and login items. Its layout is
  4 equal columns sized to the window, capped and centred on wide screens, with text
  scaled to tile size. Clicking a tile zooms into that tab. UI experiments live on
  `ui/*` branches until one is chosen.
- **Distribution:** direct (Developer ID, notarized, DMG or GitHub release). The Mac App
  Store is not targeted: its mandatory sandbox prevents Full Disk Access cleaning
  and uninstalling other apps. Notarize once, at the end, when all features are done.

## 5. Module specs (v0.1 depth — flesh out before implementing)

### 5.1 `overview`
- Input: nothing (reads volume stats).
- Output: `{ total, used, free, reclaimable_estimate, category_breakdown }`.
- Uses `statfs`/`DiskArbitration`-equivalent crate, or shells out to `diskutil`
  initially, swap for a native binding later.

### 5.2 `cleanup`
- Sub-scanners: `caches`, `logs`, `trash`, `updater_leftovers`, `unused_languages`.
- Each sub-scanner is its own `Scanner` impl so categories can be toggled
  independently in the UI/settings.
- Known safe cache roots to start from: `~/Library/Caches`, per-app caches under
  `~/Library/Application Support/*/Cache*`, `~/Library/Logs`. (Confirm paths
  against current macOS docs — do not assume for System locations.)

### 5.3 `speedup`
- Login items: read `~/Library/LaunchAgents`, `/Library/LaunchAgents`,
  `/Library/LaunchDaemons` (read-only listing first; disabling requires either
  `launchctl` or the modern `SMAppService` APIs — needs a native/Swift bridge).
- Memory: shell `vm_stat` initially for a v0.1 read-only view; purging memory
  is an OS-level action with real risk — treat as a stretch goal, not v0.1.

### 5.4 `uninstaller`
- List `/Applications` + `~/Applications` bundles, read `Info.plist` for name/
  bundle id/version.
- Leftover search: look for files under `~/Library/{Application Support,
  Caches, Preferences, Logs, Saved Application State}` whose name or bundle id
  fuzzy-matches the removed app. Always show matches for confirmation — fuzzy
  matching is a heuristic, not a guarantee.

### 5.5 `file_manager` / `biggest_files`
- Walk from user-chosen roots (default: home folder), parallel directory walk
  (e.g. `ignore`/`walkdir` crates), stream results incrementally to the UI
  rather than blocking until the whole scan finishes.

### 5.6 `duplicates`
- Two-pass: (1) group by size, (2) hash only same-size groups (xxhash/blake3
  for speed), confirm with full-byte compare on hash collision before calling
  two files duplicates.

### 5.7 `hidden_files`
- List dotfiles/dot-folders under configured roots that don't belong to a
  known, currently-installed app — flag as "orphaned," never auto-remove.

### 5.8 `disk_map`
- Build a tree of `(path, size)` from a single recursive scan, expose it as
  data; treemap rendering is a UI-layer concern (e.g. squarified treemap
  algorithm), not core logic.

### 5.9 `browser_extensions`
- Start with Chromium-based browsers (`~/Library/Application Support/<Browser>/
  Default/Extensions`) and Safari (`sfltool`/extension plist). Each browser is
  its own small adapter implementing a common `ExtensionSource` trait.

### 5.10 `skip_list`
- Simple persisted `Vec<PathBuf>` (or glob patterns) in app support storage;
  exposed as a shared service every scanner takes a reference to.

### 5.11 `licensing`
- v0.1: a `LicenseState { Trial { days_left }, Licensed, Expired }` enum and a
  trait `LicenseBackend` so you can swap in whatever licensing provider/
  cryptographic scheme you choose later (own server, Paddle, Gumroad, etc.).
  **Do not reuse any other vendor's license-check cryptography or endpoints.**

### 5.12 `permissions`
- One function per permission (`ensure_full_disk_access()`, etc.) that returns
  a typed status and a short, honest, original explanation string for the UI
  to show — written by you, in your own words, for your own feature set.

## 6. Privacy & telemetry stance (fill in before shipping)
- Decide and document: what, if anything, is sent off-device (crash reports?
  anonymous usage counts?). Default to **nothing** until you decide otherwise.

## 7. Open questions to resolve before v0.1 code freeze
- [x] UI shell: native SwiftUI over Rust core (decided).
- [x] Bundle id (working): `io.github.git-maniam.macuumcleaner` (no owned domain; derived from GitHub user). Matches the final product name; must not change after the first signed release; always finalize before first signed release.
- [x] Product name: **MacuumCleaner** (decided). Trademark/App Store name clash check still to do before release.
- [x] Source license: MIT (`LICENSE` in repo root). Note: MIT lets anyone fork and strip the trial/paid gating in `licensing`, so any paid tier should rely on convenience/support/signed builds, not on code secrecy.
- [ ] Icon, pricing model.
- [x] Which categories ship in v0.1: all modules are implemented (overview, cleanup,
      uninstaller, biggest_files, duplicates, hidden_files, browser_extensions
      (list-only), speedup (read-only), disk_map).
- [x] Code-signing & notarization pipeline: `scripts/release.sh [--notarize]`
      (Developer ID, hardened runtime, notarytool profile `macuum-notary`). Final
      notarization is deferred until all features are done.
- [ ] Choose the final UI (Base vs. Bento or another `ui/*` experiment).
