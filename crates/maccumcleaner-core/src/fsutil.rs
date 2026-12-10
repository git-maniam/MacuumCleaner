//! Small shared filesystem helpers.

use std::path::Path;
use walkdir::WalkDir;

/// Total size in bytes of regular files under `path` (or the file's own size).
/// Does not follow symlinks; unreadable entries are skipped.
pub fn dir_size(path: &Path) -> u64 {
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}
