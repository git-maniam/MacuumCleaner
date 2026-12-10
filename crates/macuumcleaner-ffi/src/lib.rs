//! C ABI over `macuumcleaner-core`. Every entry point returns a JSON string
//! (free with `mc_free_string`) and never unwinds across the boundary.

use std::ffi::{CStr, CString};
use std::collections::HashMap;
use std::os::raw::c_char;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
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
use macuumcleaner_core::permissions::{self, PermissionStatus};
use macuumcleaner_core::remover::FsRemover;
use macuumcleaner_core::uninstaller;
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
        remove_validated(paths, &ctx, &canon_root, move_to_trash)
    })
}

fn remove_validated(
    paths: Vec<PathBuf>,
    ctx: &ScanContext,
    canon_root: &std::path::Path,
    move_to_trash: bool,
) -> Result<String, String> {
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
}

/// Accept only an existing, non-symlink `*.app` directory sitting directly in
/// `<root>/Applications` or `/Applications`. Returns the canonical path.
fn validate_bundle(
    canon_root: &std::path::Path,
    raw: &str,
    system_apps: &std::path::Path,
) -> Result<PathBuf, String> {
    use std::path::Component;
    let p = PathBuf::from(raw);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err(format!("rejected bundle path: {raw}"));
    }
    let name = p.file_name().ok_or_else(|| format!("rejected bundle path: {raw}"))?;
    if !p.extension().is_some_and(|e| e == "app") {
        return Err(format!("not an .app bundle: {raw}"));
    }
    let meta = std::fs::symlink_metadata(&p).map_err(|e| format!("rejected bundle {raw}: {e}"))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("bundle is not a plain directory: {raw}"));
    }
    let canon = std::fs::canonicalize(&p).map_err(|e| format!("rejected bundle {raw}: {e}"))?;
    if canon.file_name() != Some(name) {
        return Err(format!("rejected bundle path: {raw}"));
    }
    let parent = canon.parent().ok_or_else(|| format!("rejected bundle path: {raw}"))?;
    let allowed = [canon_root.join("Applications"), system_apps.to_path_buf()];
    let ok = allowed
        .iter()
        .filter_map(|d| std::fs::canonicalize(d).ok())
        .any(|d| d == parent);
    if !ok {
        return Err(format!("bundle is not directly inside an Applications folder: {raw}"));
    }
    Ok(canon)
}

fn remove_app_impl(
    bundle_path: &str,
    leftovers_json: &str,
    root: &str,
    move_to_trash: bool,
    system_apps: &std::path::Path,
) -> Result<String, String> {
    let parsed: Vec<InItem> =
        serde_json::from_str(leftovers_json).map_err(|e| format!("invalid leftovers_json: {e}"))?;
    let ctx = context(root);
    let canon_root = std::fs::canonicalize(&ctx.root).map_err(|e| format!("invalid root: {e}"))?;
    let bundle = validate_bundle(&canon_root, bundle_path, system_apps)?;
    let mut paths = vec![bundle];
    for i in parsed {
        paths.push(validate_path(&canon_root, &i.path)?);
    }
    remove_validated(paths, &ctx, &canon_root, move_to_trash)
}

/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_remove_app(
    bundle_path: *const c_char,
    leftovers_json: *const c_char,
    root: *const c_char,
    move_to_trash: bool,
) -> *mut c_char {
    guard(|| {
        remove_app_impl(
            arg(bundle_path, "bundle_path")?,
            arg(leftovers_json, "leftovers_json")?,
            arg(root, "root")?,
            move_to_trash,
            std::path::Path::new("/Applications"),
        )
    })
}

/// # Safety
/// No pointer arguments.
#[no_mangle]
pub unsafe extern "C" fn mc_fda_status() -> *mut c_char {
    guard(|| {
        let info = permissions::ensure_full_disk_access();
        let status = match info.status {
            PermissionStatus::Granted => "granted",
            PermissionStatus::Denied => "denied",
            PermissionStatus::Unknown => "unknown",
        };
        Ok(serde_json::json!({
            "status": status,
            "explanation": info.explanation,
            "hint": permissions::FULL_DISK_ACCESS_DENIED_HINT,
        })
        .to_string())
    })
}

