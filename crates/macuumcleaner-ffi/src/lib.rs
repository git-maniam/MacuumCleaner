//! C ABI over `macuumcleaner-core`. Every entry point returns a JSON string
//! (free with `mc_free_string`) and never unwinds across the boundary.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use macuumcleaner_core::browser_extensions::BrowserExtensionsScanner;
use macuumcleaner_core::cleanup::{
    CachesScanner, LogsScanner, TrashScanner, UnusedLanguagesScanner, UpdaterLeftoversScanner,
};
use macuumcleaner_core::duplicates::DuplicatesScanner;
use macuumcleaner_core::file_manager::BiggestFilesScanner;
use macuumcleaner_core::hidden_files::HiddenOrphansScanner;
use macuumcleaner_core::remover::FsRemover;
use macuumcleaner_core::skip_list::SkipList;
use macuumcleaner_core::{
    ItemKind, RemoveOptions, Remover, ScanContext, ScanItem, ScanReport, Scanner,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct ItemDto {
    path: String,
    size: u64,
    kind: &'static str,
    reason: String,
    safe_to_remove: bool,
    modified_at: u64,
}

#[derive(Serialize)]
struct ReportDto {
    id: &'static str,
    title: String,
    items: Vec<ItemDto>,
    total_size: u64,
    scanned_paths: usize,
    duration_ms: u64,
}

#[derive(Serialize)]
struct BreakdownDto {
    name: String,
    bytes: u64,
}

#[derive(Serialize)]
struct OverviewDto {
    total_bytes: u64,
    used_bytes: u64,
    free_bytes: u64,
    reclaimable_estimate_bytes: u64,
    category_breakdown: Vec<BreakdownDto>,
}

#[derive(Serialize)]
struct RemoveDto {
    removed: Vec<String>,
    skipped: Vec<String>,
    freed_bytes: u64,
}

#[derive(Deserialize)]
struct InItem {
    path: String,
}

fn kind_str(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Cache => "cache",
        ItemKind::Log => "log",
        ItemKind::TrashItem => "trash_item",
        ItemKind::Leftover => "leftover",
        ItemKind::Duplicate => "duplicate",
        ItemKind::HiddenOrphan => "hidden_orphan",
        ItemKind::LargeFile => "large_file",
        ItemKind::LanguagePack => "language_pack",
        ItemKind::BrowserExtension => "browser_extension",
        ItemKind::LoginItem => "login_item",
    }
}

fn report_dto(r: ScanReport) -> ReportDto {
    ReportDto {
        id: r.category.id,
        title: r.category.title,
        total_size: r.category.total_size_bytes,
        scanned_paths: r.scanned_paths,
        duration_ms: r.duration.as_millis() as u64,
        items: r
            .category
            .items
            .into_iter()
            .map(|i| ItemDto {
                path: i.path.to_string_lossy().into_owned(),
                size: i.size_bytes,
                kind: kind_str(i.kind),
                reason: i.reason,
                safe_to_remove: i.safe_to_remove,
                modified_at: i
                    .modified_at
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
            })
            .collect(),
    }
}

fn scanner_for(id: &str) -> Option<Box<dyn Scanner>> {
    Some(match id {
        "cleanup.caches" => Box::new(CachesScanner),
        "cleanup.logs" => Box::new(LogsScanner),
        "cleanup.trash" => Box::new(TrashScanner),
        "cleanup.updater_leftovers" => Box::new(UpdaterLeftoversScanner),
        "cleanup.unused_languages" => Box::new(UnusedLanguagesScanner),
        "duplicates" => Box::new(DuplicatesScanner),
        "hidden_files" => Box::new(HiddenOrphansScanner),
        "file_manager.biggest_files" => Box::new(BiggestFilesScanner::default()),
        "browser_extensions" => Box::new(BrowserExtensionsScanner),
        _ => return None,
    })
}

fn err_json(msg: impl std::fmt::Display) -> String {
    serde_json::json!({ "error": msg.to_string() }).to_string()
}

fn to_json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_else(err_json)
}

/// # Safety
/// `p` must be null or a valid NUL-terminated string.
unsafe fn arg<'a>(p: *const c_char, name: &str) -> Result<&'a str, String> {
    if p.is_null() {
        return Err(format!("{name} is null"));
    }
    CStr::from_ptr(p)
        .to_str()
        .map_err(|_| format!("{name} is not valid UTF-8"))
}

fn into_c(s: String) -> *mut c_char {
    CString::new(s.replace('\0', "\u{FFFD}"))
        .unwrap_or_default()
        .into_raw()
}

