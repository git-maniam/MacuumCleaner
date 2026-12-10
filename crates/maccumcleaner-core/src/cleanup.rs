//! Junk cleanup: caches, logs, trash, updater leftovers, unused language
//! files. See docs/SPEC.md §5.2.
//!
//! Each sub-scanner below is independent so the UI/settings can toggle them
//! separately. Scanners only read; nothing here deletes. Missing directories
//! produce an empty report and unreadable entries are skipped.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::fsutil::dir_size;
use crate::{ItemKind, ScanCategory, ScanContext, ScanError, ScanItem, ScanReport, Scanner};

/// Installers in Downloads newer than this are not considered leftovers.
const STALE_INSTALLER_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

pub struct CachesScanner;
pub struct LogsScanner;
pub struct TrashScanner;
pub struct UpdaterLeftoversScanner;
pub struct UnusedLanguagesScanner;

/// Accumulates items for one scan and tracks timing / visited path count.
struct Collector<'a> {
    ctx: &'a ScanContext,
    id: &'static str,
    title: &'static str,
    start: Instant,
    items: Vec<ScanItem>,
    scanned: usize,
}

impl<'a> Collector<'a> {
    fn new(ctx: &'a ScanContext, id: &'static str, title: &'static str) -> Self {
        Self {
            ctx,
            id,
            title,
            start: Instant::now(),
            items: Vec::new(),
            scanned: 0,
        }
    }

    /// Add `path` as an item unless it is skip-listed or a symlink/unreadable.
    fn add(&mut self, path: &Path, kind: ItemKind, reason: String, safe: bool) {
        self.scanned += 1;
        if self.ctx.is_skipped(path) {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        self.items.push(ScanItem {
            path: path.to_path_buf(),
            size_bytes: dir_size(path),
            kind,
            modified_at: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            reason,
            safe_to_remove: safe,
        });
    }

    fn finish(mut self) -> Result<ScanReport, ScanError> {
        self.items.sort_by(|a, b| a.path.cmp(&b.path));
        let total = self.items.iter().map(|i| i.size_bytes).sum();
        Ok(ScanReport {
            category: ScanCategory {
                id: self.id,
                title: self.title.to_string(),
                items: self.items,
                total_size_bytes: total,
            },
            scanned_paths: self.scanned,
            duration: self.start.elapsed(),
        })
    }
}

/// Sorted child paths of `dir`; empty if missing/unreadable.
fn children(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    v.sort();
    v
}

fn is_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Scanner for CachesScanner {
    fn id(&self) -> &'static str {
        "cleanup.caches"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let mut c = Collector::new(ctx, self.id(), "Caches");
        for p in children(&ctx.root.join("Library/Caches")) {
            let reason = format!("Cache data for {}; apps rebuild it as needed", name_of(&p));
            c.add(&p, ItemKind::Cache, reason, true);
        }
        for app in children(&ctx.root.join("Library/Application Support")) {
            if !is_dir(&app) {
                continue;
            }
            for p in children(&app) {
                if name_of(&p).starts_with("Cache") && is_dir(&p) {
                    let reason = format!("Cache folder inside {} support data", name_of(&app));
                    c.add(&p, ItemKind::Cache, reason, true);
                }
            }
        }
        c.finish()
    }
}

impl Scanner for LogsScanner {
    fn id(&self) -> &'static str {
        "cleanup.logs"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let mut c = Collector::new(ctx, self.id(), "Logs");
        for p in children(&ctx.root.join("Library/Logs")) {
            let reason = format!("Log files from {}", name_of(&p));
            c.add(&p, ItemKind::Log, reason, true);
        }
        c.finish()
    }
}

impl Scanner for TrashScanner {
    fn id(&self) -> &'static str {
        "cleanup.trash"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let mut c = Collector::new(ctx, self.id(), "Trash");
        for p in children(&ctx.root.join(".Trash")) {
            let name = name_of(&p);
            if name == ".DS_Store" {
                continue;
            }
            c.add(&p, ItemKind::TrashItem, format!("{name} is already in the Trash"), true);
        }
        c.finish()
    }
}

