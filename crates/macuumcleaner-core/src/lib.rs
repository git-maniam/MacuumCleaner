//! macuumcleaner-core: the scanning/cleaning engine behind MacuumCleaner.
//!
//! This crate holds no UI code and no vendor-specific logic copied from any
//! other application. See `docs/SPEC.md` at the repo root for the design this
//! skeleton follows, and each module's doc comment for what it still needs.
//!
//! Every module here is currently a stub: types and trait shapes are filled
//! in, scan/remove bodies are `todo!()`. Build them out one at a time.

pub mod model;
pub mod scan_context;
pub mod skip_list;
pub mod fsutil;
pub mod remover;

pub mod overview;
pub mod cleanup;
pub mod speedup;
pub mod uninstaller;
pub mod file_manager;
pub mod duplicates;
pub mod hidden_files;
pub mod disk_map;
pub mod browser_extensions;
pub mod licensing;
pub mod permissions;

pub use model::{ItemKind, RemoveOptions, RemoveReport, ScanCategory, ScanItem, ScanReport};
pub use scan_context::ScanContext;

/// Common error type for scanners. Extend per-module as needed.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("io error at {path:?}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("not yet implemented: {0}")]
    NotImplemented(&'static str),
    #[error("scan cancelled")]
    Cancelled,
}

/// Common error type for removers.
#[derive(Debug, thiserror::Error)]
pub enum RemoveError {
    #[error("io error at {path:?}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("refused: {0} is on the skip list")]
    SkipListed(std::path::PathBuf),
}

/// Every scanner implements this. Scanning never deletes anything — see
/// SPEC.md §4.3 "Safety rules".
pub trait Scanner {
    /// Stable id, e.g. "cleanup.caches". Used for settings/telemetry keys.
    fn id(&self) -> &'static str;

    /// Run the scan against the given context (so tests can inject a fake
    /// root instead of the real file system).
    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError>;
}

/// Implemented by modules that can remove what they (or another scanner)
/// found. Kept separate from `Scanner` so "scan" and "act" are always two
/// distinct, separately-confirmed steps in the UI.
pub trait Remover {
    fn remove(
        &self,
        items: &[ScanItem],
        opts: &RemoveOptions,
    ) -> Result<RemoveReport, RemoveError>;
}