fn guard(f: impl FnOnce() -> Result<String, String>) -> *mut c_char {
    let s = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => err_json(e),
        Err(_) => err_json("internal panic"),
    };
    into_c(s)
}

/// Accept only absolute, `..`-free paths that resolve (after canonicalizing the
/// parent, so symlinked directories can't escape) to a strict descendant of
/// `canon_root`. Returns the path with its parent canonicalized.
fn validate_path(canon_root: &std::path::Path, raw: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    let p = PathBuf::from(raw);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err(format!("rejected path (must be absolute, no . or ..): {raw}"));
    }
    let name = p.file_name().ok_or_else(|| format!("rejected path: {raw}"))?;
    let parent = p.parent().ok_or_else(|| format!("rejected path: {raw}"))?;
    let resolved = std::fs::canonicalize(parent)
        .map_err(|e| format!("rejected path {raw}: {e}"))?
        .join(name);
    if resolved == canon_root || !resolved.starts_with(canon_root) {
        return Err(format!("rejected path outside root: {raw}"));
    }
    Ok(resolved)
}

fn context(root: &str) -> ScanContext {
    let mut ctx = ScanContext::new(root);
    if let Ok(sl) = SkipList::load(&SkipList::default_path(ctx.root.as_path())) {
        ctx.skip_list = sl;
    }
    ctx
}

/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_scan(scanner_id: *const c_char, root: *const c_char) -> *mut c_char {
    guard(|| {
        let id = arg(scanner_id, "scanner_id")?;
        let root = arg(root, "root")?;
        let scanner = scanner_for(id).ok_or_else(|| format!("unknown scanner id: {id}"))?;
        let report = scanner.scan(&context(root)).map_err(|e| e.to_string())?;
        Ok(to_json(&report_dto(report)))
    })
}

/// # Safety
/// `root` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn mc_overview(root: *const c_char) -> *mut c_char {
    guard(|| {
        let root = arg(root, "root")?;
        let o = macuumcleaner_core::overview::get_overview(&context(root))
            .map_err(|e| e.to_string())?;
        Ok(to_json(&OverviewDto {
            total_bytes: o.total_bytes,
            used_bytes: o.used_bytes,
            free_bytes: o.free_bytes,
            reclaimable_estimate_bytes: o.reclaimable_estimate_bytes,
            category_breakdown: o
                .category_breakdown
                .into_iter()
                .map(|(name, bytes)| BreakdownDto { name, bytes })
                .collect(),
        }))
    })
}

/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_remove(
    items_json: *const c_char,
    root: *const c_char,
    move_to_trash: bool,
) -> *mut c_char {
    guard(|| {
        let json = arg(items_json, "items_json")?;
        let root = arg(root, "root")?;
        let parsed: Vec<InItem> =
            serde_json::from_str(json).map_err(|e| format!("invalid items_json: {e}"))?;
        let ctx = context(root);
        let canon_root = std::fs::canonicalize(&ctx.root)
            .map_err(|e| format!("invalid root: {e}"))?;
        let mut paths = Vec::with_capacity(parsed.len());
        for i in parsed {
            paths.push(validate_path(&canon_root, &i.path)?);
        }
        let items: Vec<ScanItem> = paths
            .into_iter()
            .map(|path| ScanItem {
                path,
                size_bytes: 0,
                kind: ItemKind::Leftover,
                modified_at: UNIX_EPOCH,
                reason: String::new(),
                safe_to_remove: false,
            })
            .collect();
        // Skip-list entries may be non-canonical (e.g. /var vs /private/var);
        // check both forms so canonicalized item paths can't bypass them.
        let mut skip = ctx.skip_list.clone();
        for p in ctx.skip_list.paths() {
            if let Ok(c) = std::fs::canonicalize(p) {
                let _ = skip.add(c);
            }
        }
        let remover = FsRemover::new(skip, canon_root.join(".Trash"));
        let rep = remover
            .remove(&items, &RemoveOptions { move_to_trash })
            .map_err(|e| e.to_string())?;
        let s = |v: Vec<PathBuf>| v.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
        Ok(to_json(&RemoveDto {
            removed: s(rep.removed),
            skipped: s(rep.skipped),
            freed_bytes: rep.freed_bytes,
        }))
    })
}

