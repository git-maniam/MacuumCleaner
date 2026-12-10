# MacuumCleaner

<img src="app/Resources/AppIcon.png" width="128" alt="MacuumCleaner icon">

A free, open-source macOS maintenance app: a vacuum cleaner for your Mac. Rust core, native SwiftUI interface.

## Install

```bash
brew install --cask git-maniam/macuumcleaner/macuumcleaner
```

Or download the signed, notarized DMG from the [latest release](https://github.com/git-maniam/MacuumCleaner/releases/latest). Requires macOS 13 or later.

## Features

- **Cleanup**: caches, logs, updater leftovers and unused languages, grouped by app.
- **Uninstaller**: removes apps and their leftovers. Select several and enter the admin password once, only when needed.
- **Duplicates**: finds identical files. Nothing is pre-selected, with a one-click "Select all extras".
- **Biggest Files**, **Hidden Files**, **Disk Map** (treemap), **Speedup** (login items and memory), **Browser Extensions** (list only).
- **Trash**: an "Empty Trash" button that shows the live size.
- **Search and sort** on every list: filter by keyword and remove only the matches.
- **Full Disk Access** status card in the sidebar.

Scanning never deletes. Removal is a separate, confirmed step and moves items to the Trash by default.

## Build from source

```bash
cargo test --workspace                       # Rust core, FFI and CLI tests
cargo build --release -p macuumcleaner-ffi   # required before the Swift build
(cd app && swift build -c release)           # SwiftUI app
cargo run -p macuumcleaner-cli -- overview   # CLI dev harness
```

Release packaging (needs a Developer ID certificate and the `macuum-notary` keychain profile):

```bash
scripts/release.sh --notarize   # build, sign, notarize, staple the app
scripts/make_dmg.sh --notarize  # signed, notarized DMG
scripts/make_icon.sh            # regenerate the icon from app/Resources/AppIcon.svg
```

## Layout

- `crates/macuumcleaner-core`: scanning and cleaning logic, UI-agnostic.
- `crates/macuumcleaner-ffi`: C ABI (JSON in/out) used by the app.
- `crates/macuumcleaner-cli`: thin CLI for exercising the core.
- `app/`: SwiftUI app (Bento home screen).
- [`docs/SPEC.md`](docs/SPEC.md): the source of truth for behaviour and safety rules.

Written from scratch; no code, strings or assets from other cleaner products.

## License

MIT
