//! Biggest-files / lightweight file browser. See docs/SPEC.md §5.5.

use crate::{ScanContext, ScanError, ScanReport, Scanner};

pub struct BiggestFilesScanner {
    /// How many top entries to keep (streamed incrementally in a real UI).
    pub limit: usize,
}

impl Scanner for BiggestFilesScanner {
    fn id(&self) -> &'static str {
        "file_manager.biggest_files"
    }

    fn scan(&self, _ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        // TODO: walkdir from ctx.root, keep a bounded max-heap of the
        // `limit` largest entries, stream partial results if wired to a UI
        // channel.
        Err(ScanError::NotImplemented(
            "file_manager::BiggestFilesScanner::scan",
        ))
    }
}
