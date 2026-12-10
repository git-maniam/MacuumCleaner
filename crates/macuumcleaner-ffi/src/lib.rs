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

#[derive(Serialize, Deserialize)]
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
        remove_validated(paths, &ctx, &canon_root, move_to_trash, false)
    })
}

fn remove_validated(
    paths: Vec<PathBuf>,
    ctx: &ScanContext,
    canon_root: &std::path::Path,
    move_to_trash: bool,
    lenient: bool,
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
    // Items already inside the Trash are deleted for real: moving them "to the
    // Trash" would just shuffle them around inside it (this is "Empty Trash").
    let trash_dir = canon_root.join(".Trash");
    let (in_trash, others): (Vec<ScanItem>, Vec<ScanItem>) =
        items.into_iter().partition(|i| i.path.starts_with(&trash_dir));
    let run = |its: Vec<ScanItem>, to_trash: bool, lenient: bool| -> Result<macuumcleaner_core::RemoveReport, String> {
        if its.is_empty() {
            return Ok(macuumcleaner_core::RemoveReport { removed: vec![], skipped: vec![], freed_bytes: 0 });
        }
        let opts = RemoveOptions { move_to_trash: to_trash };
        if lenient { remover.remove_lenient(&its, &opts) } else { remover.remove(&its, &opts) }
            .map_err(|e| e.to_string())
    };
    let mut rep = run(others, move_to_trash, lenient)?;
    // Protected Trash items are reported as skipped so the UI can offer an admin delete.
    let rep2 = run(in_trash, false, true)?;
    rep.removed.extend(rep2.removed);
    rep.skipped.extend(rep2.skipped);
    rep.freed_bytes += rep2.freed_bytes;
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
    let mut left = Vec::new();
    for i in parsed {
        left.push(validate_path(&canon_root, &i.path)?);
    }
    // Bundle first and strict: a permission error here is what triggers the
    // administrator retry. Leftovers macOS protects are skipped, not fatal.
    let first: RemoveDto = serde_json::from_str(&remove_validated(vec![bundle], &ctx, &canon_root, move_to_trash, false)?)
        .map_err(|e| e.to_string())?;
    merge_leftovers(first, left, &ctx, &canon_root, move_to_trash)
}

