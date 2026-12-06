//! Orphaned hidden files/folders not belonging to any currently-installed
//! app. Never auto-removed — flagged for manual review only.
//! See docs/SPEC.md §5.7.

use crate::{ScanContext, ScanError, ScanReport, Scanner};

pub struct HiddenOrphansScanner;

impl Scanner for HiddenOrphansScanner {
    fn id(&self) -> &'static str {
        "hidden_files.orphans"
    }

    fn scan(&self, _ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        // TODO: list dotfiles/dot-folders under configured roots, cross
        // reference against uninstaller::list_installed_apps() bundle ids,
        // flag non-matches as orphaned (informational only).
        Err(ScanError::NotImplemented(
            "hidden_files::HiddenOrphansScanner::scan",
        ))
    }
}
