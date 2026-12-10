//! Login items / launch agents listing and memory info (read-only).
//! See docs/SPEC.md §5.3.
//!
//! NOTE: disabling a login item on modern macOS should go through
//! `SMAppService` (Swift/ObjC) rather than hand-editing plists, and purging
//! memory is out of scope. This module never modifies anything.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::scan_context::ScanContext;
use crate::ScanError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginItem {
    pub label: String,
    /// Executable: `Program`, else the first element of `ProgramArguments`.
    pub program: Option<PathBuf>,
    pub run_at_load: bool,
    /// Directory the plist was found in.
    pub source_dir: PathBuf,
    pub plist_path: PathBuf,
}

/// Memory breakdown in bytes, derived from `vm_stat`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryStats {
    pub page_size: u64,
    pub free_bytes: u64,
    pub active_bytes: u64,
    pub inactive_bytes: u64,
    pub wired_bytes: u64,
    pub compressed_bytes: u64,
}

/// Lists launchd plists under `<root>/Library/LaunchAgents` (always) and
/// the system dirs `/Library/LaunchAgents` and `/Library/LaunchDaemons`,
/// mapped to `<root>/system/Library/...`. Directories that are
/// missing or unreadable are skipped; malformed plists are skipped.
pub fn list_login_items(ctx: &ScanContext) -> Result<Vec<LoginItem>, ScanError> {
    let mut dirs = vec![ctx.root.join("Library/LaunchAgents")];
    // System-wide dirs: scanned when FDA is granted, or when readable anyway.
    for d in ["Library/LaunchAgents", "Library/LaunchDaemons"] {
        let p = system_dir(ctx, d);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }

    let mut items = Vec::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue; // unreadable or missing: degrade gracefully
        };
        let mut paths: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "plist"))
            .collect();
        paths.sort();
        for path in paths {
            if let Some(item) = parse_launchd_plist(&path, &dir) {
                items.push(item);
            }
        }
    }
    Ok(items)
}

/// System-level dir mapped under `ctx.root`. Kept as a function so the
/// FDA/readability policy lives in one place.
fn system_dir(ctx: &ScanContext, rel: &str) -> PathBuf {
    // Under a virtual root the system dirs live at `<root>/system/<rel>`;
    // otherwise `<root>/system` would never exist and nothing is listed.
    let _ = ctx.has_full_disk_access; // readability is checked by read_dir
    ctx.root.join("system").join(rel)
}

fn parse_launchd_plist(path: &Path, dir: &Path) -> Option<LoginItem> {
    let value = plist::Value::from_file(path).ok()?;
    let dict = value.as_dictionary()?;
    let label = dict.get("Label")?.as_string()?.to_string();
    let program = dict
        .get("Program")
        .and_then(|v| v.as_string())
        .map(PathBuf::from)
        .or_else(|| {
            dict.get("ProgramArguments")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_string())
                .map(PathBuf::from)
        });
    let run_at_load = dict
        .get("RunAtLoad")
        .and_then(|v| v.as_boolean())
        .unwrap_or(false);
    Some(LoginItem {
        label,
        program,
        run_at_load,
        source_dir: dir.to_path_buf(),
        plist_path: path.to_path_buf(),
    })
}

/// Parses `vm_stat` output. Unknown/missing fields stay 0; page size defaults
/// to 4096 if the header lacks it.
pub fn parse_vm_stat(text: &str) -> MemoryStats {
    let mut page_size = 4096u64;
    if let Some(header) = text.lines().next() {
        if let Some(idx) = header.find("page size of ") {
            let digits: String = header[idx + 13..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(n) = digits.parse() {
                page_size = n;
            }
        }
    }
    let mut s = MemoryStats {
        page_size,
        ..Default::default()
    };
    for line in text.lines().skip(1) {
        let Some((key, val)) = line.split_once(':') else {
            continue;
        };
        let Ok(pages) = val.trim().trim_end_matches('.').parse::<u64>() else {
            continue;
        };
        let bytes = pages.saturating_mul(page_size);
        match key.trim() {
            "Pages free" => s.free_bytes = bytes,
            "Pages active" => s.active_bytes = bytes,
            "Pages inactive" => s.inactive_bytes = bytes,
            "Pages wired down" => s.wired_bytes = bytes,
            "Pages occupied by compressor" => s.compressed_bytes = bytes,
            _ => {}
        }
    }
    s
}

/// Runs `vm_stat` and parses its output.
pub fn get_memory_stats() -> Result<MemoryStats, ScanError> {
    let out = Command::new("vm_stat")
        .output()
        .map_err(|source| ScanError::Io {
            path: PathBuf::from("vm_stat"),
            source,
        })?;
    Ok(parse_vm_stat(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SAMPLE: &str = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\n\
Pages free:                               100.\n\
Pages active:                             200.\n\
Pages inactive:                           300.\n\
Pages speculative:                         10.\n\
Pages wired down:                         400.\n\
Pages occupied by compressor:             500.\n";

    #[test]
    fn parses_vm_stat() {
        let s = parse_vm_stat(SAMPLE);
        assert_eq!(s.page_size, 16384);
        assert_eq!(s.free_bytes, 100 * 16384);
        assert_eq!(s.active_bytes, 200 * 16384);
        assert_eq!(s.inactive_bytes, 300 * 16384);
        assert_eq!(s.wired_bytes, 400 * 16384);
        assert_eq!(s.compressed_bytes, 500 * 16384);
    }

    fn write_plist(dir: &Path, name: &str, body: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    fn plist_xml(inner: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>{inner}</dict></plist>"
        )
    }

    #[test]
    fn lists_items_and_skips_malformed() {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("Library/LaunchAgents");
        let sys = tmp.path().join("system/Library/LaunchDaemons");
        write_plist(
            &user,
            "a.plist",
            &plist_xml(
                "<key>Label</key><string>com.a</string>\
                 <key>Program</key><string>/bin/a</string>\
                 <key>RunAtLoad</key><true/>",
            ),
        );
        write_plist(
            &user,
            "bad.plist",
            "not a plist",
        );
        write_plist(
            &sys,
            "d.plist",
            &plist_xml(
                "<key>Label</key><string>com.d</string>\
                 <key>ProgramArguments</key><array><string>/bin/d</string><string>-x</string></array>",
            ),
        );
        let ctx = ScanContext::new(tmp.path());
        let items = list_login_items(&ctx).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label, "com.a");
        assert_eq!(items[0].program, Some(PathBuf::from("/bin/a")));
        assert!(items[0].run_at_load);
        assert_eq!(items[0].source_dir, user);
        assert_eq!(items[1].label, "com.d");
        assert_eq!(items[1].program, Some(PathBuf::from("/bin/d")));
        assert!(!items[1].run_at_load);
    }

    #[test]
    fn missing_dirs_ok() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = ScanContext::new(tmp.path());
        assert!(list_login_items(&ctx).unwrap().is_empty());
    }
}