fn merge_leftovers(
    mut acc: RemoveDto,
    left: Vec<PathBuf>,
    ctx: &ScanContext,
    canon_root: &std::path::Path,
    move_to_trash: bool,
) -> Result<String, String> {
    if !left.is_empty() {
        let rep: RemoveDto = serde_json::from_str(&remove_validated(left, ctx, canon_root, move_to_trash, true)?)
            .map_err(|e| e.to_string())?;
        acc.removed.extend(rep.removed);
        acc.skipped.extend(rep.skipped);
        acc.freed_bytes += rep.freed_bytes;
    }
    Ok(to_json(&acc))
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

/// POSIX single-quote a string for `sh`.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Escape for embedding in an AppleScript double-quoted string.
fn as_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// First free name in `trash` for `name` ("Foo.app", "Foo 2.app", ...).
fn unique_in(trash: &std::path::Path, name: &std::ffi::OsStr) -> PathBuf {
    let base = PathBuf::from(name);
    let stem = base.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = base.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut cand = trash.join(name);
    let mut n = 2;
    while cand.symlink_metadata().is_ok() {
        cand = trash.join(format!("{stem} {n}{ext}"));
        n += 1;
    }
    cand
}

/// Move validated bundles to the Trash with administrator rights using ONE
/// native macOS password prompt (osascript), then hand ownership to the user
/// so the Trash items can be restored or emptied normally. Each bundle is
/// attempted independently; callers check which paths still exist afterwards.
fn admin_move_to_trash(bundles: &[PathBuf], trash: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(trash).map_err(|e| format!("cannot prepare Trash: {e}"))?;
    let uid = unsafe { libc::getuid() };
    let mut taken: Vec<PathBuf> = Vec::new();
    let mut steps: Vec<String> = Vec::new();
    for bundle in bundles {
        let name = bundle.file_name().ok_or("bad bundle path")?;
        let mut dest = unique_in(trash, name);
        // unique_in only sees the disk; avoid clashes within this batch too.
        let mut n = 2;
        while taken.contains(&dest) {
            let stem = PathBuf::from(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let ext = PathBuf::from(name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            dest = trash.join(format!("{stem} batch{n}{ext}"));
            n += 1;
        }
        taken.push(dest.clone());
        steps.push(format!(
            "/bin/mv {} {} && /usr/sbin/chown -R {} {}",
            sh_quote(&bundle.to_string_lossy()),
            sh_quote(&dest.to_string_lossy()),
            uid,
            sh_quote(&dest.to_string_lossy()),
        ));
    }
    // `;` so one failing app does not stop the others.
    let cmd = steps.join("; ");
    let script = format!(
        "do shell script \"{}\" with administrator privileges with prompt \"MacuumCleaner needs permission to move protected apps to the Trash.\"",
        as_escape(&cmd)
    );
    let out = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| format!("cannot ask for administrator permission: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("-128") {
            Err("administrator permission was cancelled".to_string())
        } else {
            // The last step may have failed while earlier ones succeeded.
            Err(format!("administrator move failed: {}", err.trim()))
        }
    }
}

#[derive(Deserialize)]
struct AdminAppIn {
    bundle_path: String,
    #[serde(default)]
    leftovers: Vec<InItem>,
}

fn remove_apps_admin_impl(
    apps_json: &str,
    root: &str,
    system_apps: &std::path::Path,
) -> Result<String, String> {
    let apps: Vec<AdminAppIn> =
        serde_json::from_str(apps_json).map_err(|e| format!("invalid apps_json: {e}"))?;
    if apps.is_empty() || apps.len() > 50 {
        return Err("expected between 1 and 50 apps".to_string());
    }
    let ctx = context(root);
    let canon_root = std::fs::canonicalize(&ctx.root).map_err(|e| format!("invalid root: {e}"))?;
    // Validate EVERYTHING before the password prompt.
    let mut plan: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for a in apps {
        let bundle = validate_bundle(&canon_root, &a.bundle_path, system_apps)?;
        if ctx.is_skipped(&bundle) {
            return Err(format!("bundle is on the skip list: {}", bundle.display()));
        }
        let mut left = Vec::new();
        for i in a.leftovers {
            let p = validate_path(&canon_root, &i.path)?;
            if p.symlink_metadata().is_ok() {
                left.push(p);
            }
        }
        plan.push((bundle, left));
    }
    let bundles: Vec<PathBuf> = plan.iter().map(|(b, _)| b.clone()).collect();
    let trash = canon_root.join(".Trash");
    let prompt_result = admin_move_to_trash(&bundles, &trash);
    // Judge by what actually happened on disk.
    let mut acc = RemoveDto { removed: Vec::new(), skipped: Vec::new(), freed_bytes: 0 };
    let mut leftovers_all = Vec::new();
    for (bundle, left) in plan {
        if bundle.symlink_metadata().is_err() {
            acc.removed.push(bundle.to_string_lossy().into_owned());
            leftovers_all.extend(left);
        } else {
            acc.skipped.push(bundle.to_string_lossy().into_owned());
        }
    }
    if acc.removed.is_empty() {
        prompt_result?;
    }
    merge_leftovers(acc, leftovers_all, &ctx, &canon_root, true)
}

/// Batch administrator removal: moves every listed app bundle to the Trash
/// behind a SINGLE macOS password prompt, then removes each app's leftovers
/// normally. `apps_json` = `[{"bundle_path":..., "leftovers":[ScanItem...]}]`.
///
/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_remove_apps_admin(apps_json: *const c_char, root: *const c_char) -> *mut c_char {
    guard(|| {
        remove_apps_admin_impl(
            arg(apps_json, "apps_json")?,
            arg(root, "root")?,
            std::path::Path::new("/Applications"),
        )
    })
}

/// Like `mc_remove_app` but moves the app bundle with administrator rights
/// (system password prompt). Only call after a normal removal failed with
/// permission denied and the user confirmed.
///
/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_remove_app_admin(
    bundle_path: *const c_char,
    leftovers_json: *const c_char,
    root: *const c_char,
) -> *mut c_char {
    guard(|| {
        let left: serde_json::Value = serde_json::from_str(arg(leftovers_json, "leftovers_json")?)
            .map_err(|e| format!("invalid leftovers_json: {e}"))?;
        let apps = serde_json::json!([{ "bundle_path": arg(bundle_path, "bundle_path")?, "leftovers": left }]);
        remove_apps_admin_impl(&apps.to_string(), arg(root, "root")?, std::path::Path::new("/Applications"))
    })
}

/// Permanently delete items that are already inside `<root>/.Trash` using ONE
/// administrator prompt (for root-owned leftovers a normal delete can't remove).
fn delete_trash_admin_impl(items_json: &str, root: &str) -> Result<String, String> {
    let parsed: Vec<InItem> =
        serde_json::from_str(items_json).map_err(|e| format!("invalid items_json: {e}"))?;
    if parsed.is_empty() || parsed.len() > 500 {
        return Err("expected between 1 and 500 items".to_string());
    }
    let ctx = context(root);
    let canon_root = std::fs::canonicalize(&ctx.root).map_err(|e| format!("invalid root: {e}"))?;
    let trash = canon_root.join(".Trash");
    let mut targets: Vec<PathBuf> = Vec::new();
    for i in parsed {
        let p = validate_path(&canon_root, &i.path)?;
        if p == trash || !p.starts_with(&trash) {
            return Err(format!("not inside the Trash: {}", p.display()));
        }
        if p.symlink_metadata().is_ok() {
            targets.push(p);
        }
    }
    if targets.is_empty() {
        return Ok(to_json(&RemoveDto { removed: vec![], skipped: vec![], freed_bytes: 0 }));
    }
    let sizes: u64 = targets.iter().map(|p| macuumcleaner_core::fsutil::dir_size(p)).sum();
    let cmd = targets
        .iter()
        .map(|p| {
            let q = sh_quote(&p.to_string_lossy());
            format!("/usr/bin/chflags -R nouchg,noschg {q}; /bin/rm -rf {q}")
        })
        .collect::<Vec<_>>()
        .join("; ");
    let script = format!(
        "do shell script \"{}\" with administrator privileges with prompt \"MacuumCleaner needs permission to empty protected items from the Trash.\"",
        as_escape(&cmd)
    );
    let out = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| format!("cannot ask for administrator permission: {e}"))?;
    let mut removed = Vec::new();
    let mut skipped = Vec::new();
    for p in targets {
        let s = p.to_string_lossy().into_owned();
        if p.symlink_metadata().is_err() { removed.push(s) } else { skipped.push(s) }
    }
    if removed.is_empty() && !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(if err.contains("-128") {
            "administrator permission was cancelled".to_string()
        } else {
            format!("administrator delete failed: {}", err.trim())
        });
    }
    Ok(to_json(&RemoveDto { removed, skipped, freed_bytes: sizes }))
}