impl Scanner for UpdaterLeftoversScanner {
    fn id(&self) -> &'static str {
        "cleanup.updater_leftovers"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let mut c = Collector::new(ctx, self.id(), "Updater leftovers");
        for app in children(&ctx.root.join("Library/Caches")) {
            if !is_dir(&app) {
                continue;
            }
            for p in children(&app) {
                if name_of(&p).to_lowercase().contains("updater") {
                    let reason = format!("Downloaded update data left by {}", name_of(&app));
                    c.add(&p, ItemKind::Leftover, reason, true);
                }
            }
        }
        let now = SystemTime::now();
        for p in children(&ctx.root.join("Downloads")) {
            let lower = name_of(&p).to_lowercase();
            if !(lower.ends_with(".dmg") || lower.ends_with(".pkg")) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let old = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age >= STALE_INSTALLER_AGE);
            if old {
                let reason = format!(
                    "Installer {} has been in Downloads for over 30 days; review before removing",
                    name_of(&p)
                );
                c.add(&p, ItemKind::Leftover, reason, false);
            }
        }
        c.finish()
    }
}

impl Scanner for UnusedLanguagesScanner {
    fn id(&self) -> &'static str {
        "cleanup.unused_languages"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        let mut c = Collector::new(ctx, self.id(), "Unused languages");
        for app in children(&ctx.root.join("Applications")) {
            if app.extension().is_none_or(|e| e != "app") || !is_dir(&app) {
                continue;
            }
            let res = app.join("Contents/Resources");
            for p in children(&res) {
                let name = name_of(&p);
                let Some(lang) = name.strip_suffix(".lproj") else {
                    continue;
                };
                if matches!(lang, "en" | "Base" | "English") || !is_dir(&p) {
                    continue;
                }
                let reason = format!("{lang} language files in {}", name_of(&app));
                c.add(&p, ItemKind::LanguagePack, reason, false);
            }
        }
        c.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::io::Write;
    use tempfile::TempDir;

    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::create(path).unwrap().write_all(&vec![0u8; bytes]).unwrap();
    }

    fn age(path: &Path, days: u64) {
        let t = SystemTime::now() - Duration::from_secs(days * 86_400);
        File::options().write(true).open(path).unwrap().set_modified(t).unwrap();
    }

    fn paths(r: &ScanReport) -> Vec<PathBuf> {
        r.category.items.iter().map(|i| i.path.clone()).collect()
    }

    #[test]
    fn all_scanners_empty_on_missing_dirs() {
        let t = TempDir::new().unwrap();
        let ctx = ScanContext::new(t.path());
        let scanners: [&dyn Scanner; 5] = [
            &CachesScanner,
            &LogsScanner,
            &TrashScanner,
            &UpdaterLeftoversScanner,
            &UnusedLanguagesScanner,
        ];
        for s in scanners {
            let r = s.scan(&ctx).unwrap();
            assert!(r.category.items.is_empty(), "{}", s.id());
            assert_eq!(r.category.total_size_bytes, 0);
            assert_eq!(r.category.id, s.id());
        }
    }

    #[test]
    fn caches_lists_top_level_and_app_support_cache_dirs() {
        let t = TempDir::new().unwrap();
        let r = t.path();
        write(&r.join("Library/Caches/com.a/x.bin"), 100);
        write(&r.join("Library/Caches/com.a/sub/y.bin"), 50);
        write(&r.join("Library/Caches/loose.tmp"), 7);
        write(&r.join("Library/Application Support/Foo/Cache/c.bin"), 20);
        write(&r.join("Library/Application Support/Foo/Caches2/c.bin"), 5);
        write(&r.join("Library/Application Support/Foo/data.db"), 999);
        write(&r.join("Library/Application Support/Foo/CacheFile"), 3); // file, not dir
        let rep = CachesScanner.scan(&ScanContext::new(r)).unwrap();
        assert_eq!(rep.category.items.len(), 4);
        assert_eq!(rep.category.total_size_bytes, 150 + 7 + 20 + 5);
        assert!(rep.category.items.iter().all(|i| i.kind == ItemKind::Cache && i.safe_to_remove));
        assert!(rep.category.items.iter().all(|i| !i.reason.is_empty()));
        assert!(rep.scanned_paths >= 4);
        assert!(!paths(&rep).contains(&r.join("Library/Application Support/Foo/data.db")));
    }

    #[test]
    fn skip_list_is_respected() {
        let t = TempDir::new().unwrap();
        let r = t.path();
        write(&r.join("Library/Caches/keep/a"), 10);
        write(&r.join("Library/Caches/drop/a"), 10);
        let mut ctx = ScanContext::new(r);
        ctx.skip_list.add(r.join("Library/Caches/keep")).unwrap();
        let rep = CachesScanner.scan(&ctx).unwrap();
        assert_eq!(paths(&rep), vec![r.join("Library/Caches/drop")]);
    }

    #[test]
    fn logs_scanner() {
        let t = TempDir::new().unwrap();
        let r = t.path();
        write(&r.join("Library/Logs/app.log"), 11);
        write(&r.join("Library/Logs/DiagnosticReports/a.ips"), 4);
        let rep = LogsScanner.scan(&ScanContext::new(r)).unwrap();
        assert_eq!(rep.category.items.len(), 2);
        assert_eq!(rep.category.total_size_bytes, 15);
        assert!(rep.category.items.iter().all(|i| i.kind == ItemKind::Log));
    }

    #[test]
    fn trash_scanner_ignores_ds_store() {
        let t = TempDir::new().unwrap();
        let r = t.path();
        write(&r.join(".Trash/old.txt"), 9);
        write(&r.join(".Trash/folder/f"), 1);
        write(&r.join(".Trash/.DS_Store"), 100);
        let rep = TrashScanner.scan(&ScanContext::new(r)).unwrap();
        assert_eq!(rep.category.items.len(), 2);
        assert_eq!(rep.category.total_size_bytes, 10);
        assert!(rep.category.items.iter().all(|i| i.kind == ItemKind::TrashItem));
    }

    #[test]
    fn updater_leftovers() {
        let t = TempDir::new().unwrap();
        let r = t.path();
        write(&r.join("Library/Caches/com.app/org.app.ShipItUpdater/z"), 30);
        write(&r.join("Library/Caches/com.app/other/z"), 30);
        write(&r.join("Downloads/old.dmg"), 40);
        write(&r.join("Downloads/OLD2.PKG"), 41);
        write(&r.join("Downloads/new.dmg"), 42);
        write(&r.join("Downloads/doc.pdf"), 43);
        age(&r.join("Downloads/old.dmg"), 45);
        age(&r.join("Downloads/OLD2.PKG"), 31);
        age(&r.join("Downloads/doc.pdf"), 90);
        let rep = UpdaterLeftoversScanner.scan(&ScanContext::new(r)).unwrap();
        let p = paths(&rep);
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p.contains(&r.join("Library/Caches/com.app/org.app.ShipItUpdater")));
        assert!(p.contains(&r.join("Downloads/old.dmg")));
        assert!(p.contains(&r.join("Downloads/OLD2.PKG")));
        for i in &rep.category.items {
            assert_eq!(i.kind, ItemKind::Leftover);
            assert_eq!(i.safe_to_remove, i.path.starts_with(r.join("Library")));
        }
        assert_eq!(rep.category.total_size_bytes, 30 + 40 + 41);
    }

    #[test]
    fn unused_languages() {
        let t = TempDir::new().unwrap();
        let r = t.path();
        let res = r.join("Applications/Foo.app/Contents/Resources");
        for l in ["en", "Base", "English", "fr", "de"] {
            write(&res.join(format!("{l}.lproj/Localizable.strings")), 10);
        }
        write(&res.join("icon.icns"), 500);
        write(&r.join("Applications/NotAnApp/Contents/Resources/fr.lproj/x"), 10);
        let rep = UnusedLanguagesScanner.scan(&ScanContext::new(r)).unwrap();
        assert_eq!(rep.category.items.len(), 2);
        assert_eq!(rep.category.total_size_bytes, 20);
        for i in &rep.category.items {
            assert_eq!(i.kind, ItemKind::LanguagePack);
            assert!(!i.safe_to_remove);
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_listed() {
        let t = TempDir::new().unwrap();
        let r = t.path();
        write(&r.join("target/big"), 1000);
        fs::create_dir_all(r.join("Library/Caches")).unwrap();
        std::os::unix::fs::symlink(r.join("target"), r.join("Library/Caches/link")).unwrap();
        let rep = CachesScanner.scan(&ScanContext::new(r)).unwrap();
        assert!(rep.category.items.is_empty());
    }
}
