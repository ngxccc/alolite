//! Group SFU screen-share single-sharer state machine and signaling integration (Refs #292, #458).

use std::fmt;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use alolite_protocol::call::group::GroupCallEvent;

use super::{CallManager, CoreEngine};
use crate::core::events::CoreEvent;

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

/// Request payload for `12043` (`/api/voicecall/group/join`).
#[derive(Debug, Clone)]
pub struct GroupJoinSfuRequest {
    pub group_id: String,
    pub call_id: u32,
    pub user_id: String,
    pub host_call: String,
    pub status: i32,
    pub src_join_call: i32,
    pub audio_state: i32,
    pub video_state: i32,
    pub data: Value,
}

/// Request payload for `12044` (`/api/voicecall/group/sharescreen`).
#[derive(Debug, Clone)]
pub struct GroupScreenShareRequest {
    pub group_id: String,
    pub call_id: u32,
    pub sharer_id: String,
    pub host_call: String,
    pub share_screen_id: Option<String>,
    pub audio_state: i32,
    pub video_state: i32,
    pub data: Value,
}

/// Immutable snapshot of active group screen-share state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupScreenShareSnapshot {
    pub group_id: Option<String>,
    pub call_id: Option<u32>,
    pub active_sharer_id: Option<String>,
    pub active_share_screen_id: Option<String>,
}

/// Tracks the single active screen sharer inside a group SFU call.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupScreenShareState {
    group_id: Option<String>,
    call_id: Option<u32>,
    active_sharer_id: Option<String>,
    active_share_screen_id: Option<String>,
}

impl GroupScreenShareState {
    /// Returns the group ID bound to this screen-share state, if any.
    pub fn group_id(&self) -> Option<&str> {
        self.group_id.as_deref()
    }

    /// Returns the call ID bound to this screen-share state, if any.
    pub fn call_id(&self) -> Option<u32> {
        self.call_id
    }

    /// Returns the ID of the participant currently sharing their screen, if any.
    pub fn active_sharer(&self) -> Option<&str> {
        self.active_sharer_id.as_deref()
    }

    /// Returns the active SFU `shareScreenId`, if any.
    pub fn active_share_screen_id(&self) -> Option<&str> {
        self.active_share_screen_id.as_deref()
    }

    /// Returns an immutable snapshot of the current state.
    pub fn snapshot(&self) -> GroupScreenShareSnapshot {
        GroupScreenShareSnapshot {
            group_id: self.group_id.clone(),
            call_id: self.call_id,
            active_sharer_id: self.active_sharer_id.clone(),
            active_share_screen_id: self.active_share_screen_id.clone(),
        }
    }

    /// Binds this state to `(group_id, call_id)`, clearing any prior sharer if the call changed.
    pub fn bind_call(&mut self, group_id: &str, call_id: u32) {
        let same_call = self.group_id.as_deref() == Some(group_id) && self.call_id == Some(call_id);
        if !same_call {
            self.active_sharer_id = None;
            self.active_share_screen_id = None;
        }
        self.group_id = Some(group_id.to_string());
        self.call_id = Some(call_id);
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
        let normalized_ss_id = share_screen_id
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty());

        match self.active_sharer_id.as_deref() {
            None => {
                self.active_sharer_id = Some(trimmed.to_string());
                self.active_share_screen_id = normalized_ss_id;
                Ok(())
            }
            Some(current) if current == trimmed => {
                if normalized_ss_id.is_some() {
                    self.active_share_screen_id = normalized_ss_id;
                }
                Ok(())
            }
            Some(current) => Err(GroupScreenShareError::AlreadySharing {
                active_sharer_id: current.to_string(),
                active_share_screen_id: self.active_share_screen_id.clone(),
            }),
        }
    }

    /// Stops screen sharing if `sharer_id` matches the active sharer or nobody is sharing.
    /// Fails with [`GroupScreenShareError::NotCurrentSharer`] if another peer is active.
    pub fn stop_share(&mut self, sharer_id: &str) -> Result<(), GroupScreenShareError> {
        let trimmed = sharer_id.trim();
        if trimmed.is_empty() {
            return Err(GroupScreenShareError::EmptySharerId);
        }
        match self.active_sharer_id.as_deref() {
            None => Ok(()),
            Some(current) if current == trimmed => {
                self.active_sharer_id = None;
                self.active_share_screen_id = None;
                Ok(())
            }
            Some(_) => Err(GroupScreenShareError::NotCurrentSharer {
                sharer_id: trimmed.to_string(),
            }),
        }
    }

    /// Unconditionally clears active screen-share state on call teardown or account switch.
    pub fn force_clear(&mut self) {
        self.group_id = None;
        self.call_id = None;
        self.active_sharer_id = None;
        self.active_share_screen_id = None;
    }
}

