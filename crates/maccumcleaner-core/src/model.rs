//! Shared data types used by every scanner/remover module.
//! See docs/SPEC.md §4.1.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Cache,
    Log,
    TrashItem,
    Leftover,
    Duplicate,
    HiddenOrphan,
    LargeFile,
    LanguagePack,
    BrowserExtension,
    LoginItem,
}

/// A single file-system entity a scan has flagged.
#[derive(Debug, Clone)]
pub struct ScanItem {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub kind: ItemKind,
    pub modified_at: SystemTime,
    /// Human-readable "why this is listed" shown in the review UI.
    pub reason: String,
    /// Heuristic confidence flag. The UI must still ask before removing —
    /// this is a hint for default checkbox state, not an authorization.
    pub safe_to_remove: bool,
}

/// A named group of items, as shown in one row/section of the review UI.
#[derive(Debug, Clone)]
pub struct ScanCategory {
    pub id: &'static str,
    pub title: String,
    pub items: Vec<ScanItem>,
    pub total_size_bytes: u64,
}

impl ScanCategory {
    pub fn empty(id: &'static str, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            items: Vec::new(),
            total_size_bytes: 0,
        }
    }
}

/// Result returned by any scanner.
#[derive(Debug, Clone)]
pub struct ScanReport {
    pub category: ScanCategory,
    pub scanned_paths: usize,
    pub duration: Duration,
}

/// Options controlling how `Remover::remove` behaves.
#[derive(Debug, Clone)]
pub struct RemoveOptions {
    /// Move to Trash (default, reversible) instead of permanently deleting.
    pub move_to_trash: bool,
}

impl Default for RemoveOptions {
    fn default() -> Self {
        Self {
            move_to_trash: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RemoveReport {
    pub removed: Vec<PathBuf>,
    pub skipped: Vec<PathBuf>,
    pub freed_bytes: u64,
}
