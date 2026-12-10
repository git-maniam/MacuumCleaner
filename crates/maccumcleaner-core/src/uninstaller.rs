//! Application list + leftover-file discovery on removal.
//! See docs/SPEC.md §5.4. Nothing here deletes anything.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use crate::fsutil::dir_size;
use crate::{ItemKind, ScanCategory, ScanContext, ScanError, ScanItem, ScanReport, Scanner};

/// Library subfolders (relative to the root) searched for leftovers.
const LEFTOVER_DIRS: &[&str] = &[
    "Library/Application Support",
    "Library/Caches",
    "Library/Preferences",
    "Library/Logs",
    "Library/Saved Application State",
    "Library/Containers",
    "Library/Application Scripts",
];

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    pub bundle_id: String,
    pub version: String,
    pub bundle_path: PathBuf,
    pub size_bytes: u64,
}

/// Enumerates apps under `<ctx.root>/Applications`, plus the system
/// `/Applications` when `ctx.root` is the real `$HOME`. See [`list_apps_in`].
pub fn list_apps(ctx: &ScanContext) -> Result<Vec<InstalledApp>, ScanError> {
    let mut dirs = vec![ctx.root.join("Applications")];
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if home.is_some_and(|h| !h.as_os_str().is_empty() && h == ctx.root) {
        dirs.push(PathBuf::from("/Applications"));
    }
    list_apps_in(&dirs, ctx)
}

/// Enumerates `*.app` bundles directly under each of `dirs`, skipping
/// skip-listed ones. Missing directories are ignored. Apps sharing a non-empty
/// bundle id are deduplicated (first directory wins).
pub fn list_apps_in(dirs: &[PathBuf], ctx: &ScanContext) -> Result<Vec<InstalledApp>, ScanError> {
    let mut apps: Vec<InstalledApp> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        let rd = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => return Err(ScanError::Io { path: dir.clone(), source }),
        };
        let mut paths: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "app") && p.is_dir())
            .filter(|p| !ctx.is_skipped(p))
            .collect();
        paths.sort();
        for p in paths {
            let app = read_app(&p);
            if app.bundle_id.is_empty() || seen.insert(app.bundle_id.clone()) {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    Ok(apps)
}

/// Convenience wrapper using the real home directory (`$HOME`).
pub fn list_installed_apps() -> Result<Vec<InstalledApp>, ScanError> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    list_apps(&ScanContext::new(home))
}

fn read_app(path: &Path) -> InstalledApp {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dict = plist::Value::from_file(path.join("Contents/Info.plist"))
        .ok()
        .and_then(|v| v.into_dictionary());
    let get = |k: &str| {
        dict.as_ref()
            .and_then(|d| d.get(k))
            .and_then(|v| v.as_string())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    InstalledApp {
        name: get("CFBundleDisplayName")
            .or_else(|| get("CFBundleName"))
            .unwrap_or(stem),
        bundle_id: get("CFBundleIdentifier").unwrap_or_default(),
        version: get("CFBundleShortVersionString")
            .or_else(|| get("CFBundleVersion"))
            .unwrap_or_default(),
        bundle_path: path.to_path_buf(),
        size_bytes: dir_size(path),
    }
}

/// Finds files likely left behind by `app`. Matching is a heuristic: bundle-id
/// matches are strong (`safe_to_remove = true`), name matches are weak
/// (`false`). The UI must confirm before removal.
pub fn find_leftovers(ctx: &ScanContext, app: &InstalledApp) -> Result<ScanReport, ScanError> {
    let start = Instant::now();
    let mut category = ScanCategory::empty("uninstaller.leftovers", format!("Leftovers of {}", app.name));
    let mut scanned = 0usize;
    let id = app.bundle_id.to_lowercase();
    let name = app.name.to_lowercase();

    for rel in LEFTOVER_DIRS {
        let dir = ctx.root.join(rel);
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            scanned += 1;
            let file_name = path.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            let stem = file_name.strip_suffix(".plist").unwrap_or(&file_name);
            let (strong, reason) = if !id.is_empty() && file_name.contains(&id) {
                (true, format!("Name contains bundle id {} (in {rel})", app.bundle_id))
            } else if !name.is_empty() && stem == name {
                (false, format!("Name matches app name \"{}\" (in {rel}); weak match, verify", app.name))
            } else {
                continue;
            };
            if ctx.is_skipped(&path) {
                continue;
            }
            let size = dir_size(&path);
            let modified_at = fs::metadata(&path)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            category.total_size_bytes += size;
            category.items.push(ScanItem {
                path,
                size_bytes: size,
                kind: ItemKind::Leftover,
                modified_at,
                reason,
                safe_to_remove: strong,
            });
        }
    }
    Ok(ScanReport { category, scanned_paths: scanned, duration: start.elapsed() })
}

/// Scanner wrapper around [`find_leftovers`] for one app.
pub struct LeftoverScanner {
    pub app: InstalledApp,
}

