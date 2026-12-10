//! Trial/license state and feature gating. See docs/SPEC.md §5.11.
//!
//! Original design: v0.1 ships only an offline trial clock. A real activation
//! scheme (own server or a licensing provider) plugs in behind
//! [`LicenseBackend`] later; nothing here reuses any other vendor's key format,
//! cryptography, or endpoints.

/// Default trial length in days.
pub const DEFAULT_TRIAL_DAYS: u32 = 14;

const SECS_PER_DAY: u64 = 86_400;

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
    #[error("activation is not available in this build")]
    NotSupported,
}

/// Offline trial clock. Time is injected as Unix seconds so behavior is pure
/// and testable; the caller supplies the real clock and the stored install date.
#[derive(Debug, Clone, Copy)]
pub struct TrialBackend {
    install_unix: u64,
    now_unix: u64,
    trial_days: u32,
}

impl TrialBackend {
    pub fn new(install_unix: u64, now_unix: u64) -> Self {
        Self::with_trial_days(install_unix, now_unix, DEFAULT_TRIAL_DAYS)
    }

    pub fn with_trial_days(install_unix: u64, now_unix: u64, trial_days: u32) -> Self {
        Self { install_unix, now_unix, trial_days }
    }
}

impl LicenseBackend for TrialBackend {
    fn current_state(&self) -> LicenseState {
        // A clock earlier than the install date counts as zero elapsed time.
        let elapsed = self.now_unix.saturating_sub(self.install_unix);
        let total = u64::from(self.trial_days) * SECS_PER_DAY;
        if elapsed >= total {
            return LicenseState::Expired;
        }
        // Partial days round up: 1 second left still reads as 1 day left.
        let days_left = (total - elapsed).div_ceil(SECS_PER_DAY) as u32;
        LicenseState::Trial { days_left }
    }

    fn activate(&self, _key: &str) -> Result<(), LicenseError> {
        Err(LicenseError::NotSupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_700_000_000;

    fn state(elapsed: u64) -> LicenseState {
        TrialBackend::new(T0, T0 + elapsed).current_state()
    }

    #[test]
    fn fresh_install_has_full_trial() {
        assert_eq!(state(0), LicenseState::Trial { days_left: 14 });
    }

    #[test]
    fn partial_days_round_up() {
        assert_eq!(state(SECS_PER_DAY + 1), LicenseState::Trial { days_left: 13 });
        assert_eq!(state(14 * SECS_PER_DAY - 1), LicenseState::Trial { days_left: 1 });
    }

    #[test]
    fn expires_at_boundary_and_after() {
        assert_eq!(state(14 * SECS_PER_DAY), LicenseState::Expired);
        assert_eq!(state(100 * SECS_PER_DAY), LicenseState::Expired);
    }

    #[test]
    fn clock_before_install_is_full_trial() {
        let b = TrialBackend::new(T0, T0 - 5);
        assert_eq!(b.current_state(), LicenseState::Trial { days_left: 14 });
    }

    #[test]
    fn custom_trial_length() {
        let b = TrialBackend::with_trial_days(T0, T0 + SECS_PER_DAY, 3);
        assert_eq!(b.current_state(), LicenseState::Trial { days_left: 2 });
    }

    #[test]
    fn activation_unsupported_offline() {
        let b = TrialBackend::new(T0, T0);
        assert!(matches!(b.activate("x"), Err(LicenseError::NotSupported)));
    }
}