/// # Safety
/// Pointers must be null or valid NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn mc_delete_trash_admin(items_json: *const c_char, root: *const c_char) -> *mut c_char {
    guard(|| delete_trash_admin_impl(arg(items_json, "items_json")?, arg(root, "root")?))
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

fn root_or_home(root: *const c_char) -> Result<String, String> {
    if !root.is_null() {
        let r = unsafe { arg(root, "root")? };
        if !r.is_empty() {
            return Ok(r.to_string());
        }
    }
    std::env::var("HOME").map_err(|_| "HOME is not set".to_string())
}

#[derive(Serialize)]
struct LoginItemDto {
    label: String,
    program: Option<String>,
    run_at_load: bool,
    source_dir: String,
    plist_path: String,
}

#[derive(Serialize)]
struct MemoryDto {
    page_size: u64,
    free_bytes: u64,
    active_bytes: u64,
    inactive_bytes: u64,
    wired_bytes: u64,
    compressed_bytes: u64,
}

#[derive(Serialize)]
struct DiskNodeDto {
    path: String,
    name: String,
    size: u64,
    is_dir: bool,
    /// True for the synthetic aggregate node of pruned small children.
    is_other: bool,
    children: Vec<DiskNodeDto>,
}

const MAX_MAP_DEPTH: u32 = 6;
const MAX_MAP_CHILDREN: usize = 50;