impl CallManager {
    pub fn group_screen_share_snapshot(&self) -> GroupScreenShareSnapshot {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .group_screen_share
            .snapshot()
    }

    pub(super) fn emit_group_screen_share(&self, conflict_sharer_id: Option<String>) {
        let snap = self.group_screen_share_snapshot();
        self.sink.emit(CoreEvent::GroupScreenShareChanged {
            group_id: snap.group_id,
            call_id: snap.call_id,
            active_sharer_id: snap.active_sharer_id,
            active_share_screen_id: snap.active_share_screen_id,
            conflict_sharer_id,
        });
    }

    /// Sends `12043` (`/api/voicecall/group/join`) and binds group screen-share state.
    pub async fn join_group_call(&self, req: GroupJoinSfuRequest) -> Result<()> {
        self.signaling
            .group_join_sfu(
                &req.user_id,
                req.call_id,
                &req.host_call,
                req.status,
                req.src_join_call,
                req.audio_state,
                req.video_state,
                req.data,
            )
            .await?;
        {
            let mut g = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            g.group_screen_share.bind_call(&req.group_id, req.call_id);
        }
        self.emit_group_screen_share(None);
        Ok(())
    }

    /// Enforces single-sharer SFU state and sends `12044` with `status = 1`.
    /// Rolls back local state if outbound signaling fails.
    pub async fn start_group_screen_share(&self, req: GroupScreenShareRequest) -> Result<()> {
        let previous = {
            let mut g = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let prev = g.group_screen_share.clone();
            g.group_screen_share.bind_call(&req.group_id, req.call_id);
            if let Err(err) = g
                .group_screen_share
                .try_start_share(&req.sharer_id, req.share_screen_id.clone())
            {
                g.group_screen_share = prev;
                drop(g);
                self.emit_group_screen_share(Some(req.sharer_id));
                return Err(err.into());
            }
            prev
        };

        if let Err(err) = self
            .signaling
            .group_sharescreen_sfu(
                &req.sharer_id,
                req.call_id,
                &req.host_call,
                1,
                req.audio_state,
                req.video_state,
                req.data,
            )
            .await
        {
            let mut g = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            g.group_screen_share = previous;
            drop(g);
            return Err(err);
        }

        self.emit_group_screen_share(None);
        Ok(())
    }

    /// Validates active sharer ownership, sends `12044` with `status = 0`, and clears state.
    pub async fn stop_group_screen_share(&self, req: GroupScreenShareRequest) -> Result<()> {
        let previous = {
            let mut g = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let prev = g.group_screen_share.clone();
            if let Err(err) = g.group_screen_share.stop_share(&req.sharer_id) {
                return Err(err.into());
            }
            prev
        };

        if let Err(err) = self
            .signaling
            .group_sharescreen_sfu(
                &req.sharer_id,
                req.call_id,
                &req.host_call,
                0,
                req.audio_state,
                req.video_state,
                req.data,
            )
            .await
        {
            let mut g = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            g.group_screen_share = previous;
            drop(g);
            return Err(err);
        }

        self.emit_group_screen_share(None);
        Ok(())
    }