impl Scanner for LeftoverScanner {
    fn id(&self) -> &'static str {
        "uninstaller.leftovers"
    }

    fn scan(&self, ctx: &ScanContext) -> Result<ScanReport, ScanError> {
        find_leftovers(ctx, &self.app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_app(root: &Path, file: &str, plist_body: &str) -> PathBuf {
        let app = root.join("Applications").join(file);
        fs::create_dir_all(app.join("Contents")).unwrap();
        fs::write(app.join("Contents/Info.plist"), plist_body).unwrap();
        fs::write(app.join("Contents/blob"), vec![0u8; 100]).unwrap();
        app
    }

    fn info(pairs: &[(&str, &str)]) -> String {
        let body: String = pairs
            .iter()
            .map(|(k, v)| format!("<key>{k}</key><string>{v}</string>"))
            .collect();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict>{body}</dict></plist>"
        )
    }

    #[test]
    fn lists_apps_with_plist_data_and_skips() {
        let tmp = tempfile::tempdir().unwrap();
        make_app(tmp.path(), "Foo.app", &info(&[
            ("CFBundleName", "FooName"),
            ("CFBundleDisplayName", "Foo Display"),
            ("CFBundleIdentifier", "com.acme.foo"),
            ("CFBundleShortVersionString", "1.2.3"),
        ]));
        make_app(tmp.path(), "NoPlist.app", "garbage");
        let skipped = make_app(tmp.path(), "Skip.app", &info(&[("CFBundleName", "Skip")]));
        fs::write(tmp.path().join("Applications/readme.txt"), "x").unwrap();

        let mut ctx = ScanContext::new(tmp.path());
        ctx.skip_list.add(skipped).unwrap();
        let apps = list_apps(&ctx).unwrap();
        assert_eq!(apps.len(), 2);
        let foo = apps.iter().find(|a| a.bundle_id == "com.acme.foo").unwrap();
        assert_eq!(foo.name, "Foo Display");
        assert_eq!(foo.version, "1.2.3");
        assert!(foo.size_bytes >= 100);
        let np = apps.iter().find(|a| a.bundle_id.is_empty()).unwrap();
        assert_eq!(np.name, "NoPlist");
    }

    #[test]
    fn list_apps_in_merges_dirs_and_dedupes_by_bundle_id() {
        let tmp = tempfile::tempdir().unwrap();
        let sys = tempfile::tempdir().unwrap();
        make_app(tmp.path(), "Foo.app", &info(&[("CFBundleIdentifier", "com.acme.foo")]));
        make_app(sys.path(), "Foo.app", &info(&[("CFBundleIdentifier", "com.acme.foo")]));
        make_app(sys.path(), "Bar.app", &info(&[("CFBundleIdentifier", "com.acme.bar")]));
        let ctx = ScanContext::new(tmp.path());
        let dirs = [
            tmp.path().join("Applications"),
            sys.path().join("Applications"),
            tmp.path().join("nope"),
        ];
        let apps = list_apps_in(&dirs, &ctx).unwrap();
        assert_eq!(apps.len(), 2);
        let foo = apps.iter().find(|a| a.bundle_id == "com.acme.foo").unwrap();
        assert!(foo.bundle_path.starts_with(tmp.path()));
        assert!(apps.iter().any(|a| a.bundle_id == "com.acme.bar"));
    }

    #[test]
    fn missing_applications_dir_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(list_apps(&ScanContext::new(tmp.path())).unwrap().is_empty());
    }

    #[test]
    fn finds_strong_and_weak_leftovers() {
        let tmp = tempfile::tempdir().unwrap();
        let r = tmp.path();
        let app_path = make_app(r, "Foo.app", &info(&[
            ("CFBundleName", "Foo"),
            ("CFBundleIdentifier", "com.acme.foo"),
        ]));
        let lib = r.join("Library");
        fs::create_dir_all(lib.join("Caches/com.acme.foo")).unwrap();
        fs::write(lib.join("Caches/com.acme.foo/c.bin"), vec![0u8; 50]).unwrap();
        fs::create_dir_all(lib.join("Preferences")).unwrap();
        fs::write(lib.join("Preferences/com.acme.foo.plist"), "x").unwrap();
        fs::create_dir_all(lib.join("Application Support/Foo")).unwrap();
        fs::create_dir_all(lib.join("Containers/com.acme.foo")).unwrap();
        fs::create_dir_all(lib.join("Application Support/Other")).unwrap();

        let mut ctx = ScanContext::new(r);
        ctx.skip_list.add(lib.join("Containers/com.acme.foo")).unwrap();
        let app = list_apps(&ctx).unwrap().remove(0);
        assert_eq!(app.bundle_path, app_path);

        let report = LeftoverScanner { app }.scan(&ctx).unwrap();
        assert_eq!(report.category.id, "uninstaller.leftovers");
        let items = &report.category.items;
        assert_eq!(items.len(), 3, "{items:?}");
        assert!(items.iter().all(|i| i.kind == ItemKind::Leftover && !i.reason.is_empty()));
        let weak: Vec<_> = items.iter().filter(|i| !i.safe_to_remove).collect();
        assert_eq!(weak.len(), 1);
        assert!(weak[0].path.ends_with("Application Support/Foo"));
        assert!(report.category.total_size_bytes >= 51);
        // nothing deleted
        assert!(lib.join("Caches/com.acme.foo/c.bin").exists());
    }
}
