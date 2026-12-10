//! Duplicate file finder: group by size, hash same-size groups, confirm on
//! hash match with a full byte compare. See docs/SPEC.md §5.6.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

use walkdir::WalkDir;

use crate::{ItemKind, ScanCategory, ScanContext, ScanError, ScanItem, ScanReport, Scanner};

const BUF_SIZE: usize = 64 * 1024;

/// A set of byte-identical files. `paths[0]` is the keeper (oldest by
/// modification time, ties broken by shortest then lexicographic path).
#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub paths: Vec<PathBuf>,
    pub size_bytes: u64,
    pub hash: blake3::Hash,
}

pub struct DuplicatesScanner;

struct Candidate {
    path: PathBuf,
    modified: SystemTime,
}

/// Find groups of identical files under `ctx.root`. Returns the groups and
/// the number of files examined.
pub fn find_duplicates(ctx: &ScanContext) -> Result<(Vec<DuplicateGroup>, usize), ScanError> {
    // Pass 1: group by size.
    let mut by_size: HashMap<u64, Vec<Candidate>> = HashMap::new();
    let mut scanned = 0usize;
    let walker = WalkDir::new(&ctx.root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !ctx.is_skipped(e.path()));
    for entry in walker.filter_map(Result::ok) {
        if ctx.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        scanned += 1;
        ctx.bump_progress();
        if meta.len() == 0 {
            continue;
        }
        by_size.entry(meta.len()).or_default().push(Candidate {
            path: entry.into_path(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }

    // Pass 2: hash same-size files, then confirm byte-for-byte.
    let mut groups = Vec::new();
    for (size, files) in by_size.into_iter().filter(|(_, v)| v.len() > 1) {
        let mut by_hash: HashMap<blake3::Hash, Vec<Candidate>> = HashMap::new();
        for c in files {
            if ctx.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            // Unreadable files are silently dropped (degrade gracefully).
            if let Ok(h) = hash_file(&c.path, &ctx.cancel) {
                by_hash.entry(h).or_default().push(c);
            }
        }
        for (hash, cands) in by_hash.into_iter().filter(|(_, v)| v.len() > 1) {
            for mut confirmed in confirm_identical(cands, ctx)? {
                if confirmed.len() < 2 {
                    continue;
                }
                confirmed.sort_by(|a, b| {
                    a.modified
                        .cmp(&b.modified)
                        .then_with(|| {
                            a.path.as_os_str().len().cmp(&b.path.as_os_str().len())
                        })
                        .then_with(|| a.path.cmp(&b.path))
                });
                groups.push(DuplicateGroup {
                    paths: confirmed.into_iter().map(|c| c.path).collect(),
                    size_bytes: size,
                    hash,
                });
            }
        }
    }
    if ctx.is_cancelled() {
        return Err(ScanError::Cancelled);
    }
    groups.sort_by(|a, b| a.paths[0].cmp(&b.paths[0]));
    Ok((groups, scanned))
}

/// Partition same-hash candidates into sets that are truly byte-identical,
/// comparing each file against a representative of each set.
fn confirm_identical(
    cands: Vec<Candidate>,
    ctx: &ScanContext,
) -> Result<Vec<Vec<Candidate>>, ScanError> {
    let mut sets: Vec<Vec<Candidate>> = Vec::new();
    'next: for c in cands {
        for set in &mut sets {
            if ctx.is_cancelled() {
                return Err(ScanError::Cancelled);
            }
            if files_equal(&set[0].path, &c.path, &ctx.cancel).unwrap_or(false) {
                set.push(c);
                continue 'next;
            }
        }
        sets.push(vec![c]);
    }
    Ok(sets)
}

fn cancelled_io() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "cancelled")
}

fn hash_file(path: &Path, cancel: &AtomicBool) -> io::Result<blake3::Hash> {
    let mut f = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; BUF_SIZE];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled_io());
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize())
}

fn fill(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        let n = r.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

/// Streaming byte-for-byte comparison.
fn files_equal(a: &Path, b: &Path, cancel: &AtomicBool) -> io::Result<bool> {
    let mut ra = BufReader::new(File::open(a)?);
    let mut rb = BufReader::new(File::open(b)?);
    let mut ba = vec![0u8; BUF_SIZE];
    let mut bb = vec![0u8; BUF_SIZE];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled_io());
        }
        let na = fill(&mut ra, &mut ba)?;
        let nb = fill(&mut rb, &mut bb)?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

