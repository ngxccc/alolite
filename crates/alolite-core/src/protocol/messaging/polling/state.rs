use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::session::push_urlencoded;
use crate::protocol::wire::{field_str, pick_str, WireData};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QueueCursor {
    #[serde(rename = "lastId")]
    pub last_id: String,
    pub ids: Vec<String>,
}

fn advance_action_id(slot: &mut String, candidate: &str) {
    let na = slot.parse::<u128>().unwrap_or(0);
    let nb = candidate.parse::<u128>().unwrap_or(0);
    if nb >= na && nb > 0 {
        if slot != candidate {
            slot.clear();
            slot.push_str(candidate);
        }
    } else if na == 0 && slot != "1" {
        slot.clear();
        slot.push('1');
    }
}

fn select_recent_queue_ids<'a, I>(candidates: I, max_lid: u128) -> Vec<String>
where
    I: IntoIterator<Item = Cow<'a, str>>,
{
    let mut parsed: Vec<(u128, Cow<'a, str>)> = candidates
        .into_iter()
        .filter_map(|s| {
            if s.is_empty() {
                return None;
            }
            match s.parse::<u128>() {
                Ok(n) if n <= max_lid => Some((n, s)),
                Ok(_) => None,
                Err(_) => Some((0, s)),
            }
        })
        .collect();
    if parsed.is_empty() {
        return Vec::new();
    }
    parsed.sort_by_key(|(num, _)| std::cmp::Reverse(*num));
    parsed.dedup_by(|a, b| a.1 == b.1);
    parsed.truncate(10);
    parsed.reverse();
    parsed.into_iter().map(|(_, s)| s.into_owned()).collect()
}

/// One `queueStatus` entry; confirmed `ids` are clamped to `lastId` so stale queues never jump.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueStatusEntryWireData {
    #[serde(rename = "lastId")]
    pub last_id: Option<Value>,
    #[serde(rename = "ids")]
    pub ids: Option<Vec<Value>>,
}

impl QueueStatusEntryWireData {
    pub fn last_id(&self) -> Option<String> {
        field_str(self.last_id.as_ref())
    }

    pub fn ids(&self) -> &[Value] {
        self.ids.as_deref().unwrap_or_default()
    }
}

/// Tracks all numeric `queueStatus` keys (including queue `16` for `groupMsgs`) so group cursors advance monotonically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollState {
    pub last_action_id: String,
    pub last_action_id_other: String,
    pub queues: BTreeMap<String, QueueCursor>,
}

impl Default for PollState {
    fn default() -> Self {
        let mut queues = BTreeMap::new();
        for qid in ["1", "2", "3"] {
            queues.insert(
                qid.to_string(),
                QueueCursor {
                    last_id: "1".into(),
                    ids: Vec::new(),
                },
            );
        }
        Self {
            last_action_id: "1".into(),
            last_action_id_other: "1".into(),
            queues,
        }
    }
}

impl PollState {
    pub fn encode_params(&self) -> String {
        use base64::Engine;
        let q_json = serde_json::to_string(&self.queues).unwrap_or_else(|_| "{}".into());
        let b64 = base64::engine::general_purpose::STANDARD.encode(q_json.as_bytes());
        let mut out = String::with_capacity(
            self.last_action_id.len() + self.last_action_id_other.len() + b64.len() + 16,
        );
        out.push_str(&self.last_action_id);
        out.push(',');
        out.push_str(&self.last_action_id_other);
        out.push(',');
        push_urlencoded(&mut out, &b64);
        out.push_str("%2C1");
        out
    }