fn disk_node_dto(n: macuumcleaner_core::disk_map::DiskMapNode) -> DiskNodeDto {
    let name = n
        .path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| n.path.to_string_lossy().into_owned());
    let path = n.path.to_string_lossy().into_owned();
    let mut kids = n.children; // already sorted by size desc
    let rest = if kids.len() > MAX_MAP_CHILDREN {
        kids.split_off(MAX_MAP_CHILDREN)
    } else {
        Vec::new()
    };
    let mut children: Vec<DiskNodeDto> = kids.into_iter().map(disk_node_dto).collect();
    if !rest.is_empty() {
        let size: u64 = rest.iter().map(|c| c.size_bytes).sum();
        children.push(DiskNodeDto {
            path: format!("{path}/\u{2026}other"),
            name: format!("Other ({} items)", rest.len()),
            size,
            is_dir: false,
            is_other: true,
            children: Vec::new(),
        });
    }
    DiskNodeDto { path, name, size: n.size_bytes, is_dir: n.is_dir, is_other: false, children }
}

fn login_items_impl(root: &str) -> Result<String, String> {
    let items = macuumcleaner_core::speedup::list_login_items(&context(root))
        .map_err(|e| e.to_string())?;
    let dtos: Vec<LoginItemDto> = items
        .into_iter()
        .map(|i| LoginItemDto {
            label: i.label,
            program: i.program.map(|p| p.to_string_lossy().into_owned()),
            run_at_load: i.run_at_load,
            source_dir: i.source_dir.to_string_lossy().into_owned(),
            plist_path: i.plist_path.to_string_lossy().into_owned(),
        })
        .collect();
    Ok(to_json(&dtos))
}

fn disk_map_impl(root: &str, max_depth: u32) -> Result<String, String> {
    let depth = max_depth.min(MAX_MAP_DEPTH) as usize;
    let node = macuumcleaner_core::disk_map::build_disk_map(&context(root), Some(depth))
        .map_err(|e| e.to_string())?;
    Ok(to_json(&disk_node_dto(node)))
}

/// Login items / launch agents as a JSON array. NULL or empty root = $HOME.
/// # Safety
/// `root` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn mc_login_items(root: *const c_char) -> *mut c_char {
    guard(|| login_items_impl(&root_or_home(root)?))
}

/// Memory statistics from vm_stat.
#[no_mangle]
pub extern "C" fn mc_memory_stats() -> *mut c_char {
    guard(|| {
        let m = macuumcleaner_core::speedup::get_memory_stats().map_err(|e| e.to_string())?;
        Ok(to_json(&MemoryDto {
            page_size: m.page_size,
            free_bytes: m.free_bytes,
            active_bytes: m.active_bytes,
            inactive_bytes: m.inactive_bytes,
            wired_bytes: m.wired_bytes,
            compressed_bytes: m.compressed_bytes,
        }))
    })
}

/// Size tree of `root` (NULL/empty = $HOME); depth capped at 6.
/// # Safety
/// `root` must be null or a valid NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn mc_disk_map(root: *const c_char, max_depth: u32) -> *mut c_char {
    guard(|| disk_map_impl(&root_or_home(root)?, max_depth))
}

