//! Dashboard summary: total/used/free disk space and a reclaimable estimate.
//! See docs/SPEC.md §5.1.

use crate::{ScanContext, ScanError};

#[derive(Debug, Clone, Default)]
pub struct DiskOverview {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    /// Rough "you could probably reclaim about this much" figure, computed
    /// from a cheap pass over known junk locations (not a full scan).
    pub reclaimable_estimate_bytes: u64,
}

pub fn get_overview(_ctx: &ScanContext) -> Result<DiskOverview, ScanError> {
    // TODO: query volume stats (statfs via `nix`/`libc`, or shell `diskutil
    // info` as a first pass) and a cheap estimate pass over cleanup targets.
    Err(ScanError::NotImplemented("overview::get_overview"))
}
