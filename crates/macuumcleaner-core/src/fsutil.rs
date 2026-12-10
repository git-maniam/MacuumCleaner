//! Small shared filesystem helpers.

use std::path::Path;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use walkdir::WalkDir;

/// Bytes a file really occupies on disk: the apparent length, capped by the
/// allocated blocks so sparse files (e.g. VM/Docker disk images) and
/// compressed files aren't over-reported.
pub fn size_on_disk(meta: &Metadata) -> u64 {
    meta.len().min(meta.blocks().saturating_mul(512))
}

/// Total size in bytes of regular files under `path` (or the file's own size).
/// Does not follow symlinks; unreadable entries are skipped.
pub fn dir_size(path: &Path) -> u64 {
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| size_on_disk(&m))
        .sum()
}
