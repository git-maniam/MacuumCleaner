//! macOS permission helpers (Full Disk Access, Automation/AppleEvents, etc.)
//! with honest, original explanations for the UI. See docs/SPEC.md §5.12.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionStatus {
    Granted,
    Denied,
    NotDetermined,
}

#[derive(Debug, Clone)]
pub struct PermissionInfo {
    pub status: PermissionStatus,
    /// Short, honest, original explanation of why this permission is asked
    /// for — write this yourself, specific to what your app actually does
    /// with it.
    pub explanation: String,
}

pub fn full_disk_access_status() -> PermissionInfo {
    // TODO: on macOS, there's no direct API to query Full Disk Access short
    // of attempting a read of a protected path (e.g. ~/Library/Safari) and
    // checking for a permission error. Implement that probe here.
    PermissionInfo {
        status: PermissionStatus::NotDetermined,
        explanation:
            "We read file sizes under your Library folder to find junk and \
             duplicates. We never read file contents outside what you \
             explicitly open."
                .to_string(),
    }
}