    /// Sends `12064` (`/api/voicecall/requestsharescreen`) to toggle peer screen sharing.
    pub async fn request_peer_screen_share(
        &self,
        uid_to: &str,
        call_id: u32,
        status: i32,
    ) -> Result<()> {
        self.signaling
            .request_sharescreen(uid_to, call_id, status)
            .await
    }

    /// Applies an incoming group call WS event to single-sharer state and emits a [`CoreEvent`].
    pub fn handle_group_screen_share_event(
        &self,
        event: GroupCallEvent,
    ) -> Result<(), GroupScreenShareError> {
        match event {
            GroupCallEvent::ScreenShareChanged {
                group_id,
                call_id,
                sharer_id,
                share_screen_id,
                enabled,
            } => {
                let res = {
                    let mut g = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    g.group_screen_share.bind_call(&group_id, call_id);
                    if enabled {
                        g.group_screen_share
                            .try_start_share(&sharer_id, share_screen_id)
                    } else {
                        g.group_screen_share.stop_share(&sharer_id)
                    }
                };
                match res {
                    Ok(()) => {
                        self.emit_group_screen_share(None);
                        Ok(())
                    }
                    Err(err) => {
                        let conflict = matches!(err, GroupScreenShareError::AlreadySharing { .. })
                            .then_some(sharer_id);
                        self.emit_group_screen_share(conflict);
                        Err(err)
                    }
                }
            }
            GroupCallEvent::Leave { call_id } => {
                let cleared = {
                    let mut g = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let matches_call =
                        call_id.is_none_or(|id| g.group_screen_share.call_id() == Some(id));
                    if matches_call && g.group_screen_share.call_id().is_some() {
                        g.group_screen_share.force_clear();
                        true
                    } else {
                        false
                    }
                };
                if cleared {
                    self.emit_group_screen_share(None);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Clears active group screen-share state unconditionally (teardown or account switch).
    pub fn clear_group_screen_share(&self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .group_screen_share
            .force_clear();
        self.emit_group_screen_share(None);
    }
}

impl CoreEngine {
    pub fn group_screen_share_snapshot(&self) -> GroupScreenShareSnapshot {
        self.call_manager.group_screen_share_snapshot()
    }

    pub async fn join_group_call(&self, req: GroupJoinSfuRequest) -> Result<()> {
        self.call_manager.join_group_call(req).await
    }

    pub async fn start_group_screen_share(&self, req: GroupScreenShareRequest) -> Result<()> {
        self.call_manager.start_group_screen_share(req).await
    }

    pub async fn stop_group_screen_share(&self, req: GroupScreenShareRequest) -> Result<()> {
        self.call_manager.stop_group_screen_share(req).await
    }

    pub async fn request_peer_screen_share(
        &self,
        uid_to: &str,
        call_id: u32,
        status: i32,
    ) -> Result<()> {
        self.call_manager
            .request_peer_screen_share(uid_to, call_id, status)
            .await
    }

    pub fn handle_group_screen_share_event(
        &self,
        event: GroupCallEvent,
    ) -> Result<(), GroupScreenShareError> {
        self.call_manager.handle_group_screen_share_event(event)
    }

    pub fn clear_group_screen_share(&self) {
        self.call_manager.clear_group_screen_share();
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use std::sync::{Arc, Mutex};

    use anyhow::bail;

    use super::*;
    use crate::core::engine::call::transport::{BoxFuture, CallSignalingTransport};
    use crate::core::events::CoreEventSink;
    use alolite_call_media::engine::CallAudioMode;
    use alolite_protocol::call::signaling::{CallSignalCode, CallSignalWireData, ExtendData};

    struct RecordingSink {
        events: Mutex<Vec<CoreEvent>>,
    }

    impl CoreEventSink for RecordingSink {
        fn emit(&self, ev: CoreEvent) {
            self.events.lock().unwrap().push(ev);
        }
    }

    #[derive(Default)]
    struct MockGroupTransport {
        calls: Mutex<Vec<String>>,
        fail_next_sharescreen: Mutex<bool>,
    }

    impl CallSignalingTransport for MockGroupTransport {
        fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
            Box::pin(async { 1 })
        }

        fn request_call<'a>(
            &'a self,
            _peer_id: &'a str,
        ) -> BoxFuture<'a, Result<CallSignalWireData>> {
            Box::pin(async { bail!("unused") })
        }

        fn send_signal<'a>(
            &'a self,
            _sig: CallSignalCode,
            _peer_id: &'a str,
            _call_id: u32,
            _sess_id: &'a str,
            _is_muted: bool,
            _is_camera_enabled: bool,
            _is_ending: bool,
            _ext: ExtendData,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }

        fn reject_busy<'a>(
            &'a self,
            _peer_id: &'a str,
            _call_id: u32,
            _sess_id: &'a str,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }

        fn log_end_call<'a>(
            &'a self,
            _peer_id: &'a str,
            _call_id: u32,
            _sess_id: &'a str,
            _duration_secs: u64,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }

        fn ack_hold<'a>(
            &'a self,
            _hold: bool,
            _peer_id: &'a str,
            _call_id: u32,
            _sess_id: &'a str,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async { Ok(()) })
        }