impl Scanner for DuplicatesScanner {
    fn id(&self) -> &'static str {
        "duplicates"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let start = Instant::now();
        let (groups, scanned_paths) = find_duplicates(ctx)?;
        let mut category = ScanCategory::empty("duplicates", "Duplicate files");
        for g in &groups {
            let keeper = &g.paths[0];
            for (i, p) in g.paths.iter().enumerate() {
                let modified_at = std::fs::metadata(p)
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                let (reason, safe) = if i == 0 {
                    (
                        format!("Original kept; {} identical cop(ies) found", g.paths.len() - 1),
                        false,
                    )
                } else {
                    category.total_size_bytes += g.size_bytes;
                    (
                        format!("Identical to {}, which is kept as the original", keeper.display()),
                        true,
                    )
                };
                category.items.push(ScanItem {
                    path: p.clone(),
                    size_bytes: g.size_bytes,
                    kind: ItemKind::Duplicate,
                    modified_at,
                    reason,
                    safe_to_remove: safe,
                });
            }
        }
        Ok(ScanReport {
            category,
            scanned_paths,
            duration: start.elapsed(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn write(dir: &Path, rel: &str, data: &[u8]) -> PathBuf {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, data).unwrap();
        p
    }

    #[test]
    fn same_content_different_names() {
        let t = TempDir::new().unwrap();
        write(t.path(), "a.txt", b"hello world");
        write(t.path(), "b.txt", b"hello world");
        let (g, _) = find_duplicates(&ScanContext::new(t.path())).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].paths.len(), 2);
        assert_eq!(g[0].size_bytes, 11);
    }

    #[test]
    fn same_size_different_content() {
        let t = TempDir::new().unwrap();
        write(t.path(), "a", b"aaaa");
        write(t.path(), "b", b"bbbb");
        let (g, _) = find_duplicates(&ScanContext::new(t.path())).unwrap();
        assert!(g.is_empty());
    }

    #[test]
    fn empty_files_ignored() {
        let t = TempDir::new().unwrap();
        write(t.path(), "a", b"");
        write(t.path(), "b", b"");
        let (g, _) = find_duplicates(&ScanContext::new(t.path())).unwrap();
        assert!(g.is_empty());
    }

    #[test]
    fn nested_dirs_and_scanner_output() {
        let t = TempDir::new().unwrap();
        write(t.path(), "x/y/deep_copy_name.bin", &vec![7u8; 200_000]);
        write(t.path(), "orig.bin", &vec![7u8; 200_000]);
        write(t.path(), "z/third.bin", &vec![7u8; 200_000]);
        write(t.path(), "unique.bin", &vec![8u8; 200_000]);
        let r = DuplicatesScanner.scan(&ScanContext::new(t.path())).unwrap();
        let items = &r.category.items;
        assert_eq!(items.len(), 3);
        assert!(items.iter().all(|i| i.kind == ItemKind::Duplicate));
        assert_eq!(items.iter().filter(|i| i.safe_to_remove).count(), 2);
        let keeper = items.iter().find(|i| !i.safe_to_remove).unwrap();
        for i in items.iter().filter(|i| i.safe_to_remove) {
            assert!(i.reason.contains(&keeper.path.display().to_string()));
        }
        assert_eq!(r.category.total_size_bytes, 400_000);
        assert_eq!(DuplicatesScanner.id(), "duplicates");
    }

    #[test]
    fn skip_list_respected() {
        let t = TempDir::new().unwrap();
        write(t.path(), "a.txt", b"same");
        write(t.path(), "skipme/b.txt", b"same");
        let mut ctx = ScanContext::new(t.path());
        ctx.skip_list.add(t.path().join("skipme")).unwrap();
        let (g, _) = find_duplicates(&ctx).unwrap();
        assert!(g.is_empty());
    }

    #[test]
    fn cancelled_before_start() {
        let t = TempDir::new().unwrap();
        write(t.path(), "a.txt", b"same");
        write(t.path(), "b.txt", b"same");
        let ctx = ScanContext::new(t.path());
        ctx.cancel.store(true, Ordering::Relaxed);
        assert!(matches!(find_duplicates(&ctx), Err(ScanError::Cancelled)));
        assert!(matches!(DuplicatesScanner.scan(&ctx), Err(ScanError::Cancelled)));
    }

    #[test]
    fn progress_counts_files() {
        let t = TempDir::new().unwrap();
        write(t.path(), "a.txt", b"one");
        write(t.path(), "b/c.txt", b"two");
        let ctx = ScanContext::new(t.path());
        find_duplicates(&ctx).unwrap();
        assert_eq!(ctx.progress.load(Ordering::Relaxed), 2);
    }
}
