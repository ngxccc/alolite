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
    }
}
