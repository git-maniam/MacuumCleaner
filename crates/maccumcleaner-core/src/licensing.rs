//! Trial/license state and feature gating.
//! See docs/SPEC.md §5.11.
//!
//! IMPORTANT: this is a placeholder shape only. Do not reuse any other
//! vendor's license-check cryptography, key format, or activation endpoint —
//! design your own scheme (or use a licensing provider's SDK/API directly)
//! when you get here.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseState {
    Trial { days_left: u32 },
    Licensed,
    Expired,
}

pub trait LicenseBackend {
    fn current_state(&self) -> LicenseState;
    fn activate(&self, key: &str) -> Result<(), LicenseError>;
}

#[derive(Debug, thiserror::Error)]
pub enum LicenseError {
    #[error("invalid license key")]
    InvalidKey,
    #[error("activation server unreachable")]
    Unreachable,
}