/// # Safety
/// `root` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn mc_list_apps(root: *const c_char) -> *mut c_char {
    guard(|| {
        let root = arg(root, "root")?;
        let apps = uninstaller::list_apps(&context(root)).map_err(|e| e.to_string())?;
        let apps: Vec<_> = apps
            .into_iter()
            .map(|a| {
                serde_json::json!({
                    "name": a.name,
                    "bundle_id": a.bundle_id,
                    "version": a.version,
                    "bundle_path": a.bundle_path.to_string_lossy(),
                    "size": a.size_bytes,
                })
            })
            .collect();
        Ok(serde_json::json!({ "apps": apps }).to_string())
    })
}

/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_leftovers(bundle_path: *const c_char, root: *const c_char) -> *mut c_char {
    guard(|| {
        let bundle = arg(bundle_path, "bundle_path")?;
        let root = arg(root, "root")?;
        let ctx = context(root);
        let app = uninstaller::list_apps(&ctx)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|a| a.bundle_path.to_string_lossy() == bundle)
            .ok_or_else(|| format!("app not found: {bundle}"))?;
        let report = uninstaller::find_leftovers(&ctx, &app).map_err(|e| e.to_string())?;
        Ok(to_json(&report_dto(report)))
    })
}

enum JobState {
    Running,
    Done(String),
    Cancelled,
    Failed(String),
}

struct Job {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU64>,
    state: Arc<Mutex<JobState>>,
}

static JOBS: OnceLock<Mutex<HashMap<u64, Job>>> = OnceLock::new();
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

fn jobs() -> MutexGuard<'static, HashMap<u64, Job>> {
    JOBS.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn lock_state(s: &Mutex<JobState>) -> MutexGuard<'_, JobState> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_scan_start(scanner_id: *const c_char, root: *const c_char) -> *mut c_char {
    guard(|| {
        let id = arg(scanner_id, "scanner_id")?.to_string();
        let root = arg(root, "root")?.to_string();
        if scanner_for(&id).is_none() {
            return Err(format!("unknown scanner id: {id}"));
        }
        let ctx = context(&root);
        let state = Arc::new(Mutex::new(JobState::Running));
        let job = Job {
            cancel: ctx.cancel.clone(),
            progress: ctx.progress.clone(),
            state: state.clone(),
        };
        std::thread::Builder::new()
            .name("mc-scan".into())
            .spawn(move || {
                let res = catch_unwind(AssertUnwindSafe(|| {
                    let scanner = scanner_for(&id).ok_or_else(|| "unknown scanner".to_string())?;
                    scanner.scan(&ctx)
                        .map_err(|e| match e {
                            macuumcleaner_core::ScanError::Cancelled => None,
                            other => Some(other.to_string()),
                        })
                        .map_err(|e| e.unwrap_or_default())
                }));
                let new = match res {
                    Ok(Ok(report)) => JobState::Done(to_json(&report_dto(report))),
                    Ok(Err(m)) if m.is_empty() => JobState::Cancelled,
                    Ok(Err(m)) => JobState::Failed(m),
                    Err(_) => JobState::Failed("internal panic".into()),
                };
                *lock_state(&state) = new;
            })
            .map_err(|e| format!("could not start scan: {e}"))?;
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        jobs().insert(handle, job);
        Ok(serde_json::json!({ "handle": handle }).to_string())
    })
}

/// # Safety
/// No pointer arguments.
#[no_mangle]
pub unsafe extern "C" fn mc_scan_status(handle: u64) -> *mut c_char {
    guard(|| {
        let reg = jobs();
        let job = reg.get(&handle).ok_or_else(|| format!("unknown handle: {handle}"))?;
        let scanned = job.progress.load(Ordering::Relaxed);
        let st = lock_state(&job.state);
        Ok(match &*st {
            JobState::Running => serde_json::json!({"state":"running","scanned":scanned}),
            JobState::Done(_) => serde_json::json!({"state":"done","scanned":scanned}),
            JobState::Cancelled => serde_json::json!({"state":"cancelled","scanned":scanned}),
            JobState::Failed(e) => serde_json::json!({"state":"error","scanned":scanned,"error":e}),
        }
        .to_string())
    })
}

