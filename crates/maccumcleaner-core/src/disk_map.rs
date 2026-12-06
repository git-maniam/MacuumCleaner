//! Disk-usage tree for a visual treemap. Rendering (e.g. a squarified
//! treemap layout) belongs in the UI layer — this module only builds the
//! data. See docs/SPEC.md §5.8.

use std::path::PathBuf;

use crate::ScanError;

#[derive(Debug, Clone)]
pub struct DiskMapNode {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub children: Vec<DiskMapNode>,
}

pub fn build_disk_map(_root: &std::path::Path) -> Result<DiskMapNode, ScanError> {
    // TODO: single recursive walk accumulating sizes bottom-up.
    Err(ScanError::NotImplemented("disk_map::build_disk_map"))
}
