//! Injectable context so scanners can run against a fake root in tests
//! instead of the real file system.

use std::path::{Path, PathBuf};

use crate::skip_list::SkipList;

pub struct ScanContext {
    /// Root to scan from. In production, the user's real home directory (or
    /// a user-chosen folder). In tests, a `tempfile::TempDir` path.
    pub root: PathBuf,
    pub skip_list: SkipList,
    /// True once the user has granted Full Disk Access. Scanners that need
    /// locations outside the sandboxed-accessible set should check this and
    /// degrade gracefully (skip + explain) rather than erroring.
    pub has_full_disk_access: bool,
}

impl ScanContext {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            skip_list: SkipList::default(),
            has_full_disk_access: false,
        }
    }

    pub fn is_skipped(&self, path: &Path) -> bool {
        self.skip_list.contains(path)
    }
}
