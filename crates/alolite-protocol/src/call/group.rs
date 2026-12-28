//! WIP: Group voice/video call signaling payload builders (`/api/voicecall/group/*`).
//!
//! Endpoint specs are already registered in `crate::registry::http_table`:
//! - `12434`: `/api/voicecall/group/request`
//! - `12439`: `/api/voicecall/group/ringring`
//! - `12043`: `/api/voicecall/group/join`

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::wire;

/// Normalized state for an in-progress group call (WIP).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GroupCallState {
    Idle,
    OutgoingRinging,
    IncomingRinging,
    Joined,
    Ending,
}

/// Basic payload builder for `/api/voicecall/group/ringring` (`12439`).
pub fn build_group_ring_ring_params(group_id: &str, call_id: u32, status: i32) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(status)),
    ])
}

/// Basic payload builder for `/api/voicecall/group/join` (`12043`).
pub fn build_group_join_params(group_id: &str, call_id: u32, is_video: bool) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        ("isVideo", Value::from(u8::from(is_video))),
    ])
}

/// Basic payload builder for `/api/voicecall/group/request` (`12434`).
pub fn build_group_request_params(
    group_id: &str,
    call_id: u32,
    member_ids: &[String],
    is_video: bool,
) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        (
            "members",
            Value::Array(
                member_ids
                    .iter()
                    .map(|id| Value::String(id.clone()))
                    .collect(),
            ),
        ),
        ("isVideo", Value::from(u8::from(is_video))),
    ])
}

/// Basic payload builder for `/api/voicecall/group/requestcall`.
pub fn build_group_request_call_params(group_id: &str, call_id: u32, is_video: bool) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        ("typeRequest", Value::from(if is_video { 3 } else { 1 })),
    ])
}

/// Basic payload builder for `/api/voicecall/group/finish`.
pub fn build_group_finish_params(group_id: &str, call_id: u32) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
    ])
}

/// Basic payload builder for `/api/voicecall/group/ping` (`12097`).
pub fn build_group_ping_params(group_id: &str, call_id: u32) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
    ])
}

/// Basic payload builder for `/api/voicecall/group/broadcast` (`12098`).
pub fn build_group_broadcast_params(group_id: &str, call_id: u32, data: Value) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        ("data", data),
    ])
}

/// Basic payload builder for `/api/voicecall/group/sharescreen` (`12044`).
pub fn build_group_sharescreen_params(group_id: &str, call_id: u32, enabled: bool) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        ("isShareScreen", Value::from(u8::from(enabled))),
    ])
}

/// Basic payload builder for `/api/voicecall/group/adduser` (`12435`).
pub fn build_group_add_user_params(group_id: &str, call_id: u32, user_ids: &[String]) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        (
            "members",
            Value::Array(
                user_ids
                    .iter()
                    .map(|id| Value::String(id.clone()))
                    .collect(),
            ),
        ),
    ])
}

/// Basic payload builder for `/api/voicecall/group/answer` (`12436`).
pub fn build_group_answer_params(group_id: &str, call_id: u32, status: i32) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(status)),
    ])
}

/// Basic payload builder for `/api/voicecall/group/cancel` (`12437`).
pub fn build_group_cancel_params(group_id: &str, call_id: u32) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
    ])
}

/// Basic payload builder for `/api/voicecall/group/endcall` (`12438`).
pub fn build_group_end_call_params(group_id: &str, call_id: u32) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
    ])
}

/// Basic payload builder for `/api/voicecall/group/state` (`12445`).
pub fn build_group_state_params(group_id: &str, call_id: u32) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
    ])
}