/// # Safety
/// No pointer arguments.
#[no_mangle]
pub unsafe extern "C" fn mc_scan_result(handle: u64) -> *mut c_char {
    guard(|| {
        let mut reg = jobs();
        let job = reg.get(&handle).ok_or_else(|| format!("unknown handle: {handle}"))?;
        let outcome = {
            let mut st = lock_state(&job.state);
            match &mut *st {
                JobState::Running => return Err("scan still running".to_string()),
                JobState::Done(json) => Ok(std::mem::take(json)),
                JobState::Cancelled => Err("scan cancelled".to_string()),
                JobState::Failed(e) => Err(e.clone()),
            }
        };
        reg.remove(&handle);
        outcome
    })
}

/// # Safety
/// No pointer arguments.
#[no_mangle]
pub unsafe extern "C" fn mc_scan_cancel(handle: u64) -> *mut c_char {
    guard(|| {
        let job = jobs()
            .remove(&handle)
            .ok_or_else(|| format!("unknown handle: {handle}"))?;
        job.cancel.store(true, Ordering::Relaxed);
        Ok(serde_json::json!({ "ok": true }).to_string())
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

    fn wait_done(h: u64) -> Value {
        for _ in 0..500 {
            let v = take(unsafe { mc_scan_status(h) });
            if v["state"] != "running" {
                return v;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("scan did not finish");
    }

    #[test]
    fn async_scan_roundtrip() {
        let td = tempfile::tempdir().unwrap();
        let cache = td.path().join("Library/Caches/com.example.app");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("blob"), vec![0u8; 1000]).unwrap();
        let root = c(td.path().to_str().unwrap());
        let v = take(unsafe { mc_scan_start(c("cleanup.caches").as_ptr(), root.as_ptr()) });
        let h = v["handle"].as_u64().unwrap();
        assert_eq!(wait_done(h)["state"], "done");
        let r = take(unsafe { mc_scan_result(h) });
        assert!(r["total_size"].as_u64().unwrap() >= 1000, "{r}");
        // job removed after result
        assert!(take(unsafe { mc_scan_status(h) })["error"].is_string());
        assert!(take(unsafe { mc_scan_result(h) })["error"].is_string());
        assert!(take(unsafe { mc_scan_cancel(h) })["error"].is_string());
        assert!(take(unsafe { mc_scan_start(c("nope").as_ptr(), root.as_ptr()) })["error"].is_string());
    }

    #[test]
    fn async_scan_cancel_cleans_up() {
        let td = tempfile::tempdir().unwrap();
        let root = c(td.path().to_str().unwrap());
        let v = take(unsafe { mc_scan_start(c("duplicates").as_ptr(), root.as_ptr()) });
        let h = v["handle"].as_u64().unwrap();
        assert_eq!(take(unsafe { mc_scan_cancel(h) })["ok"], true);
        assert!(take(unsafe { mc_scan_status(h) })["error"].is_string());
    }

    #[test]
    fn fda_status_shape() {
        let v = take(unsafe { mc_fda_status() });
        assert!(["granted", "denied", "unknown"].contains(&v["status"].as_str().unwrap()));
        assert!(v["explanation"].is_string() && v["hint"].is_string());
    }

    #[test]
    fn list_apps_and_leftovers() {
        let td = tempfile::tempdir().unwrap();
        let app = td.path().join("Applications/Foo.app/Contents");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.example.foo</string>
<key>CFBundleName</key><string>Foo</string>
<key>CFBundleShortVersionString</key><string>1.2</string></dict></plist>"#,
        )
        .unwrap();
        let pref = td.path().join("Library/Caches/com.example.foo");
        std::fs::create_dir_all(&pref).unwrap();
        std::fs::write(pref.join("x"), "data").unwrap();
        let root = c(td.path().to_str().unwrap());
        let v = take(unsafe { mc_list_apps(root.as_ptr()) });
        let apps = v["apps"].as_array().unwrap();
        assert_eq!(apps.len(), 1, "{v}");
        for k in ["name", "bundle_id", "version", "bundle_path", "size"] {
            assert!(apps[0].get(k).is_some(), "{k}");
        }
        let bp = apps[0]["bundle_path"].as_str().unwrap();
        let r = take(unsafe { mc_leftovers(c(bp).as_ptr(), root.as_ptr()) });
        assert!(r.get("error").is_none(), "{r}");
        assert!(r["items"].is_array());
        assert!(take(unsafe { mc_leftovers(c("/nope/X.app").as_ptr(), root.as_ptr()) })["error"].is_string());
    }

    #[test]
    fn remove_app_in_root_applications() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path();
        let app = root.join("Applications/Foo.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        let left = root.join("Library/Caches/com.example.foo");
        std::fs::create_dir_all(&left).unwrap();
        let rc = c(root.to_str().unwrap());
        let lj = serde_json::json!([{ "path": left }]).to_string();
        let v = take(unsafe {
            mc_remove_app(c(app.to_str().unwrap()).as_ptr(), c(&lj).as_ptr(), rc.as_ptr(), true)
        });
        assert_eq!(v["removed"].as_array().unwrap().len(), 2, "{v}");
        assert!(!app.exists() && !left.exists());
        assert!(root.join(".Trash/Foo.app").exists());
    }

    #[test]
    fn remove_app_rejections() {
        let td = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = td.path();
        let rc = c(root.to_str().unwrap());
        let run = |b: &str, l: &str| {
            take(unsafe { mc_remove_app(c(b).as_ptr(), c(l).as_ptr(), rc.as_ptr(), false) })
        };
        std::fs::create_dir_all(root.join("Applications")).unwrap();
        let elsewhere = root.join("Other/Bar.app");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let ext = outside.path().join("Evil.app");
        std::fs::create_dir_all(&ext).unwrap();
        let link = root.join("Applications/Link.app");
        std::os::unix::fs::symlink(&ext, &link).unwrap();
        let notapp = root.join("Applications/Dir");
        std::fs::create_dir_all(&notapp).unwrap();
        let file_app = root.join("Applications/File.app");
        std::fs::write(&file_app, "x").unwrap();
        let nested = root.join("Applications/Foo.app/Contents/Inner.app");
        std::fs::create_dir_all(&nested).unwrap();
        for b in [
            elsewhere.to_str().unwrap(),
            ext.to_str().unwrap(),
            link.to_str().unwrap(),
            notapp.to_str().unwrap(),
            file_app.to_str().unwrap(),
            nested.to_str().unwrap(),
            "relative/Foo.app",
            "/Applications/../tmp/X.app",
            "/nonexistent/Applications/X.app",
        ] {
            let v = run(b, "[]");
            assert!(v["error"].is_string(), "{b}: {v}");
        }
        assert!(elsewhere.exists() && ext.exists() && nested.exists());
        // Bad leftover rejects whole call before anything moves.
        let good = root.join("Applications/Good.app");
        std::fs::create_dir_all(&good).unwrap();
        let bad = serde_json::json!([{ "path": outside.path().join("f") }]).to_string();
        assert!(run(good.to_str().unwrap(), &bad)["error"].is_string());
        assert!(good.exists());
        // Skip list honored.
        let mut sl = SkipList::default();
        sl.add(&good).unwrap();
        sl.save(&SkipList::default_path(root)).unwrap();
        assert!(run(good.to_str().unwrap(), "[]")["error"].is_string());
        assert!(good.exists());
        assert!(take(unsafe { mc_remove_app(null(), c("[]").as_ptr(), rc.as_ptr(), true) })["error"].is_string());
    }
}
