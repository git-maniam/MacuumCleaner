//! Dashboard summary: total/used/free disk space and a reclaimable estimate.
//! See docs/SPEC.md §5.1.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::fsutil::dir_size;
use crate::{ScanContext, ScanError};

#[derive(Debug, Clone, Default)]
pub struct DiskOverview {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    /// Rough "you could probably reclaim about this much" figure, computed
    /// from a cheap pass over known junk locations (not a full scan).
    pub reclaimable_estimate_bytes: u64,
    /// Per-category contributions to the estimate: caches, logs, trash.
    pub category_breakdown: Vec<(String, u64)>,
}

/// (label, path relative to root)
const TARGETS: [(&str, &str); 3] = [
    ("caches", "Library/Caches"),
    ("logs", "Library/Logs"),
    ("trash", ".Trash"),
];

fn volume_stats(path: &Path) -> Result<(u64, u64), ScanError> {
    let c = CString::new(path.as_os_str().as_bytes())
        .map_err(|e| ScanError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidInput, e),
        })?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `st` is a valid out-pointer.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Err(ScanError::Io {
            path: path.to_path_buf(),
            source: std::io::Error::last_os_error(),
        });
    }
    let frsize = st.f_frsize as u64;
    let total = st.f_blocks as u64 * frsize;
    let free = st.f_bavail as u64 * frsize;
    Ok((total, free))
}

pub fn get_overview(ctx: &ScanContext) -> Result<DiskOverview, ScanError> {
    let (total, free) = volume_stats(&ctx.root)?;

    let mut breakdown = Vec::with_capacity(TARGETS.len());
    let mut reclaimable = 0u64;
    for (label, rel) in TARGETS {
        let dir = ctx.root.join(rel);
        let size = if ctx.is_skipped(&dir) || !dir.is_dir() {
            0
        } else {
            dir_size(&dir)
        };
        reclaimable = reclaimable.saturating_add(size);
        breakdown.push((label.to_string(), size));
    }

    Ok(DiskOverview {
        total_bytes: total,
        used_bytes: total.saturating_sub(free),
        free_bytes: free,
        reclaimable_estimate_bytes: reclaimable,
        category_breakdown: breakdown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn ctx_for(dir: &TempDir) -> ScanContext {
        ScanContext::new(dir.path().to_path_buf())
    }

    fn write(root: &Path, rel: &str, n: usize) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0u8; n]).unwrap();
    }

    #[test]
    fn volume_stats_are_sane() {
        let tmp = TempDir::new().unwrap();
        let o = get_overview(&ctx_for(&tmp)).unwrap();
        assert!(o.total_bytes > 0);
        assert!(o.free_bytes <= o.total_bytes);
        assert_eq!(o.used_bytes, o.total_bytes - o.free_bytes);
    }

    #[test]
    fn missing_dirs_are_zero() {
        let tmp = TempDir::new().unwrap();
        let o = get_overview(&ctx_for(&tmp)).unwrap();
        assert_eq!(o.reclaimable_estimate_bytes, 0);
        assert_eq!(o.category_breakdown.len(), 3);
        assert!(o.category_breakdown.iter().all(|(_, b)| *b == 0));
    }

    #[test]
    fn sums_known_locations() {
        let tmp = TempDir::new().unwrap();
        write(tmp.path(), "Library/Caches/app/a.bin", 100);
        write(tmp.path(), "Library/Logs/x.log", 20);
        write(tmp.path(), ".Trash/t.txt", 3);
        let o = get_overview(&ctx_for(&tmp)).unwrap();
        assert_eq!(o.reclaimable_estimate_bytes, 123);
        assert_eq!(
            o.category_breakdown,
            vec![
                ("caches".to_string(), 100),
                ("logs".to_string(), 20),
                ("trash".to_string(), 3)
            ]
        );
    }
}
