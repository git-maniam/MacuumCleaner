//! Application list + leftover-file discovery on removal.
//! See docs/SPEC.md §5.4.

use std::path::PathBuf;

use crate::{ScanContext, ScanError, ScanReport, Scanner};

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    pub bundle_id: String,
    pub version: String,
    pub bundle_path: PathBuf,
}

pub fn list_installed_apps() -> Result<Vec<InstalledApp>, ScanError> {
    // TODO: enumerate /Applications and ~/Applications, read each bundle's
    // Info.plist for CFBundleName/CFBundleIdentifier/CFBundleShortVersionString.
    Err(ScanError::NotImplemented("uninstaller::list_installed_apps"))
}

/// Finds files likely left behind by `app` under the usual per-app support
/// locations. Fuzzy-matches on name/bundle id — always a heuristic, the UI
/// must show matches for confirmation rather than auto-removing them.
pub struct LeftoverScanner {
    pub app: InstalledApp,
}

impl Scanner for LeftoverScanner {
    fn id(&self) -> &'static str {
        "uninstaller.leftovers"
    }

    fn scan(&self, _ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        // TODO: search ~/Library/{Application Support,Caches,Preferences,
        // Logs,Saved Application State} for entries matching self.app.
        Err(ScanError::NotImplemented("uninstaller::LeftoverScanner::scan"))
    }
}
