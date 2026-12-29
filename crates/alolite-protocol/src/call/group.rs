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

impl GroupCallState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::OutgoingRinging => "outgoing_ringing",
            Self::IncomingRinging => "incoming_ringing",
            Self::Joined => "joined",
            Self::Ending => "ending",
        }
    }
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

/// Wire-accurate payload builder for `/api/voicecall/group/join` (`12043`).
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors upstream 12043 group join wire payload fields"
)]
pub fn build_group_join_sfu_params(
    user_id: &str,
    call_id: u32,
    host_call: &str,
    status: i32,
    src_join_call: i32,
    audio_state: i32,
    video_state: i32,
    data: Value,
) -> Value {
    wire::obj(&[
        ("userId", Value::String(user_id.to_string())),
        ("callId", Value::from(call_id)),
        ("hostCall", Value::String(host_call.to_string())),
        ("status", Value::from(status)),
        ("srcJoinCall", Value::from(src_join_call)),
        ("audiostate", Value::from(audio_state)),
        ("videostate", Value::from(video_state)),
        ("data", data),
    ])
}

/// Wire-accurate payload builder for `/api/voicecall/group/sharescreen` (`12044`).
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors upstream 12044 group sharescreen wire payload fields"
)]
pub fn build_group_sharescreen_sfu_params(
    user_id: &str,
    call_id: u32,
    host_call: &str,
    status: i32,
    audio_state: i32,
    video_state: i32,
    data: Value,
) -> Value {
    wire::obj(&[
        ("userId", Value::String(user_id.to_string())),
        ("callId", Value::from(call_id)),
        ("hostCall", Value::String(host_call.to_string())),
        ("status", Value::from(status)),
        ("audiostate", Value::from(audio_state)),
        ("videostate", Value::from(video_state)),
        ("data", data),
    ])
}

/// Wire-accurate payload builder for `/api/voicecall/requestsharescreen` (`12064`).
pub fn build_request_sharescreen_params(uid_to: &str, call_id: u32, status: i32) -> Value {
    wire::obj(&[
        ("uidTo", Value::String(uid_to.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(status)),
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
    ScreenShareChanged {
        group_id: String,
        call_id: u32,
        sharer_id: String,
        share_screen_id: Option<String>,
        enabled: bool,
    },
    ParticipantJoined {
        group_id: String,
        call_id: u32,
        user_id: String,
        display_name: Option<String>,
        muted: bool,
        video_enabled: bool,
    },
    ParticipantLeft {
        group_id: String,
        call_id: u32,
        user_id: String,
    },
    ParticipantStateChanged {
        group_id: String,
        call_id: u32,
        user_id: String,
        muted: bool,
        video_enabled: bool,
    },
    Leave {
        call_id: Option<u32>,
    },
}

/// Side effects emitted by [`GroupCallSession::apply`] (WIP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupCallEffect {
    StateChanged(GroupCallState),
}

impl GroupCallEvent {
    /// Parses a normalized group call event from a WS/poll JSON payload (WIP).
    pub fn from_ws_value(value: &Value) -> Option<Self> {
        let act = value.get("act").and_then(Value::as_str)?;
        let data = value.get("data").unwrap_or(value);
        let group_id = data
            .get("groupId")
            .and_then(Value::as_str)
            .map(str::to_string);
        let call_id = data
            .get("callId")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok());
        let is_video = data
            .get("isVideo")
            .and_then(Value::as_u64)
            .is_some_and(|v| v != 0);
        match act {
            "request" | "requestcall" => Some(Self::IncomingInvite {
                group_id: group_id?,
                call_id: call_id?,
                is_video,
            }),
            "sharescreen" => {
                let sharer_id = data
                    .get("userId")
                    .or_else(|| data.get("sharerId"))
                    .and_then(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    })?;
                let share_screen_id = data
                    .get("shareScreenId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string);
                let enabled = data
                    .get("isShareScreen")
                    .or_else(|| data.get("status"))
                    .and_then(Value::as_i64)
                    .is_some_and(|v| v != 0);
                Some(Self::ScreenShareChanged {
                    group_id: group_id?,
                    call_id: call_id?,
                    sharer_id,
                    share_screen_id,
                    enabled,
                })
            }
            "join" | "adduser" => {
                let user_id = data
                    .get("userId")
                    .or_else(|| data.get("uid"))
                    .and_then(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    })?;
                let display_name = data
                    .get("displayName")
                    .or_else(|| data.get("name"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string);
                let muted = data
                    .get("muted")
                    .and_then(Value::as_bool)
                    .unwrap_or_else(|| {
                        data.get("audiostate")
                            .and_then(Value::as_i64)
                            .is_some_and(|v| v == 0)
                    });
                let video_enabled = data
                    .get("videoEnabled")
                    .and_then(Value::as_bool)
                    .unwrap_or_else(|| {
                        data.get("videostate")
                            .and_then(Value::as_i64)
                            .is_some_and(|v| v != 0)
                    });
                Some(Self::ParticipantJoined {
                    group_id: group_id?,
                    call_id: call_id?,
                    user_id,
                    display_name,
                    muted,
                    video_enabled,
                })
            }
            "leave" | "removeuser" => {
                let user_id = data
                    .get("userId")
                    .or_else(|| data.get("uid"))
                    .and_then(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    })?;
                Some(Self::ParticipantLeft {
                    group_id: group_id?,
                    call_id: call_id?,
                    user_id,
                })
            }
            "state" | "notify" => {
                let user_id = data
                    .get("userId")
                    .or_else(|| data.get("uid"))
                    .and_then(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    })?;
                let muted = data
                    .get("muted")
                    .and_then(Value::as_bool)
                    .unwrap_or_else(|| {
                        data.get("audiostate")
                            .and_then(Value::as_i64)
                            .is_some_and(|v| v == 0)
                    });
                let video_enabled = data
                    .get("videoEnabled")
                    .and_then(Value::as_bool)
                    .unwrap_or_else(|| {
                        data.get("videostate")
                            .and_then(Value::as_i64)
                            .is_some_and(|v| v != 0)
                    });
                Some(Self::ParticipantStateChanged {
                    group_id: group_id?,
                    call_id: call_id?,
                    user_id,
                    muted,
                    video_enabled,
                })
            }
            "endcall" | "cancel" | "finish" => Some(Self::Leave { call_id }),
            _ => None,
        }
    }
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
            GroupCallEvent::AcceptJoin
                if matches!(
                    self.state,
                    GroupCallState::IncomingRinging | GroupCallState::OutgoingRinging
                ) =>
            {
                self.state = GroupCallState::Joined;
                vec![GroupCallEffect::StateChanged(self.state)]
            }
            GroupCallEvent::Leave { call_id }
                if self.state != GroupCallState::Idle
                    && call_id.is_none_or(|id| self.call_id == Some(id)) =>
            {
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

#[cfg(test)]
#[path = "group_tests.rs"]
mod tests;

async fn post_group_cmd(
    session: &crate::session::Session,
    cmd_id: u32,
    params: Value,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    let spec = crate::registry::lookup_command(cmd_id)
        .ok_or_else(|| anyhow::anyhow!("missing group voicecall command {cmd_id}"))?;
    super::signaling::get_voicecall(session, spec, params, true).await
}

pub async fn group_request(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    member_ids: &[String],
    is_video: bool,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(
        session,
        12434,
        build_group_request_params(group_id, call_id, member_ids, is_video),
    )
    .await
}

pub async fn group_add_user(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    user_ids: &[String],
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(
        session,
        12435,
        build_group_add_user_params(group_id, call_id, user_ids),
    )
    .await
}

pub async fn group_answer(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    status: i32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(
        session,
        12436,
        build_group_answer_params(group_id, call_id, status),
    )
    .await
}

pub async fn group_cancel(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(session, 12437, build_group_cancel_params(group_id, call_id)).await
}

pub async fn group_end_call(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(
        session,
        12438,
        build_group_end_call_params(group_id, call_id),
    )
    .await
}

pub async fn group_ring_ring(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    status: i32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(
        session,
        12439,
        build_group_ring_ring_params(group_id, call_id, status),
    )
    .await
}

pub async fn group_join(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    is_video: bool,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    super::signaling::get_voicecall(
        session,
        crate::registry::voice_call::GROUP_JOIN,
        build_group_join_params(group_id, call_id, is_video),
        true,
    )
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "mirrors upstream 12043 group join wire payload fields"
)]
pub async fn group_join_sfu(
    session: &crate::session::Session,
    user_id: &str,
    call_id: u32,
    host_call: &str,
    status: i32,
    src_join_call: i32,
    audio_state: i32,
    video_state: i32,
    data: Value,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    super::signaling::get_voicecall(
        session,
        crate::registry::voice_call::GROUP_JOIN,
        build_group_join_sfu_params(
            user_id,
            call_id,
            host_call,
            status,
            src_join_call,
            audio_state,
            video_state,
            data,
        ),
        true,
    )
    .await
}

