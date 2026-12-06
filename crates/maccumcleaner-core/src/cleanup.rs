//! Junk cleanup: caches, logs, trash, updater leftovers, unused language
//! files. See docs/SPEC.md §5.2.
//!
//! Each sub-scanner below is independent so the UI/settings can toggle them
//! separately.

use crate::{ScanCategory, ScanContext, ScanError, ScanReport, Scanner};

pub struct CachesScanner;
pub struct LogsScanner;
pub struct TrashScanner;
pub struct UpdaterLeftoversScanner;
pub struct UnusedLanguagesScanner;

impl Scanner for CachesScanner {
    fn id(&self) -> &'static str {
        "cleanup.caches"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        scan_stub(self.id(), ctx)
    }
}

impl Scanner for LogsScanner {
    fn id(&self) -> &'static str {
        "cleanup.logs"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        scan_stub(self.id(), ctx)
    }
}

impl Scanner for TrashScanner {
    fn id(&self) -> &'static str {
        "cleanup.trash"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        scan_stub(self.id(), ctx)
    }
}

impl Scanner for UpdaterLeftoversScanner {
    fn id(&self) -> &'static str {
        "cleanup.updater_leftovers"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        scan_stub(self.id(), ctx)
    }
}

impl Scanner for UnusedLanguagesScanner {
    fn id(&self) -> &'static str {
        "cleanup.unused_languages"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        scan_stub(self.id(), ctx)
    }
}

fn scan_stub(id: &'static str, _ctx: &ScanContext) -> Result<ScanReport, ScanError> {
    // TODO: walk the relevant root(s) for this sub-scanner (see SPEC.md §5.2
    // for suggested starting paths), build ScanItems, respect ctx.skip_list.
    Ok(ScanReport {
        category: ScanCategory::empty(id, id),
        scanned_paths: 0,
        duration: Default::default(),
    })
}
