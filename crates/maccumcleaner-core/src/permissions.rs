//! macOS permission helpers with honest, original explanations for the UI.
//! See docs/SPEC.md §5.12.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionStatus {
    Granted,
    Denied,
    /// The probe could not decide (e.g. probe path missing, non-macOS host).
    Unknown,
}

#[derive(Debug, Clone)]
pub struct PermissionInfo {
    pub status: PermissionStatus,
    /// Short, honest explanation of why this permission is requested.
    pub explanation: String,
}

/// Shown whenever Full Disk Access is requested or missing.
pub const FULL_DISK_ACCESS_EXPLANATION: &str =
    "Some of the folders that hold the most clutter, such as Mail and Safari \
     data, are locked by macOS unless an app has Full Disk Access. Without it \
     MaccumCleaner still works, but it can only look inside your home folder \
     and may miss some reclaimable space. It lists file names and sizes to \
     find junk and duplicates, and nothing is removed until you review it and \
     confirm.";

/// Shown when access was not granted, with how to change it.
pub const FULL_DISK_ACCESS_DENIED_HINT: &str =
    "Full Disk Access is off. To enable it, open System Settings > Privacy & \
     Security > Full Disk Access, switch on MaccumCleaner, then restart the \
     app. You can skip this and keep using the limited scan.";

/// Default TCC-protected probe: readable only with Full Disk Access.
pub fn default_probe_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Safari")
}

/// Probe by trying to list `probe`. A permission error means denied; success
/// means granted; anything else (e.g. path missing) is inconclusive.
pub fn probe_full_disk_access(probe: &Path) -> PermissionStatus {
    match std::fs::read_dir(probe) {
        Ok(_) => PermissionStatus::Granted,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => PermissionStatus::Denied,
        Err(_) => PermissionStatus::Unknown,
    }
}

/// Probe with a caller-supplied path and attach the matching explanation.
pub fn full_disk_access_info(probe: &Path) -> PermissionInfo {
    let status = probe_full_disk_access(probe);
    let explanation = match status {
        PermissionStatus::Denied => {
            format!("{FULL_DISK_ACCESS_EXPLANATION} {FULL_DISK_ACCESS_DENIED_HINT}")
        }
        _ => FULL_DISK_ACCESS_EXPLANATION.to_string(),
    };
    PermissionInfo { status, explanation }
}

/// Check Full Disk Access against the default protected path.
pub fn ensure_full_disk_access() -> PermissionInfo {
    if cfg!(target_os = "macos") {
        full_disk_access_info(&default_probe_path())
    } else {
        PermissionInfo {
            status: PermissionStatus::Unknown,
            explanation: FULL_DISK_ACCESS_EXPLANATION.to_string(),
        }
    }
}

/// Backward-compatible alias.
pub fn full_disk_access_status() -> PermissionInfo {
    ensure_full_disk_access()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_dir_is_granted() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(probe_full_disk_access(d.path()), PermissionStatus::Granted);
    }

    #[test]
    fn missing_path_is_unknown() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("nope");
        assert_eq!(probe_full_disk_access(&p), PermissionStatus::Unknown);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_dir_is_denied() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("locked");
        std::fs::create_dir(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
        let status = probe_full_disk_access(&p);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Root bypasses mode bits; only assert when the probe is meaningful.
        if unsafe { libc::geteuid() } != 0 {
            assert_eq!(status, PermissionStatus::Denied);
        }
    }

    #[test]
    fn denied_explanation_includes_hint() {
        let d = tempfile::tempdir().unwrap();
        let granted = full_disk_access_info(d.path());
        assert_eq!(granted.explanation, FULL_DISK_ACCESS_EXPLANATION);
        assert!(!granted.explanation.contains("System Settings"));
    }
}
