//! Injectable context so scanners can run against a fake root in tests
//! instead of the real file system.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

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
    /// Cooperative cancellation flag; long walkers poll `is_cancelled()`.
    pub cancel: Arc<AtomicBool>,
    /// Files visited so far, bumped by whole-tree walkers.
    pub progress: Arc<AtomicU64>,
}

impl ScanContext {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            skip_list: SkipList::default(),
            has_full_disk_access: false,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn is_skipped(&self, path: &Path) -> bool {
        self.skip_list.contains(path)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn bump_progress(&self) {
        self.progress.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_and_progress_helpers() {
        let ctx = ScanContext::new("/tmp");
        assert!(!ctx.is_cancelled());
        ctx.cancel.store(true, Ordering::Relaxed);
        assert!(ctx.is_cancelled());
        ctx.bump_progress();
        ctx.bump_progress();
        assert_eq!(ctx.progress.load(Ordering::Relaxed), 2);
    }
}
