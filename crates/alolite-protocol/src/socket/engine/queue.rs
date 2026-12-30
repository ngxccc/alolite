//! Persisted WebSocket offline pull queue cursors and mutex-backed cursor store.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Mutex as StdMutex;

use super::wire::PullPayloadDataWireData;
use crate::messaging::polling::state::QueueStatusEntryWireData;
use crate::messaging::polling::QueueCursor;
use crate::registry::ws;
use crate::wire::WireData;

/// Persisted per-queue offline pull cursors keyed by `"{cmd}_{sub_cmd}"`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct WsQueueState {
    #[serde(default)]
    pub queues: BTreeMap<String, QueueCursor>,
}

impl WsQueueState {
    /// Returns `(lastId, preIds)` for a pull frame, defaulting to `(1, [])` when `last_id <= 1`.
    pub fn cursor_for(&self, cmd: u16, sub_cmd: u8) -> (Value, Value) {
        let qkey = format!("{cmd}_{sub_cmd}");
        if let Some(entry) = self.queues.get(&qkey) {
            if entry.last_id.parse::<u128>().unwrap_or(0) > 1 {
                return (Value::String(entry.last_id.clone()), json!(entry.ids));
            }
        }
        (json!(1), json!([]))
    }

    fn advance_queue(
        &mut self,
        qkey: &str,
        new_last_id: Option<&str>,
        new_ids: Option<&[Value]>,
    ) -> bool {
        let entry = self
            .queues
            .entry(qkey.to_string())
            .or_insert_with(|| QueueCursor {
                last_id: "1".into(),
                ids: Vec::new(),
            });
        let mut changed = false;

        if let Some(lid) = new_last_id {
            let new_num = lid.parse::<u128>().unwrap_or(0);
            let cur_num = entry.last_id.parse::<u128>().unwrap_or(0);
            if new_num > 1 && new_num > cur_num {
                entry.last_id = lid.to_string();
                changed = true;
            }
        }

        if let Some(ids_arr) = new_ids {
            if !ids_arr.is_empty() {
                let max_lid = if entry.last_id.parse::<u128>().unwrap_or(0) > 1 {
                    entry.last_id.parse::<u128>().unwrap_or(u128::MAX)
                } else {
                    u128::MAX
                };
                let mut parsed: Vec<String> = ids_arr
                    .iter()
                    .filter_map(|v| match v {
                        Value::String(s) if !s.is_empty() => Some(s.clone()),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                    .filter(|s| s.parse::<u128>().map(|n| n <= max_lid).unwrap_or(true))
                    .collect();
                if !parsed.is_empty() {
                    parsed.sort_by_key(|s| std::cmp::Reverse(s.parse::<u128>().unwrap_or(0)));
                    parsed.dedup();
                    parsed.truncate(10);
                    parsed.reverse();
                    if entry.ids != parsed {
                        entry.ids = parsed;
                        changed = true;
                    }
                }
            }
        }

        changed
    }

    pub fn update_from_payload(&mut self, cmd: u16, sub_cmd: u8, payload: &Value) -> bool {
        let data_node = unwrap_object_data(payload);
        let wire = PullPayloadDataWireData::from_value(data_node);
        let qkey_self = format!("{cmd}_{sub_cmd}");

        if let Some(reset_id) = wire.reset_last_action_id() {
            if reset_id.parse::<u128>().unwrap_or(0) > 1 {
                let entry = self.queues.entry(qkey_self).or_insert_with(|| QueueCursor {
                    last_id: "1".into(),
                    ids: Vec::new(),
                });
                if entry.last_id != reset_id || !entry.ids.is_empty() {
                    entry.last_id = reset_id;
                    entry.ids.clear();
                    return true;
                }
                return false;
            }
        }

        let mut changed = false;
        if let Some(qs) = wire.queue_status_map() {
            for (qkey, qval) in qs {
                let entry = QueueStatusEntryWireData::from_value(qval);
                let lid = entry.last_id();
                let ids = entry.ids();
                if self.advance_queue(qkey, lid.as_deref(), Some(ids)) {
                    changed = true;
                }
            }
        }

        let is_pull_queue = !matches!(
            cmd,
            ws::AUTHEN | ws::PING | ws::PING_ACTIVE | ws::PUSH_MSG_1_1 | ws::PUSH_MSG_GROUP
        );
        if is_pull_queue {
            if let Some(lai) = wire.last_action_id_str() {
                if self.advance_queue(&qkey_self, Some(&lai), None) {
                    changed = true;
                }
            }
        }

        changed
    }
}

pub(in crate::socket) trait QueueCursorStore {
    fn cursors_for(&self, queues: &[(u16, u8)]) -> Vec<(Value, Value)>;
    fn update_from_payload(&self, cmd: u16, sub_cmd: u8, payload: &Value) -> Option<WsQueueState>;
}

impl QueueCursorStore for StdMutex<WsQueueState> {
    fn cursors_for(&self, queues: &[(u16, u8)]) -> Vec<(Value, Value)> {
        let st = self.lock().unwrap_or_else(|e| e.into_inner());
        queues
            .iter()
            .map(|&(cmd, sub_cmd)| st.cursor_for(cmd, sub_cmd))
            .collect()
    }

    fn update_from_payload(&self, cmd: u16, sub_cmd: u8, payload: &Value) -> Option<WsQueueState> {
        let mut st = self.lock().unwrap_or_else(|e| e.into_inner());
        st.update_from_payload(cmd, sub_cmd, payload)
            .then(|| st.clone())
    }
}

// Preserves outer queueStatus/lastActionId when an inner `data.data` field is a string or array.
fn unwrap_object_data(payload: &Value) -> &Value {
    let mut node = payload.get("data").unwrap_or(payload);
    if let Some(inner) = node.get("data").filter(|v| v.is_object()) {
        node = inner;
    }
    node
}
