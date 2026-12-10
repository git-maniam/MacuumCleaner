//! Biggest-files / lightweight file browser. See docs/SPEC.md §5.5.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use walkdir::WalkDir;

use crate::{ItemKind, ScanCategory, ScanContext, ScanError, ScanItem, ScanReport, Scanner};

const DEFAULT_LIMIT: usize = 100;

pub struct BiggestFilesScanner {
    /// How many top entries to keep.
    pub limit: usize,
    /// Files smaller than this are ignored.
    pub min_size_bytes: Option<u64>,
}

impl Default for BiggestFilesScanner {
    fn default() -> Self {
        Self {
            limit: DEFAULT_LIMIT,
            min_size_bytes: None,
        }
    }
}

fn make_item(path: PathBuf, size: u64, modified: SystemTime) -> ScanItem {
    let human = if size >= 1_000_000_000 {
        format!("{:.1} GB", size as f64 / 1e9)
    } else {
        format!("{:.1} MB", size as f64 / 1e6)
    };
    let age = SystemTime::now()
        .duration_since(modified)
        .map(|d| format!("{} days ago", d.as_secs() / 86_400))
        .unwrap_or_else(|_| "in the future".to_string());
    ScanItem {
        path,
        size_bytes: size,
        kind: ItemKind::LargeFile,
        modified_at: modified,
        reason: format!("Large file ({human} on disk), last modified {age}"),
        safe_to_remove: false,
    }
}

impl BiggestFilesScanner {
    /// Like `scan`, but calls `on_progress` with each file as it enters the
    /// current top-`limit` set. Early items may later be evicted by larger
    /// ones; the returned report is the authoritative final list.
    pub fn scan_with_progress<F>(
        &self,
        ctx: &ScanContext,
        mut on_progress: F,
    ) -> Result<ScanReport, ScanError>
    where
        F: FnMut(&ScanItem),
    {
        let start = Instant::now();
        let min = self.min_size_bytes.unwrap_or(0);
        let mut heap: BinaryHeap<Reverse<(u64, PathBuf, SystemTime)>> = BinaryHeap::new();
        let mut scanned = 0usize;

        let walker = WalkDir::new(&ctx.root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !ctx.is_skipped(e.path()));

        for entry in walker.filter_map(Result::ok) {
            if ctx.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            if !entry.file_type().is_file() {
                continue;
            }
            scanned += 1;
            ctx.bump_progress();
            if self.limit == 0 {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let size = crate::fsutil::size_on_disk(&meta);
            if size < min {
                continue;
            }
            if heap.len() >= self.limit {
                match heap.peek() {
                    Some(Reverse((smallest, _, _))) if size <= *smallest => continue,
                    _ => {
                        heap.pop();
                    }
                }
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let path = entry.into_path();
            on_progress(&make_item(path.clone(), size, modified));
            heap.push(Reverse((size, path, modified)));
        }

        let mut items: Vec<ScanItem> = heap
            .into_iter()
            .map(|Reverse((size, path, modified))| make_item(path, size, modified))
            .collect();
        items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.path.cmp(&b.path)));

        let total = items.iter().map(|i| i.size_bytes).sum();
        Ok(ScanReport {
            category: ScanCategory {
                id: "file_manager.biggest_files",
                title: "Biggest files".to_string(),
                items,
                total_size_bytes: total,
            },
            scanned_paths: scanned,
            duration: start.elapsed(),
        })
    }
}

impl Scanner for BiggestFilesScanner {
    fn id(&self) -> &'static str {
        "file_manager.biggest_files"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        self.scan_with_progress(ctx, |_| {})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(dir: &std::path::Path, name: &str, size: usize) -> PathBuf {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![0u8; size]).unwrap();
        p
    }

    #[test]
    fn top_n_sorted_descending() {
        let t = tempfile::tempdir().unwrap();
        for (i, s) in [10, 500, 300, 40, 200].iter().enumerate() {
            write(t.path(), &format!("d/f{i}"), *s);
        }
        let ctx = ScanContext::new(t.path());
        let s = BiggestFilesScanner { limit: 3, min_size_bytes: None };
        let r = s.scan(&ctx).unwrap();
        let sizes: Vec<u64> = r.category.items.iter().map(|i| i.size_bytes).collect();
        assert_eq!(sizes, vec![500, 300, 200]);
        assert_eq!(r.category.total_size_bytes, 1000);
        assert!(r.category.items.iter().all(|i| !i.safe_to_remove && i.kind == ItemKind::LargeFile));
        assert!(r.category.items[0].reason.starts_with("Large file ("));
        assert_eq!(s.id(), "file_manager.biggest_files");
    }

    #[test]
    fn min_size_and_default_limit() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "a", 5);
        write(t.path(), "b", 50);
        let ctx = ScanContext::new(t.path());
        assert_eq!(BiggestFilesScanner::default().limit, 100);
        let s = BiggestFilesScanner { min_size_bytes: Some(10), ..Default::default() };
        let r = s.scan(&ctx).unwrap();
        assert_eq!(r.category.items.len(), 1);
        assert_eq!(r.category.items[0].size_bytes, 50);
    }

    #[test]
    fn skip_list_and_symlinks_respected() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "skipme/huge", 1000);
        write(t.path(), "ok/small", 10);
        #[cfg(unix)]
        std::os::unix::fs::symlink(t.path().join("ok/small"), t.path().join("link")).unwrap();
        let mut ctx = ScanContext::new(t.path());
        ctx.skip_list.add(t.path().join("skipme")).unwrap();
        let r = BiggestFilesScanner::default().scan(&ctx).unwrap();
        assert_eq!(r.category.items.len(), 1);
        assert!(r.category.items[0].path.ends_with("ok/small"));
    }

    #[test]
    fn progress_callback_fires() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "a", 1);
        write(t.path(), "b", 2);
        let ctx = ScanContext::new(t.path());
        let mut seen = 0;
        let r = BiggestFilesScanner::default()
            .scan_with_progress(&ctx, |_| seen += 1)
            .unwrap();
        assert_eq!(seen, 2);
        assert_eq!(r.category.items.len(), 2);
    }

    #[test]
    fn cancellation_and_progress() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "a", 1);
        write(t.path(), "b", 2);
        let ctx = ScanContext::new(t.path());
        BiggestFilesScanner::default().scan(&ctx).unwrap();
        assert_eq!(ctx.progress.load(std::sync::atomic::Ordering::Relaxed), 2);
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(
            BiggestFilesScanner::default().scan(&ctx),
            Err(ScanError::Cancelled)
        ));
    }
}
