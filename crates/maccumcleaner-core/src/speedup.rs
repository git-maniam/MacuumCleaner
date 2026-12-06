//! Login items / launch agents listing and memory pressure info.
//! See docs/SPEC.md §5.3.
//!
//! NOTE: disabling a login item on modern macOS should go through
//! `SMAppService` (Swift/ObjC) rather than hand-editing plists — this will
//! likely need a small native bridge crate later. This module only defines
//! the read-side data shapes for now.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct LoginItem {
    pub label: String,
    pub source_path: PathBuf,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryInfo {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub pressure_percent: f32,
}

pub fn list_login_items() -> Result<Vec<LoginItem>, crate::ScanError> {
    // TODO: enumerate ~/Library/LaunchAgents, /Library/LaunchAgents,
    // /Library/LaunchDaemons plists.
    Err(crate::ScanError::NotImplemented("speedup::list_login_items"))
}

pub fn get_memory_info() -> Result<MemoryInfo, crate::ScanError> {
    // TODO: shell `vm_stat` for v0.1, parse into MemoryInfo.
    Err(crate::ScanError::NotImplemented("speedup::get_memory_info"))
}
