//! Disk-usage tree for a visual treemap. Rendering (e.g. a squarified
//! treemap layout) belongs in the UI layer — this module only builds the
//! data. See docs/SPEC.md §5.8.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{ScanContext, ScanError};

#[derive(Debug, Clone)]
pub struct DiskMapNode {
    pub path: PathBuf,
    /// Files: own length. Directories: sum of all descendants, including any
    /// pruned by `max_depth`.
    pub size_bytes: u64,
    pub is_dir: bool,
    /// Sorted by `size_bytes` descending (ties by path). Empty for files and
    /// for directories at the `max_depth` cutoff.
    pub children: Vec<DiskMapNode>,
}

/// Walk `ctx.root` once and build a size tree. Symlinks are never followed
/// (they count as their own link size), skip-listed and unreadable entries
/// are omitted. `max_depth` limits only the returned tree (root = depth 0);
/// sizes below the cutoff are still rolled up into their ancestors.
pub fn build_disk_map(
    ctx: &ScanContext,
    max_depth: Option<usize>,
) -> Result<DiskMapNode, ScanError> {
    let meta = fs::symlink_metadata(&ctx.root).map_err(|source| ScanError::Io {
        path: ctx.root.clone(),
        source,
    })?;
    if ctx.is_skipped(&ctx.root) {
        return Ok(DiskMapNode {
            path: ctx.root.clone(),
            size_bytes: 0,
            is_dir: meta.is_dir(),
            children: Vec::new(),
        });
    }
    Ok(walk(ctx, &ctx.root, &meta, 0, max_depth))
}

fn walk(
    ctx: &ScanContext,
    path: &Path,
    meta: &fs::Metadata,
    depth: usize,
    max_depth: Option<usize>,
) -> DiskMapNode {
    let mut node = DiskMapNode {
        path: path.to_path_buf(),
        size_bytes: 0,
        is_dir: false,
        children: Vec::new(),
    };
    // symlink_metadata: a symlink reports is_dir() == false, so never followed.
    if !meta.is_dir() {
        node.size_bytes = meta.len();
        return node;
    }
    node.is_dir = true;
    let keep = max_depth.is_none_or(|m| depth < m);
    let Ok(entries) = fs::read_dir(path) else {
        return node;
    };
    for entry in entries.flatten() {
        let child_path = entry.path();
        if ctx.is_skipped(&child_path) {
            continue;
        }
        let Ok(child_meta) = fs::symlink_metadata(&child_path) else {
            continue;
        };
        let child = walk(ctx, &child_path, &child_meta, depth + 1, max_depth);
        node.size_bytes += child.size_bytes;
        if keep {
            node.children.push(child);
        }
    }
    node.children
        .sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.path.cmp(&b.path)));
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(p: &Path, n: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0u8; n]).unwrap();
    }

    #[test]
    fn sums_and_sorts() {
        let t = tempfile::tempdir().unwrap();
        write(&t.path().join("a/x.bin"), 100);
        write(&t.path().join("a/b/y.bin"), 50);
        write(&t.path().join("c.bin"), 400);
        let ctx = ScanContext::new(t.path());
        let m = build_disk_map(&ctx, None).unwrap();
        assert_eq!(m.size_bytes, 550);
        assert_eq!(m.children[0].path, t.path().join("c.bin"));
        assert_eq!(m.children[1].size_bytes, 150);
        assert_eq!(m.children[1].children[0].size_bytes, 100);
    }

    #[test]
    fn max_depth_prunes_but_rolls_up() {
        let t = tempfile::tempdir().unwrap();
        write(&t.path().join("a/b/y.bin"), 50);
        let ctx = ScanContext::new(t.path());
        let m = build_disk_map(&ctx, Some(1)).unwrap();
        assert_eq!(m.size_bytes, 50);
        assert_eq!(m.children[0].size_bytes, 50);
        assert!(m.children[0].children.is_empty());
        let m0 = build_disk_map(&ctx, Some(0)).unwrap();
        assert_eq!(m0.size_bytes, 50);
        assert!(m0.children.is_empty());
    }

    #[test]
    fn honors_skip_list() {
        let t = tempfile::tempdir().unwrap();
        write(&t.path().join("keep.bin"), 10);
        write(&t.path().join("skip/z.bin"), 999);
        let mut ctx = ScanContext::new(t.path());
        ctx.skip_list.add(t.path().join("skip")).unwrap();
        let m = build_disk_map(&ctx, None).unwrap();
        assert_eq!(m.size_bytes, 10);
        assert_eq!(m.children.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlinks() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(&outside.path().join("big.bin"), 5000);
        std::os::unix::fs::symlink(outside.path(), t.path().join("link")).unwrap();
        let ctx = ScanContext::new(t.path());
        let m = build_disk_map(&ctx, None).unwrap();
        assert!(m.size_bytes < 5000);
        assert!(m.children.iter().all(|c| !c.is_dir));
    }

    #[test]
    fn missing_root_errors() {
        let ctx = ScanContext::new("/nonexistent/macuum-test");
        assert!(build_disk_map(&ctx, None).is_err());
    }
}
