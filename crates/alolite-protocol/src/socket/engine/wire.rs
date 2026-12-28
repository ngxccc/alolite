//! WebSocket event DTO and wire envelope structs.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;

use super::super::codec::encode_frame;
use super::queue::WsQueueState;
use crate::registry::ws;
use crate::wire::{field_str, WireData};

#[derive(Debug, Clone)]
pub struct WsEvent {
    pub cmd: u16,
    pub sub_cmd: u8,
    pub version: u8,
    /// Decrypted body when possible, otherwise the raw envelope.
    pub payload: Value,
    pub ws_cursor_snapshot: Option<WsQueueState>,
}

impl WsEvent {
    pub fn is_voip_ish(&self) -> bool {
        matches!(
            self.cmd,
            ws::CTRL_PUSH_CTRL | ws::CTRL_ACTION | ws::CTRL_PULL_CTRL | ws::CTRL_PULL_VOIP
        )
    }

    pub fn is_chat_ish(&self) -> bool {
        matches!(
            self.cmd,
            ws::PUSH_MSG_1_1
                | ws::PUSH_MSG_GROUP
                | ws::PULL_MSG_1_1
                | ws::PULL_MSG_GROUP
                | ws::PULL_MSG_LEGACY_513
                | ws::E2EE_RECEIVE_GROUP_OFFLINE
                | ws::E2EE_VERIFY_MSG_515
                | ws::E2EE_SESSION_OFFLINE_WEB
                | ws::E2EE_OFFLINE_ACK_ONE_ONE
                | ws::PUSH_MISS_MSG
                | ws::GET_MSG
                | ws::CLEAR_UNREADS_1_1
                | ws::CLEAR_UNREADS_GROUP
        )
    }

    pub fn is_reaction_event(&self) -> bool {
        matches!(
            self.cmd,
            ws::CTRL_PUSH_REACT
                | ws::CTRL_PUSH_CLEAR_REACT
                | ws::CTRL_PULL_REACT
                | ws::CTRL_PULL_REACT_BIG_GR
        )
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct QueueEntryWireData {
    #[serde(rename = "cmd")]
    cmd: Option<Value>,
    #[serde(rename = "subCmd")]
    sub_cmd: Option<Value>,
}

impl QueueEntryWireData {
    fn pair(&self) -> Option<(u16, u8)> {
        let cmd = self.cmd.as_ref().and_then(Value::as_u64)?;
        let sub = self.sub_cmd.as_ref().and_then(Value::as_u64).unwrap_or(0);
        Some((cmd as u16, sub as u8))
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct SocketFrameWireData {
    #[serde(rename = "encrypt")]
    encrypt: Option<Value>,
    #[serde(rename = "error_code")]
    error_code: Option<Value>,
    #[serde(rename = "key")]
    key: Option<Value>,
    #[serde(rename = "data")]
    data: Option<Value>,
}

impl fmt::Debug for SocketFrameWireData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SocketFrameWireData")
            .field("encrypt", &self.encrypt)
            .field("error_code", &self.error_code)
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .field("data_present", &self.data.is_some())
            .finish()
    }
}

impl SocketFrameWireData {
    pub(super) fn encrypt(&self) -> u8 {
        self.encrypt.as_ref().and_then(Value::as_u64).unwrap_or(0) as u8
    }

    pub(super) fn error_code(&self) -> Option<i64> {
        self.error_code.as_ref().and_then(Value::as_i64)
    }

    pub(super) fn cipher_key(&self) -> Option<&str> {
        self.key
            .as_ref()
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty())
    }

    pub(super) fn raw_data(&self) -> &str {
        self.raw_data_opt().unwrap_or_default()
    }

    pub(super) fn raw_data_opt(&self) -> Option<&str> {
        self.data.as_ref().and_then(Value::as_str)
    }

    pub(super) fn data_value(&self) -> Option<&Value> {
        self.data.as_ref().filter(|v| !v.is_string())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct AuthDataWireData {
    #[serde(rename = "ctrl_qCmds")]
    ctrl_q_cmds: Option<Value>,
    #[serde(rename = "qCmds")]
    q_cmds: Option<Value>,
}

impl AuthDataWireData {
    // Pulling a queue not owned by this shard (e.g. `604_0`) closes the socket with `3002 NOT_FOUND_WORKER`,
    // so only pull server-listed queues unless `force_voip_queue` asks for `604_0`.
    pub(super) fn queues(&self, force_voip_queue: bool) -> Vec<(u16, u8)> {
        let mut out: Vec<(u16, u8)> = Vec::new();
        for field in [&self.ctrl_q_cmds, &self.q_cmds] {
            if let Some(arr) = field.as_ref().and_then(Value::as_array) {
                for item in arr {
                    if let Some(pair) = QueueEntryWireData::from_value(item).pair() {
                        if !out.contains(&pair) {
                            out.push(pair);
                        }
                    }
                }
            }
        }
        if force_voip_queue && !out.iter().any(|(c, _)| *c == ws::CTRL_PULL_VOIP) {
            out.push((ws::CTRL_PULL_VOIP, 0));
        }
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct HasMsgDataWireData {
    #[serde(rename = "queueId")]
    queue_id: Option<Value>,
    #[serde(rename = "ids")]
    ids: Option<Value>,
}

impl HasMsgDataWireData {
    pub(super) fn into_parts(self) -> Option<(Value, Value)> {
        Some((self.queue_id?, self.ids?))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct PullPayloadDataWireData {
    #[serde(rename = "more")]
    more: Option<Value>,
    #[serde(rename = "lastActionId")]
    last_action_id: Option<Value>,
    #[serde(rename = "resetLastActionId")]
    reset_last_action_id: Option<Value>,
    #[serde(rename = "queueStatus")]
    queue_status: Option<Value>,
}

impl PullPayloadDataWireData {
    pub(super) fn has_more(&self) -> bool {
        self.more.as_ref().and_then(Value::as_i64) == Some(1)
    }

    pub(super) fn reset_last_action_id(&self) -> Option<String> {
        field_str(self.reset_last_action_id.as_ref())
    }

    pub(super) fn last_action_id_str(&self) -> Option<String> {
        field_str(self.last_action_id.as_ref())
    }

    pub(super) fn queue_status_map(&self) -> Option<&serde_json::Map<String, Value>> {
        self.queue_status.as_ref().and_then(Value::as_object)
    }

    pub(super) fn next_pull_cursor(&self, qkey: &str) -> (Value, Value) {
        let queue_entry = self.queue_status_map().and_then(|qs| qs.get(qkey));
        let last_id = self
            .last_action_id
            .as_ref()
            .or_else(|| queue_entry.and_then(|e| e.get("lastId")))
            .cloned()
            .unwrap_or_else(|| json!(1));
        let pre_ids = queue_entry
            .and_then(|e| e.get("ids"))
            .cloned()
            .unwrap_or_else(|| json!([]));
        (last_id, pre_ids)
    }
}

pub(super) fn encode_pull_frame(
    cmd: u16,
    sub_cmd: u8,
    first: bool,
    req_id: &str,
    last_id: Value,
    pre_ids: Value,
) -> Vec<u8> {
    let data = json!({
        "first": first,
        "reqId": req_id,
        "lastId": last_id,
        "preIds": pre_ids,
    });
    encode_frame(cmd, sub_cmd, 1, Some(&data))
}
