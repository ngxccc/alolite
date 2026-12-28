//! Group SFU screen-share single-sharer state machine (Refs #292, #458).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Errors produced when violating the group SFU single-sharer invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupScreenShareError {
    EmptySharerId,
    AlreadySharing {
        active_sharer_id: String,
        active_share_screen_id: Option<String>,
    },
    NotCurrentSharer {
        sharer_id: String,
    },
}

impl fmt::Display for GroupScreenShareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySharerId => f.write_str("sharer_id must not be empty"),
            Self::AlreadySharing {
                active_sharer_id,
                active_share_screen_id,
            } => write!(
                f,
                "group screen-share already active by {active_sharer_id} (share_screen_id={active_share_screen_id:?})"
            ),
            Self::NotCurrentSharer { sharer_id } => {
                write!(f, "{sharer_id} is not the active group screen sharer")
            }
        }
    }
}

impl std::error::Error for GroupScreenShareError {}

/// Tracks the single active screen sharer inside a group SFU call.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupScreenShareState {
    active_sharer_id: Option<String>,
    active_share_screen_id: Option<String>,
}

impl GroupScreenShareState {
    /// Returns the ID of the participant currently sharing their screen, if any.
    pub fn active_sharer(&self) -> Option<&str> {
        self.active_sharer_id.as_deref()
    }

    /// Returns the active SFU `shareScreenId`, if any.
    pub fn active_share_screen_id(&self) -> Option<&str> {
        self.active_share_screen_id.as_deref()
    }

    /// Attempts to start screen sharing for `sharer_id`.
    ///
    /// Idempotent when `sharer_id` is already the active sharer (updates `share_screen_id`
    /// if provided). Fails with [`GroupScreenShareError::AlreadySharing`] when another
    /// participant holds the single-sharer slot.
    pub fn try_start_share(
        &mut self,
        sharer_id: &str,
        share_screen_id: Option<String>,
    ) -> Result<(), GroupScreenShareError> {
        let trimmed = sharer_id.trim();
        if trimmed.is_empty() {
            return Err(GroupScreenShareError::EmptySharerId);
        }
        let clean_sid = share_screen_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Some(current) = self.active_sharer_id.as_deref() {
            if current == trimmed {
                if clean_sid.is_some() {
                    self.active_share_screen_id = clean_sid;
                }
                return Ok(());
            }
            return Err(GroupScreenShareError::AlreadySharing {
                active_sharer_id: current.to_string(),
                active_share_screen_id: self.active_share_screen_id.clone(),
            });
        }

        self.active_sharer_id = Some(trimmed.to_string());
        self.active_share_screen_id = clean_sid;
        Ok(())
    }

    /// Stops screen sharing for `sharer_id`.
    ///
    /// Returns `Ok(())` when `sharer_id` matches the active sharer or nobody is sharing.
    /// Fails with [`GroupScreenShareError::NotCurrentSharer`] if another peer is active.
    pub fn stop_share(&mut self, sharer_id: &str) -> Result<(), GroupScreenShareError> {
        let trimmed = sharer_id.trim();
        if trimmed.is_empty() {
            return Err(GroupScreenShareError::EmptySharerId);
        }
        match self.active_sharer_id.as_deref() {
            None => Ok(()),
            Some(current) if current == trimmed => {
                self.force_clear();
                Ok(())
            }
            Some(_) => Err(GroupScreenShareError::NotCurrentSharer {
                sharer_id: trimmed.to_string(),
            }),
        }
    }

    /// Unconditionally clears active screen-share state on call teardown or account switch.
    pub fn force_clear(&mut self) {
        self.active_sharer_id = None;
        self.active_share_screen_id = None;
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn start_stop_and_idempotent_update_succeed() {
        let mut state = GroupScreenShareState::default();
        assert_eq!(state.active_sharer(), None);

        state
            .try_start_share("peer_a", Some("ss-1".into()))
            .unwrap();
        assert_eq!(state.active_sharer(), Some("peer_a"));
        assert_eq!(state.active_share_screen_id(), Some("ss-1"));

        // Same sharer updates shareScreenId idempotently.
        state
            .try_start_share("peer_a", Some("ss-2".into()))
            .unwrap();
        assert_eq!(state.active_share_screen_id(), Some("ss-2"));

        state.stop_share("peer_a").unwrap();
        assert_eq!(state.active_sharer(), None);
        assert_eq!(state.active_share_screen_id(), None);
        // Stopping when idle is a no-op.
        state.stop_share("peer_a").unwrap();
    }

    #[test]
    fn single_sharer_invariant_rejects_conflicting_peer_and_unauthorized_stop() {
        let mut state = GroupScreenShareState::default();
        state
            .try_start_share("peer_a", Some("ss-1".into()))
            .unwrap();

        let err = state
            .try_start_share("peer_b", Some("ss-2".into()))
            .unwrap_err();
        assert_eq!(
            err,
            GroupScreenShareError::AlreadySharing {
                active_sharer_id: "peer_a".into(),
                active_share_screen_id: Some("ss-1".into()),
            }
        );

        let stop_err = state.stop_share("peer_b").unwrap_err();
        assert_eq!(
            stop_err,
            GroupScreenShareError::NotCurrentSharer {
                sharer_id: "peer_b".into(),
            }
        );

        assert_eq!(state.active_sharer(), Some("peer_a"));
    }

    #[test]
    fn rejects_empty_sharer_and_clears_on_teardown() {
        let mut state = GroupScreenShareState::default();
        assert_eq!(
            state.try_start_share("   ", None),
            Err(GroupScreenShareError::EmptySharerId)
        );
        state.try_start_share("peer_a", None).unwrap();
        state.force_clear();
        assert_eq!(state.active_sharer(), None);
    }
}