/// Basic payload builder for `/api/voicecall/group/notify` (`12447`).
pub fn build_group_notify_params(group_id: &str, call_id: u32, data: Value) -> Value {
    wire::obj(&[
        ("groupId", Value::String(group_id.to_string())),
        ("callId", Value::from(call_id)),
        ("data", data),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_call_payload_builders_produce_expected_fields() {
        let rr = build_group_ring_ring_params("g-123", 42, 0);
        assert_eq!(rr["groupId"], "g-123");
        assert_eq!(rr["callId"], 42);
        assert_eq!(rr["status"], 0);

        let join = build_group_join_params("g-123", 42, true);
        assert_eq!(join["groupId"], "g-123");
        assert_eq!(join["callId"], 42);
        assert_eq!(join["isVideo"], 1);

        let req = build_group_request_params("g-123", 42, &["u1".into(), "u2".into()], false);
        assert_eq!(req["groupId"], "g-123");
        assert_eq!(req["members"].as_array().unwrap().len(), 2);
        assert_eq!(req["isVideo"], 0);

        let req_call = build_group_request_call_params("g-123", 42, true);
        assert_eq!(req_call["typeRequest"], 3);

        let finish = build_group_finish_params("g-123", 42);
        assert_eq!(finish["callId"], 42);

        let ping = build_group_ping_params("g-123", 42);
        assert_eq!(ping["groupId"], "g-123");

        let bcast = build_group_broadcast_params("g-123", 42, Value::Bool(true));
        assert_eq!(bcast["data"], true);

        let share = build_group_sharescreen_params("g-123", 42, true);
        assert_eq!(share["isShareScreen"], 1);
    }

    #[test]
    fn group_call_state_serde_roundtrip() {
        for state in [
            GroupCallState::Idle,
            GroupCallState::OutgoingRinging,
            GroupCallState::IncomingRinging,
            GroupCallState::Joined,
            GroupCallState::Ending,
        ] {
            let encoded = serde_json::to_string(&state).unwrap();
            let decoded: GroupCallState = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, state);
        }
    }

    #[test]
    fn group_call_builders_cover_audio_video_and_edge_cases() {
        let audio_req_call = build_group_request_call_params("g-1", 100, false);
        assert_eq!(audio_req_call["typeRequest"], 1);

        let video_req = build_group_request_params("g-1", 100, &[], true);
        assert_eq!(video_req["members"].as_array().unwrap().len(), 0);
        assert_eq!(video_req["isVideo"], 1);

        let decline_rr = build_group_ring_ring_params("g-1", 100, 3);
        assert_eq!(decline_rr["status"], 3);

        let stop_share = build_group_sharescreen_params("g-1", 100, false);
        assert_eq!(stop_share["isShareScreen"], 0);

        let nested = serde_json::json!({"kind": "mute", "muted": true});
        let bcast = build_group_broadcast_params("g-1", 100, nested.clone());
        assert_eq!(bcast["data"], nested);
    }

    #[test]
    fn group_call_session_incoming_join_and_leave_lifecycle() {
        let mut s = GroupCallSession::new();
        assert_eq!(s.state(), GroupCallState::Idle);

        let eff = s.apply(GroupCallEvent::IncomingInvite {
            group_id: "g-9".into(),
            call_id: 777,
            is_video: true,
        });
        assert_eq!(s.state(), GroupCallState::IncomingRinging);
        assert_eq!(
            eff,
            vec![GroupCallEffect::StateChanged(
                GroupCallState::IncomingRinging
            )]
        );

        let join_eff = s.apply(GroupCallEvent::AcceptJoin);
        assert_eq!(s.state(), GroupCallState::Joined);
        assert_eq!(
            join_eff,
            vec![GroupCallEffect::StateChanged(GroupCallState::Joined)]
        );

        let leave_eff = s.apply(GroupCallEvent::Leave);
        assert_eq!(s.state(), GroupCallState::Idle);
        assert_eq!(
            leave_eff,
            vec![GroupCallEffect::StateChanged(GroupCallState::Idle)]
        );
        assert_eq!(s.group_id(), None);
        assert_eq!(s.call_id(), None);
    }
}

/// Events driving [`GroupCallSession`] (WIP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupCallEvent {
    IncomingInvite {
        group_id: String,
        call_id: u32,
        is_video: bool,
    },
    StartOutgoing {
        group_id: String,
        call_id: u32,
        is_video: bool,
    },
    AcceptJoin,
    Leave,
}

/// Side effects emitted by [`GroupCallSession::apply`] (WIP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupCallEffect {
    StateChanged(GroupCallState),
}

/// Minimal state machine for a single active group call (WIP).
#[derive(Debug, Clone)]
pub struct GroupCallSession {
    state: GroupCallState,
    group_id: Option<String>,
    call_id: Option<u32>,
    is_video: bool,
}

impl Default for GroupCallSession {
    fn default() -> Self {
        Self::new()
    }
}

impl GroupCallSession {
    pub fn new() -> Self {
        Self {
            state: GroupCallState::Idle,
            group_id: None,
            call_id: None,
            is_video: false,
        }
    }

    pub fn state(&self) -> GroupCallState {
        self.state
    }

    pub fn group_id(&self) -> Option<&str> {
        self.group_id.as_deref()
    }

    pub fn call_id(&self) -> Option<u32> {
        self.call_id
    }

    pub fn is_video(&self) -> bool {
        self.is_video
    }

    pub fn apply(&mut self, event: GroupCallEvent) -> Vec<GroupCallEffect> {
        match event {
            GroupCallEvent::IncomingInvite {
                group_id,
                call_id,
                is_video,
            } if self.state == GroupCallState::Idle => {
                self.state = GroupCallState::IncomingRinging;
                self.group_id = Some(group_id);
                self.call_id = Some(call_id);
                self.is_video = is_video;
                vec![GroupCallEffect::StateChanged(self.state)]
            }
            GroupCallEvent::StartOutgoing {
                group_id,
                call_id,
                is_video,
            } if self.state == GroupCallState::Idle => {
                self.state = GroupCallState::OutgoingRinging;
                self.group_id = Some(group_id);
                self.call_id = Some(call_id);
                self.is_video = is_video;
                vec![GroupCallEffect::StateChanged(self.state)]
            }
            GroupCallEvent::AcceptJoin if self.state == GroupCallState::IncomingRinging => {
                self.state = GroupCallState::Joined;
                vec![GroupCallEffect::StateChanged(self.state)]
            }
            GroupCallEvent::Leave if self.state != GroupCallState::Idle => {
                self.state = GroupCallState::Idle;
                self.group_id = None;
                self.call_id = None;
                self.is_video = false;
                vec![GroupCallEffect::StateChanged(self.state)]
            }
            _ => Vec::new(),
        }
    }
}