#[cfg(test)]
mod tests {
    #[test]
    fn quoting_is_injection_safe() {
        assert_eq!(super::sh_quote("a'b; rm -rf /"), "'a'\\''b; rm -rf /'");
        assert_eq!(super::as_escape("a\"b\\c"), "a\\\"b\\\\c");
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("Foo.app")).unwrap();
        let u = super::unique_in(t.path(), std::ffi::OsStr::new("Foo.app"));
        assert!(u.ends_with("Foo 2.app"));
    }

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
    fn login_items_memory_diskmap() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path();
        let la = root.join("Library/LaunchAgents");
        std::fs::create_dir_all(&la).unwrap();
        let mut d = plist::Dictionary::new();
        d.insert("Label".into(), plist::Value::String("com.x.agent".into()));
        d.insert("Program".into(), plist::Value::String("/bin/true".into()));
        plist::Value::Dictionary(d).to_file_xml(la.join("com.x.agent.plist")).unwrap();
        let v = take(unsafe { mc_login_items(c(root.to_str().unwrap()).as_ptr()) });
        let a = v.as_array().unwrap_or_else(|| panic!("{v}"));
        let it = a.iter().find(|i| i["label"] == "com.x.agent").expect("agent listed");
        assert_eq!(it["program"], "/bin/true");
        assert!(it["plist_path"].is_string() && it["run_at_load"].is_boolean());

        let m = take(mc_memory_stats());
        assert!(m.get("page_size").is_some() || m.get("error").is_some());

        for i in 0..60 {
            std::fs::write(root.join(format!("f{i}")), vec![0u8; 10 + i]).unwrap();
        }
        let deep = root.join("a/b/c/d/e/f/g/h");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("x"), vec![0u8; 5000]).unwrap();
        let t = take(unsafe { mc_disk_map(c(root.to_str().unwrap()).as_ptr(), 99) });
        assert!(t["size"].as_u64().unwrap() > 5000);
        let kids = t["children"].as_array().unwrap();
        assert!(kids.len() <= 51);
        assert!(kids.iter().any(|k| k["is_other"] == true));
        fn depth(v: &Value) -> usize {
            1 + v["children"].as_array().unwrap().iter().map(depth).max().unwrap_or(0)
        }
        assert!(depth(&t) <= 7);
    }

    #[test]
    fn disk_map_honors_skip_list() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path();
        std::fs::create_dir_all(root.join("keep")).unwrap();
        std::fs::create_dir_all(root.join("secret")).unwrap();
        std::fs::write(root.join("keep/a"), vec![0u8; 100]).unwrap();
        std::fs::write(root.join("secret/b"), vec![0u8; 9000]).unwrap();
        let mut sl = SkipList::default();
        sl.add(root.join("secret")).unwrap();
        sl.save(&SkipList::default_path(root)).unwrap();
        let t = take(unsafe { mc_disk_map(c(root.to_str().unwrap()).as_ptr(), 3) });
        let s = t.to_string();
        assert!(!s.contains("b\"") || t["size"].as_u64().unwrap() < 9000, "{s}");
        assert!(t["size"].as_u64().unwrap() < 9000);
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
    fn items_inside_trash_are_deleted_for_real() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path();
        std::fs::create_dir_all(root.join(".Trash")).unwrap();
        let old = root.join(".Trash/old.txt");
        std::fs::write(&old, "bye").unwrap();
        let rc = c(root.to_str().unwrap());
        let json = serde_json::json!([{ "path": old }]).to_string();
        let v = take(unsafe { mc_remove(c(&json).as_ptr(), rc.as_ptr(), true) });
        assert_eq!(v["removed"].as_array().unwrap().len(), 1, "{v}");
        assert!(!old.exists());
        // not re-trashed under a new name
        assert_eq!(std::fs::read_dir(root.join(".Trash")).unwrap().count(), 0);
    }

    #[test]
    fn admin_trash_delete_rejects_paths_outside_trash() {
        let td = tempfile::tempdir().unwrap();
        let root = td.path();
        std::fs::create_dir_all(root.join(".Trash")).unwrap();
        let outside = root.join("doc.txt");
        std::fs::write(&outside, "x").unwrap();
        let rc = c(root.to_str().unwrap());
        for bad in [outside.clone(), root.join(".Trash")] {
            let json = serde_json::json!([{ "path": bad }]).to_string();
            let v = take(unsafe { mc_delete_trash_admin(c(&json).as_ptr(), rc.as_ptr()) });
            assert!(v["error"].is_string(), "{v}");
        }
        assert!(outside.exists());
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
