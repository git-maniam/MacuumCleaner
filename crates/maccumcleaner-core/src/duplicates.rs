//! Duplicate file finder: group by size, hash same-size groups, confirm on
//! hash collision with a full byte compare. See docs/SPEC.md §5.6.

use std::path::PathBuf;

use crate::{ScanContext, ScanError, ScanReport, Scanner};

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub paths: Vec<PathBuf>,
    pub size_bytes: u64,
    pub hash: blake3::Hash,
}

pub struct DuplicatesScanner;

impl Scanner for DuplicatesScanner {
    fn id(&self) -> &'static str {
        "duplicates"
    }

    fn scan(&self, _ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        // TODO:
        // 1. walkdir from ctx.root, group files by size.
        // 2. for groups with >1 entry, hash each file (blake3).
        // 3. on hash match, byte-compare before calling them duplicates.
        // 4. emit one ScanItem per duplicate beyond the first in each group.
        Err(ScanError::NotImplemented("duplicates::DuplicatesScanner::scan"))
    }
}