pub async fn group_sharescreen(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    enabled: bool,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    super::signaling::get_voicecall(
        session,
        crate::registry::voice_call::GROUP_SHARE_SCREEN,
        build_group_sharescreen_params(group_id, call_id, enabled),
        true,
    )
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "mirrors upstream 12044 group sharescreen wire payload fields"
)]
pub async fn group_sharescreen_sfu(
    session: &crate::session::Session,
    user_id: &str,
    call_id: u32,
    host_call: &str,
    status: i32,
    audio_state: i32,
    video_state: i32,
    data: Value,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    super::signaling::get_voicecall(
        session,
        crate::registry::voice_call::GROUP_SHARE_SCREEN,
        build_group_sharescreen_sfu_params(
            user_id,
            call_id,
            host_call,
            status,
            audio_state,
            video_state,
            data,
        ),
        true,
    )
    .await
}

pub async fn request_sharescreen(
    session: &crate::session::Session,
    uid_to: &str,
    call_id: u32,
    status: i32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    super::signaling::get_voicecall(
        session,
        crate::registry::voice_call::REQUEST_SHARE_SCREEN,
        build_request_sharescreen_params(uid_to, call_id, status),
        true,
    )
    .await
}

pub async fn group_state(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(session, 12445, build_group_state_params(group_id, call_id)).await
}

pub async fn group_finish(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(session, 12446, build_group_finish_params(group_id, call_id)).await
}

pub async fn group_notify(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    data: Value,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(
        session,
        12447,
        build_group_notify_params(group_id, call_id, data),
    )
    .await
}

pub async fn group_ping(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(session, 12097, build_group_ping_params(group_id, call_id)).await
}

pub async fn group_broadcast(
    session: &crate::session::Session,
    group_id: &str,
    call_id: u32,
    data: Value,
) -> anyhow::Result<super::signaling::CallSignalWireData> {
    post_group_cmd(
        session,
        12098,
        build_group_broadcast_params(group_id, call_id, data),
    )
    .await
}