    pub fn update_from_response(&mut self, resp: &Value) {
        let mut data_node = resp.get("data").unwrap_or(resp);
        if let Some(inner) = data_node.get("data").filter(|v| v.is_object()) {
            data_node = inner;
        }
        if let Some(reset_id) = pick_str(data_node, &["resetLastActionId"]) {
            if reset_id != "0" && reset_id.parse::<u128>().unwrap_or(0) > 0 {
                self.last_action_id = reset_id.clone();
                self.last_action_id_other = "1".into();
                for (qid, q) in self.queues.iter_mut() {
                    if matches!(qid.as_str(), "1" | "2" | "3" | "7" | "8")
                        || q.last_id == "1"
                        || q.last_id.len() == reset_id.len()
                    {
                        q.last_id = reset_id.clone();
                        q.ids.clear();
                    }
                }
                if data_node
                    .get("queueStatus")
                    .and_then(Value::as_object)
                    .is_none()
                {
                    return;
                }
            }
        }
        if let Some(lai) = pick_str(data_node, &["lastActionId"]) {
            if lai != "0" {
                advance_action_id(&mut self.last_action_id, &lai);
            }
        }
        if let Some(laio) = pick_str(data_node, &["lastActionIdOther"]) {
            if laio != "0" {
                advance_action_id(&mut self.last_action_id_other, &laio);
            }
        }
        if let Some(qs) = data_node.get("queueStatus").and_then(Value::as_object) {
            for (qid, qval) in qs {
                if qid.is_empty() || !qid.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                let entry = self
                    .queues
                    .entry(qid.clone())
                    .or_insert_with(|| QueueCursor {
                        last_id: "1".into(),
                        ids: Vec::new(),
                    });
                let wire = QueueStatusEntryWireData::from_value(qval);
                if let Some(lid) = wire.last_id() {
                    if lid != "0" {
                        advance_action_id(&mut entry.last_id, &lid);
                    }
                }
                let ids_arr = wire.ids();
                if !ids_arr.is_empty() {
                    let max_lid = entry.last_id.parse::<u128>().unwrap_or(u128::MAX);
                    let new_ids = select_recent_queue_ids(
                        ids_arr.iter().filter_map(|v| match v {
                            Value::String(s) if !s.is_empty() => Some(Cow::Borrowed(s.as_str())),
                            Value::Number(n) => Some(Cow::Owned(n.to_string())),
                            _ => None,
                        }),
                        max_lid,
                    );
                    if !new_ids.is_empty() {
                        entry.ids = new_ids;
                    }
                }
            }
        }
    }