/// # Safety
/// `s` must be null or a pointer previously returned by this library.
#[no_mangle]
pub unsafe extern "C" fn mc_free_string(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::ptr::null;

    fn c(s: &str) -> CString {
        CString::new(s).unwrap()
    }

    fn take(p: *mut c_char) -> Value {
        let v = serde_json::from_str(unsafe { CStr::from_ptr(p) }.to_str().unwrap()).unwrap();
        unsafe { mc_free_string(p) };
        v
    }

    #[test]
    fn scan_caches_in_tempdir() {
        let td = tempfile::tempdir().unwrap();
        let cache = td.path().join("Library/Caches/com.example.app");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("blob"), vec![0u8; 1000]).unwrap();
        let v = take(unsafe { mc_scan(c("cleanup.caches").as_ptr(), c(td.path().to_str().unwrap()).as_ptr()) });
        assert!(v.get("error").is_none(), "{v}");
        assert!(!v["items"].as_array().unwrap().is_empty());
        assert!(v["total_size"].as_u64().unwrap() >= 1000);
    }

    #[test]
    fn all_scanner_ids_resolve() {
        let td = tempfile::tempdir().unwrap();
        let root = c(td.path().to_str().unwrap());
        for id in [
            "cleanup.caches", "cleanup.logs", "cleanup.trash", "cleanup.updater_leftovers",
            "cleanup.unused_languages", "duplicates", "hidden_files",
            "file_manager.biggest_files", "browser_extensions",
        ] {
            let v = take(unsafe { mc_scan(c(id).as_ptr(), root.as_ptr()) });
            assert!(v.get("error").is_none(), "{id}: {v}");
        }
    }

    #[test]
    fn bad_input_gives_error_json() {
        let root = c("/tmp");
        assert!(take(unsafe { mc_scan(null(), root.as_ptr()) })["error"].is_string());
        assert!(take(unsafe { mc_scan(root.as_ptr(), null()) })["error"].is_string());
        assert!(take(unsafe { mc_scan(c("nope").as_ptr(), root.as_ptr()) })["error"].is_string());
        let bad = CString::new(vec![0xffu8, 0xfe]).unwrap();
        assert!(take(unsafe { mc_scan(bad.as_ptr(), root.as_ptr()) })["error"].is_string());
        assert!(take(unsafe { mc_overview(null()) })["error"].is_string());
        assert!(take(unsafe { mc_remove(c("not json").as_ptr(), root.as_ptr(), true) })["error"].is_string());
        assert!(take(unsafe { mc_remove(null(), root.as_ptr(), true) })["error"].is_string());
        unsafe { mc_free_string(std::ptr::null_mut()) };
    }

    #[test]
    fn overview_works() {
        let td = tempfile::tempdir().unwrap();
        let v = take(unsafe { mc_overview(c(td.path().to_str().unwrap()).as_ptr()) });
        assert!(v["total_bytes"].as_u64().unwrap() > 0, "{v}");
    }

    #[test]
    fn remove_trash_and_skip_list() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path();
        let a = root.join("a.txt");
        let keep = root.join("keep.txt");
        std::fs::write(&a, "hello").unwrap();
        std::fs::write(&keep, "keep").unwrap();
        let mut sl = SkipList::default();
        sl.add(&keep).unwrap();
        sl.save(&SkipList::default_path(root)).unwrap();
        let rc = c(root.to_str().unwrap());

        let bad = serde_json::json!([{ "path": a }, { "path": keep }]).to_string();
        let v = take(unsafe { mc_remove(c(&bad).as_ptr(), rc.as_ptr(), false) });
        assert!(v["error"].is_string(), "{v}");
        assert!(a.exists() && keep.exists());

        let ok = serde_json::json!([{ "path": a }]).to_string();
        let v = take(unsafe { mc_remove(c(&ok).as_ptr(), rc.as_ptr(), true) });
        assert_eq!(v["removed"].as_array().unwrap().len(), 1, "{v}");
        assert!(!a.exists());
        assert!(root.join(".Trash/a.txt").exists());
    }

    #[test]
    fn remove_rejects_unsafe_paths() {
        let td = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = td.path();
        let victim = outside.path().join("victim.txt");
        std::fs::write(&victim, "x").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        let rc = c(root.to_str().unwrap());
        for bad in [
            victim.to_string_lossy().into_owned(),
            link.join("victim.txt").to_string_lossy().into_owned(),
            format!("{}/../x", root.display()),
            "relative.txt".to_string(),
            root.to_string_lossy().into_owned(),
        ] {
            let j = serde_json::json!([{ "path": bad }]).to_string();
            let v = take(unsafe { mc_remove(c(&j).as_ptr(), rc.as_ptr(), false) });
            assert!(v["error"].is_string(), "{bad}: {v}");
        }
        assert!(victim.exists());
    }
}