        fn group_join_sfu<'a>(
            &'a self,
            user_id: &'a str,
            call_id: u32,
            _host_call: &'a str,
            status: i32,
            _src_join_call: i32,
            _audio_state: i32,
            _video_state: i32,
            _data: Value,
        ) -> BoxFuture<'a, Result<()>> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("12043:{user_id}:{call_id}:{status}"));
            Box::pin(async { Ok(()) })
        }

        fn group_sharescreen_sfu<'a>(
            &'a self,
            user_id: &'a str,
            call_id: u32,
            _host_call: &'a str,
            status: i32,
            _audio_state: i32,
            _video_state: i32,
            _data: Value,
        ) -> BoxFuture<'a, Result<()>> {
            let mut fail = self.fail_next_sharescreen.lock().unwrap();
            if *fail {
                *fail = false;
                return Box::pin(async { bail!("simulated 12044 failure") });
            }
            self.calls
                .lock()
                .unwrap()
                .push(format!("12044:{user_id}:{call_id}:{status}"));
            Box::pin(async { Ok(()) })
        }

        fn request_sharescreen<'a>(
            &'a self,
            uid_to: &'a str,
            call_id: u32,
            status: i32,
        ) -> BoxFuture<'a, Result<()>> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("12064:{uid_to}:{call_id}:{status}"));
            Box::pin(async { Ok(()) })
        }
    }

    #[test]
    fn start_stop_and_idempotent_update_succeed() {
        let mut state = GroupScreenShareState::default();
        assert_eq!(state.active_sharer(), None);

        state.bind_call("g-1", 42);
        state
            .try_start_share("peer_a", Some("ss-1".into()))
            .unwrap();
        assert_eq!(state.active_sharer(), Some("peer_a"));
        assert_eq!(state.active_share_screen_id(), Some("ss-1"));

        state
            .try_start_share("peer_a", Some("ss-2".into()))
            .unwrap();
        assert_eq!(state.active_share_screen_id(), Some("ss-2"));

        state.stop_share("peer_a").unwrap();
        assert_eq!(state.active_sharer(), None);
        assert_eq!(state.active_share_screen_id(), None);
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
    fn rejects_empty_sharer_resets_on_call_switch_and_clears_on_teardown() {
        let mut state = GroupScreenShareState::default();
        assert_eq!(
            state.try_start_share("   ", None),
            Err(GroupScreenShareError::EmptySharerId)
        );
        state.bind_call("g-1", 10);
        state
            .try_start_share("peer_a", Some("ss-1".into()))
            .unwrap();

        state.bind_call("g-2", 20);
        assert_eq!(state.active_sharer(), None);
        assert_eq!(state.call_id(), Some(20));

        state.try_start_share("peer_b", None).unwrap();
        state.force_clear();
        assert_eq!(state.active_sharer(), None);
        assert_eq!(state.group_id(), None);
    }

    #[tokio::test]
    async fn call_manager_wires_12043_12044_12064_rollback_and_events() {
        let sink = Arc::new(RecordingSink {
            events: Mutex::new(Vec::new()),
        });
        let transport = Arc::new(MockGroupTransport::default());
        let mgr = CallManager::with_wiring(
            std::time::Duration::from_secs(5),
            std::time::Duration::from_secs(5),
            std::time::Duration::from_secs(2),
            CallAudioMode::Null,
            transport.clone(),
            None,
            sink.clone(),
        );

        mgr.join_group_call(GroupJoinSfuRequest {
            group_id: "g-1".into(),
            call_id: 700,
            user_id: "peer_a".into(),
            host_call: "host-1".into(),
            status: 1,
            src_join_call: 0,
            audio_state: 1,
            video_state: 0,
            data: Value::Null,
        })
        .await
        .unwrap();

        // Transport failure rolls back local state so no ghost sharer remains.
        *transport.fail_next_sharescreen.lock().unwrap() = true;
        let fail_res = mgr
            .start_group_screen_share(GroupScreenShareRequest {
                group_id: "g-1".into(),
                call_id: 700,
                sharer_id: "peer_a".into(),
                host_call: "host-1".into(),
                share_screen_id: Some("ss-fail".into()),
                audio_state: 1,
                video_state: 1,
                data: Value::Null,
            })
            .await;
        assert!(fail_res.is_err());
        assert_eq!(mgr.group_screen_share_snapshot().active_sharer_id, None);

        mgr.start_group_screen_share(GroupScreenShareRequest {
            group_id: "g-1".into(),
            call_id: 700,
            sharer_id: "peer_a".into(),
            host_call: "host-1".into(),
            share_screen_id: Some("ss-1".into()),
            audio_state: 1,
            video_state: 1,
            data: Value::Null,
        })
        .await
        .unwrap();

        // Conflicting peer is rejected before hitting 12044 transport.
        let conflict = mgr
            .start_group_screen_share(GroupScreenShareRequest {
                group_id: "g-1".into(),
                call_id: 700,
                sharer_id: "peer_b".into(),
                host_call: "host-1".into(),
                share_screen_id: Some("ss-2".into()),
                audio_state: 1,
                video_state: 1,
                data: Value::Null,
            })
            .await;
        assert!(conflict.is_err());
        assert_eq!(
            mgr.group_screen_share_snapshot()
                .active_sharer_id
                .as_deref(),
            Some("peer_a")
        );

        mgr.request_peer_screen_share("peer_b", 700, 1)
            .await
            .unwrap();

        // Incoming WS conflict emits conflict_sharer_id without dropping peer_a.
        let ws_conflict = mgr.handle_group_screen_share_event(GroupCallEvent::ScreenShareChanged {
            group_id: "g-1".into(),
            call_id: 700,
            sharer_id: "peer_c".into(),
            share_screen_id: Some("ss-3".into()),
            enabled: true,
        });
        assert!(matches!(
            ws_conflict,
            Err(GroupScreenShareError::AlreadySharing { .. })
        ));

        mgr.stop_group_screen_share(GroupScreenShareRequest {
            group_id: "g-1".into(),
            call_id: 700,
            sharer_id: "peer_a".into(),
            host_call: "host-1".into(),
            share_screen_id: None,
            audio_state: 1,
            video_state: 0,
            data: Value::Null,
        })
        .await
        .unwrap();
        assert_eq!(mgr.group_screen_share_snapshot().active_sharer_id, None);

        let recorded_calls = transport.calls.lock().unwrap().clone();
        assert_eq!(
            recorded_calls,
            vec![
                "12043:peer_a:700:1",
                "12044:peer_a:700:1",
                "12064:peer_b:700:1",
                "12044:peer_a:700:0",
            ]
        );

        let events = sink.events.lock().unwrap();
        assert!(events.iter().any(|ev| matches!(
            ev,
            CoreEvent::GroupScreenShareChanged {
                conflict_sharer_id: Some(id),
                active_sharer_id: Some(active),
                ..
            } if id == "peer_c" && active == "peer_a"
        )));
    }
}
