# MacuumCleaner

<img src="app/Resources/AppIcon.png" width="128" alt="MacuumCleaner icon">

An original macOS system-maintenance app, built from scratch in Rust.

- Spec: [`docs/SPEC.md`](docs/SPEC.md) — read this first. It records the
  feature categories this kind of app typically has (dashboard, junk cleanup,
  uninstaller, duplicate finder, etc.), written in our own words from
  black-box observation, with an original architecture and data model.
- `crates/macuumcleaner-core` — all scanning/cleaning logic, UI-agnostic.
- `crates/macuumcleaner-cli` — a thin CLI for exercising the core engine while the
  SwiftUI shell (see spec §2) exists.

## Status

Skeleton only. Every scanner module is a stub returning `todo!()` or an empty
report — nothing here scans or deletes real files yet. Flesh out one module at
a time, starting with `overview` and `cleanup` per the spec's open questions.

## Getting started

```bash
cd crates/macuumcleaner-cli
cargo run -- overview
```