    /// Merges `incoming` cursors monotonically so concurrent `refresh_threads` and `poll_once`
    /// never regress `last_action_id`, `last_action_id_other`, or per-queue cursors (`INV-6`).
    pub fn merge_monotonic(&mut self, incoming: &PollState) {
        advance_action_id(&mut self.last_action_id, &incoming.last_action_id);
        advance_action_id(
            &mut self.last_action_id_other,
            &incoming.last_action_id_other,
        );
        for (qid, inc_q) in &incoming.queues {
            match self.queues.get_mut(qid) {
                Some(cur_q) => {
                    advance_action_id(&mut cur_q.last_id, &inc_q.last_id);
                    if !inc_q.ids.is_empty() {
                        let max_lid = cur_q.last_id.parse::<u128>().unwrap_or(u128::MAX);
                        let merged = select_recent_queue_ids(
                            cur_q
                                .ids
                                .iter()
                                .chain(inc_q.ids.iter())
                                .map(|s| Cow::Borrowed(s.as_str())),
                            max_lid,
                        );
                        if !merged.is_empty() {
                            cur_q.ids = merged;
                        }
                    }
                }
                None => {
                    self.queues.insert(qid.clone(), inc_q.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use serde_json::json;

    #[test]
    fn poll_state_tracks_all_numeric_queue_status_keys_including_group_queue_16() {
        let mut ps = PollState::default();
        let encoded_initial = ps.encode_params();
        assert!(encoded_initial.starts_with("1,1,"));
        assert!(encoded_initial.ends_with("%2C1"));

        let ids_16: Vec<String> = (8_506_866_295_160_u64..=8_506_866_295_171_u64)
            .map(|n| n.to_string())
            .collect();
        let resp = json!({
            "data": {
                "lastActionId": "14762162497970",
                "lastActionIdOther": "14762162497970",
                "queueStatus": {
                    "1": { "lastId": "14762161929277", "ids": ["14762161929277"] },
                    "2": { "lastId": "1", "ids": [] },
                    "3": { "lastId": "1", "ids": [] },
                    "7": { "lastId": "14762162497970", "ids": [] },
                    "8": { "lastId": "14762162497970", "ids": [] },
                    "15": { "lastId": "1", "ids": [] },
                    "16": { "lastId": "8506866295171", "ids": ids_16 },
                    "ignored_non_numeric": { "lastId": "999", "ids": ["999"] }
                }
            }
        });
        ps.update_from_response(&resp);

        assert_eq!(ps.last_action_id, "14762162497970");
        assert_eq!(ps.queues.get("7").unwrap().last_id, "14762162497970");
        assert_eq!(ps.queues.get("8").unwrap().last_id, "14762162497970");
        assert!(ps.queues.contains_key("15"));
        let q16 = ps.queues.get("16").unwrap();
        assert_eq!(q16.last_id, "8506866295171");
        assert_eq!(q16.ids.len(), 10);
        assert_eq!(q16.ids.first().map(String::as_str), Some("8506866295162"));
        assert_eq!(q16.ids.last().map(String::as_str), Some("8506866295171"));
        assert!(!ps.queues.contains_key("ignored_non_numeric"));

        let encoded = ps.encode_params();
        let b64_enc = encoded
            .split(',')
            .nth(2)
            .unwrap()
            .strip_suffix("%2C1")
            .unwrap();
        let b64 = b64_enc
            .replace("%2B", "+")
            .replace("%2F", "/")
            .replace("%3D", "=");
        let decoded = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .unwrap(),
        )
        .unwrap();
        assert!(decoded.contains("\"16\""));
        assert!(decoded.contains("8506866295171"));
    }

    #[test]
    fn poll_state_reset_preserves_msg_id_queue_cursor() {
        let mut ps = PollState::default();
        ps.queues.insert(
            "16".to_string(),
            QueueCursor {
                last_id: "8506866295171".into(),
                ids: vec!["8506866295171".into()],
            },
        );
        let resp = json!({
            "data": {
                "resetLastActionId": "14762162497970"
            }
        });
        ps.update_from_response(&resp);

        assert_eq!(ps.last_action_id, "14762162497970");
        assert_eq!(ps.queues.get("1").unwrap().last_id, "14762162497970");
        assert_eq!(ps.queues.get("16").unwrap().last_id, "8506866295171");
    }

    #[test]
    fn merge_monotonic_never_regresses_cursors_and_merges_new_queues() {
        let mut current = PollState {
            last_action_id: "200".into(),
            last_action_id_other: "150".into(),
            queues: BTreeMap::from([
                (
                    "1".into(),
                    QueueCursor {
                        last_id: "200".into(),
                        ids: vec!["198".into(), "199".into(), "200".into()],
                    },
                ),
                (
                    "16".into(),
                    QueueCursor {
                        last_id: "5000".into(),
                        ids: vec!["4999".into(), "5000".into()],
                    },
                ),
            ]),
        };

        let stale = PollState {
            last_action_id: "100".into(),
            last_action_id_other: "120".into(),
            queues: BTreeMap::from([
                (
                    "1".into(),
                    QueueCursor {
                        last_id: "100".into(),
                        ids: vec!["99".into(), "100".into()],
                    },
                ),
                (
                    "7".into(),
                    QueueCursor {
                        last_id: "180".into(),
                        ids: vec!["180".into()],
                    },
                ),
            ]),
        };

        current.merge_monotonic(&stale);
        assert_eq!(current.last_action_id, "200"); // (INV-6)
        assert_eq!(current.last_action_id_other, "150"); // (INV-6)
        assert_eq!(current.queues.get("1").unwrap().last_id, "200"); // (INV-6)
        assert_eq!(current.queues.get("16").unwrap().last_id, "5000"); // (INV-6)
        assert_eq!(current.queues.get("7").unwrap().last_id, "180"); // (INV-6)
        assert_eq!(
            current
                .queues
                .get("1")
                .unwrap()
                .ids
                .last()
                .map(String::as_str),
            Some("200")
        );

        let newer = PollState {
            last_action_id: "250".into(),
            last_action_id_other: "140".into(),
            queues: BTreeMap::from([(
                "16".into(),
                QueueCursor {
                    last_id: "5010".into(),
                    ids: vec!["5009".into(), "5010".into()],
                },
            )]),
        };
        current.merge_monotonic(&newer);
        assert_eq!(current.last_action_id, "250"); // (INV-6)
        assert_eq!(current.last_action_id_other, "150"); // (INV-6)
        assert_eq!(current.queues.get("16").unwrap().last_id, "5010"); // (INV-6)
        assert_eq!(
            current
                .queues
                .get("16")
                .unwrap()
                .ids
                .last()
                .map(String::as_str),
            Some("5010")
        );
    }
}
