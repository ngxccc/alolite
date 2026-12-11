use serde_json::Value;

use super::merge::{merge_group_history, merge_previews};
use crate::protocol::messaging::threads::Thread;
use crate::protocol::wire::pick_str;

#[derive(Debug, Clone)]
pub struct PollBatch {
    pub more: bool,
    pub has_reset: bool,
    pub sync_controls: Vec<crate::protocol::sync::MobileSyncControlEvent>,
    pub mute_events: Vec<crate::protocol::messaging::unread::MuteControlEvent>,
    pub hidden_chat_events: Vec<crate::protocol::messaging::threads::HiddenChatControlEvent>,
    pub pinned_events: Vec<crate::protocol::messaging::threads::PinnedControlEvent>,
    pub archived_chat_events: Vec<crate::protocol::messaging::threads::ArchivedChatControlEvent>,
    pub poll_updates: Vec<crate::protocol::messaging::PollRealtimeUpdate>,
    pub has_alias_sync: bool,
    pub has_label_sync: bool,
    raw: Value,
}

impl PollBatch {
    pub fn from_wire(raw: Value, now_unix: i64) -> Self {
        let data_node = raw.get("data").unwrap_or(&raw);
        let more = data_node.get("more").and_then(Value::as_i64).unwrap_or(0) != 0;
        let has_reset =
            pick_str(data_node, &["resetLastActionId"]).is_some_and(|r| r != "0" && !r.is_empty());
        let sync_controls = crate::protocol::sync::extract_mobile_sync_controls(data_node);
        let mute_events =
            crate::protocol::messaging::unread::extract_mute_controls(data_node, now_unix);
        let hidden_chat_events =
            crate::protocol::messaging::threads::extract_hidden_chat_controls(data_node);
        let pinned_events = crate::protocol::messaging::threads::extract_pinned_controls(data_node);
        let archived_chat_events =
            crate::protocol::messaging::threads::extract_archived_chat_controls(data_node);
        let poll_updates =
            crate::protocol::messaging::polls::extract_poll_realtime_updates(data_node);
        let has_alias_sync = crate::protocol::social::aliases::extract_alias_sync_signal(data_node);
        let has_label_sync =
            crate::protocol::messaging::threads::labels::extract_label_sync_signal(data_node);
        Self {
            more,
            has_reset,
            sync_controls,
            mute_events,
            hidden_chat_events,
            pinned_events,
            archived_chat_events,
            poll_updates,
            has_alias_sync,
            has_label_sync,
            raw,
        }
    }

    pub fn merge_into(&self, threads: &mut Vec<Thread>) {
        merge_previews(threads, &self.raw);
    }

    pub fn merge_read_points_into(&self, threads: &mut [Thread]) {
        if let Some(data_node) = self.raw.get("data") {
            crate::protocol::messaging::unread::merge_read_points(threads, data_node);
        }
    }

    pub fn raw_value(&self) -> &Value {
        &self.raw
    }

    /// Returns `false` for empty idle poll responses that carry only cursor metadata
    /// and empty arrays/objects, avoiding unnecessary SQLite unread scans and thread cloning.
    pub fn may_have_thread_updates(&self) -> bool {
        if self.has_reset {
            return true;
        }
        let data = self.raw.get("data").unwrap_or(&self.raw);
        let Some(obj) = data.as_object() else {
            return !data.is_null();
        };
        obj.iter().any(|(k, v)| {
            if matches!(
                k.as_str(),
                "more" | "lastActionId" | "lastActionIdOther" | "queueStatus" | "resetLastActionId"
            ) {
                return false;
            }
            match v {
                Value::Array(arr) => !arr.is_empty(),
                Value::Object(map) => !map.is_empty(),
                _ => false,
            }
        })
    }
}

#[derive(Debug, Clone)]
pub struct LastMsgsBatch {
    raw: Value,
}

impl LastMsgsBatch {
    pub fn new(raw: Value) -> Self {
        Self { raw }
    }

    pub fn merge_into(&self, threads: &mut Vec<Thread>) {
        merge_previews(threads, &self.raw);
    }

    pub fn merge_read_points_into(&self, threads: &mut [Thread]) {
        let data_node = self.raw.get("data").unwrap_or(&self.raw);
        crate::protocol::messaging::unread::merge_read_points(threads, data_node);
    }

    pub fn raw_value(&self) -> &Value {
        &self.raw
    }
}

#[derive(Debug, Clone)]
pub struct CloudMessagesPage {
    pub has_more: bool,
    pub last_msg_id: Option<String>,
    raw: Value,
}

impl CloudMessagesPage {
    pub fn from_wire(raw: Value) -> Self {
        let data_node = raw
            .pointer("/data/data")
            .or_else(|| raw.get("data"))
            .unwrap_or(&raw);
        let has_more = data_node
            .get("hasMore")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            != 0;
        let last_msg_id = data_node
            .get("lastMsgId")
            .and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .filter(|s| !s.is_empty() && s != "0" && s.chars().all(|c| c.is_ascii_digit()));
        Self {
            has_more,
            last_msg_id,
            raw,
        }
    }

    pub fn merge_into_thread(&self, thread: &mut Thread) {
        merge_group_history(thread, &self.raw);
    }

    pub fn merge_into_threads(&self, threads: &mut Vec<Thread>) {
        merge_previews(threads, &self.raw);
    }

    pub fn raw_value(&self) -> &Value {
        &self.raw
    }
}
