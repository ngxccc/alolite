use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::messaging::threads::Thread;

use crate::protocol::wire::WireData;
fn value_string(v: Option<&Value>) -> Option<String> {
    v.and_then(|v| {
        v.as_str()
            .map(str::to_owned)
            .or_else(|| v.as_u64().map(|n| n.to_string()))
    })
}

/// Mute entry (`getmute`); `duration == -1` indicates indefinite mute.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MuteEntryWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "muteMode")]
    pub mute_mode: Option<Value>,
    #[serde(rename = "duration")]
    pub duration: Option<Value>,
    #[serde(rename = "startTime")]
    pub start_time: Option<Value>,
    #[serde(rename = "systemTime")]
    pub system_time: Option<Value>,
}

impl MuteEntryWireData {
    pub fn id(&self) -> Option<String> {
        value_string(self.id.as_ref())
    }

    pub fn mute_mode(&self) -> Option<i64> {
        crate::protocol::wire::val_i64(self.mute_mode.as_ref())
    }

    pub fn duration(&self) -> Option<i64> {
        crate::protocol::wire::val_i64(self.duration.as_ref())
    }

    pub fn start_time(&self) -> Option<i64> {
        crate::protocol::wire::val_i64(self.start_time.as_ref())
            .or_else(|| crate::protocol::wire::val_i64(self.system_time.as_ref()))
    }

    pub fn start_time_sec(&self) -> Option<i64> {
        self.start_time().map(|ts| {
            if ts > 1_000_000_000_000 {
                ts / 1000
            } else {
                ts
            }
        })
    }
}

/// Payload of `/api/social/profile/getmute`; absent lists stay `None` so partial responses are skipped.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MuteSnapshotWireData {
    #[serde(rename = "chatEntries")]
    pub chat_entries: Option<Vec<Value>>,
    #[serde(rename = "groupChatEntries")]
    pub group_chat_entries: Option<Vec<Value>>,
}

impl MuteSnapshotWireData {
    pub fn peers(&self) -> Option<Vec<MuteEntryWireData>> {
        self.chat_entries
            .as_ref()
            .map(|arr| arr.iter().map(MuteEntryWireData::from_value).collect())
    }

    pub fn groups(&self) -> Option<Vec<MuteEntryWireData>> {
        self.group_chat_entries
            .as_ref()
            .map(|arr| arr.iter().map(MuteEntryWireData::from_value).collect())
    }
}

fn unwrap_mute_payload<'a>(data: &'a Value, decoded: &'a mut Option<Value>) -> &'a Value {
    let raw = data.get("data").unwrap_or(data);
    if let Some(text) = raw.as_str() {
        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
            *decoded = Some(parsed);
            if let Some(d) = decoded.as_ref() {
                return d.get("data").unwrap_or(d);
            }
        }
    }
    raw
}

/// Complete read-only mute snapshots use mode 1 and duration -1 for indefinite mute.
pub fn merge_mute_metadata(threads: &mut [Thread], data: &Value) {
    let mut decoded = None;
    let payload = unwrap_mute_payload(data, &mut decoded);
    let wire = MuteSnapshotWireData::from_value(payload);
    let (peers, groups) = match (wire.peers(), wire.groups()) {
        (None, None) => return,
        (p, g) => (p.unwrap_or_default(), g.unwrap_or_default()),
    };
    for thread in threads {
        let entries = if thread.is_group { &groups } else { &peers };
        let clean_tid = thread
            .id
            .trim_start_matches("group_")
            .trim_start_matches('g')
            .trim_start_matches('G');
        let entry = entries.iter().find(|e| {
            e.id()
                .is_some_and(|id| id.trim_start_matches('g') == clean_tid)
        });
        let mode = entry.and_then(|e| e.mute_mode());
        let duration = entry.and_then(|e| e.duration());
        let start = entry.and_then(|e| e.start_time_sec());
        let until = start.zip(duration).and_then(|(start, duration)| {
            if duration >= 0 {
                start.checked_add(duration)
            } else {
                None
            }
        });
        let is_muted_mode = match mode {
            Some(0) => false,
            Some(_) => duration.is_none_or(|d| d != 0),
            None => entry.is_some() && duration.is_some_and(|d| d != 0),
        };
        thread.unread.muted = is_muted_mode;
        thread.unread.muted_until = until;
        thread.unread.settings_fresh = true;
        thread.unread.fresh = true;
        thread.presentation.muted = thread.unread.is_muted();
    }
}

/// Extracts `thread_id -> until_unix` (`-1` for indefinite mute); returns `None` if lists are absent.
pub fn extract_mute_map(
    data: &Value,
    now_unix: i64,
) -> Option<std::collections::HashMap<String, i64>> {
    let mut decoded = None;
    let payload = unwrap_mute_payload(data, &mut decoded);
    let wire = MuteSnapshotWireData::from_value(payload);
    let (peers, groups) = match (wire.peers(), wire.groups()) {
        (None, None) => return None,
        (p, g) => (p.unwrap_or_default(), g.unwrap_or_default()),
    };
    let mut map = std::collections::HashMap::new();
    for (entries, is_group) in [(&peers, false), (&groups, true)] {
        for entry in entries {
            let Some(raw_id) = entry.id().filter(|s| !s.is_empty() && s != "0") else {
                continue;
            };
            let mode = entry.mute_mode().unwrap_or(1);
            if mode == 0 {
                continue;
            }
            let duration = entry.duration().unwrap_or(-1);
            if duration == 0 {
                continue;
            }
            let start = entry.start_time_sec().unwrap_or(now_unix);
            let until = if duration < 0 {
                -1
            } else {
                let exp = start.saturating_add(duration);
                if exp <= now_unix {
                    continue;
                }
                exp
            };
            let clean = raw_id
                .trim_start_matches("group_")
                .trim_start_matches('g')
                .trim_start_matches('G');
            if is_group {
                map.insert(format!("g{clean}"), until);
            } else {
                map.insert(clean.to_string(), until);
            }
        }
    }
    Some(map)
}

/// Extracts per-entity server timestamps in Unix milliseconds from `/api/social/profile/getmute`.
pub fn extract_mute_timestamps_ms(data: &Value) -> std::collections::HashMap<String, i64> {
    let mut decoded = None;
    let payload = unwrap_mute_payload(data, &mut decoded);
    let wire = MuteSnapshotWireData::from_value(payload);
    let (peers, groups) = match (wire.peers(), wire.groups()) {
        (None, None) => return std::collections::HashMap::new(),
        (p, g) => (p.unwrap_or_default(), g.unwrap_or_default()),
    };
    let mut out = std::collections::HashMap::new();
    for (entries, is_group) in [(&peers, false), (&groups, true)] {
        for entry in entries {
            let Some(raw_id) = entry.id().filter(|s| !s.is_empty() && s != "0") else {
                continue;
            };
            let Some(ts) = entry.start_time().filter(|&v| v > 0) else {
                continue;
            };
            let ts_ms = crate::common::clock::normalize_ts_ms(ts);
            let clean = crate::protocol::wire::strip_group_prefix(&raw_id);
            let key = if is_group {
                format!("g{clean}")
            } else {
                clean.to_string()
            };
            out.entry(key)
                .and_modify(|prev: &mut i64| *prev = (*prev).max(ts_ms))
                .or_insert(ts_ms);
        }
    }
    out
}

const MUTE_ACTION_SET: i64 = 1;
const MUTE_ACTION_UNSET: i64 = 3;

pub(crate) fn build_set_mute_payload(
    thread_id: &str,
    is_group: bool,
    duration_sec: i64,
    mute: bool,
    start_time: i64,
    imei: &str,
) -> Value {
    let clean = crate::protocol::wire::strip_group_prefix(thread_id).trim();
    // Unmute requires action=3 and duration=-1; action=2 is rejected as invalid params.
    let (action, duration) = if mute {
        (MUTE_ACTION_SET, duration_sec)
    } else {
        (MUTE_ACTION_UNSET, -1)
    };
    serde_json::json!({
        "toid": clean,
        "duration": duration,
        "action": action,
        "startTime": start_time,
        "muteType": if is_group { 2 } else { 1 },
        "imei": imei
    })
}

pub async fn set_mute_conversation(
    s: &crate::protocol::session::Session,
    thread_id: &str,
    is_group: bool,
    duration_sec: i64,
    mute: bool,
) -> anyhow::Result<crate::protocol::wire::ActionAck> {
    crate::protocol::wire::require_login(s)?;
    let body = build_set_mute_payload(
        thread_id,
        is_group,
        duration_sec,
        mute,
        crate::clock::unix_now(),
        &s.imei,
    );
    let dec = s
        .api_post(crate::protocol::registry::social::SET_MUTE, Some(&body))
        .await?;
    Ok(crate::protocol::wire::ActionAck::from_wire(&dec))
}

pub async fn get_mute_conversations(
    s: &crate::protocol::session::Session,
) -> anyhow::Result<Value> {
    crate::protocol::wire::require_login(s)?;
    let body = serde_json::json!({ "imei": s.imei });
    s.api_get(crate::protocol::registry::social::GET_MUTE, Some(&body))
        .await
}

#[derive(Debug, Clone, Default)]
pub struct MuteSnapshot {
    pub mutes: std::collections::HashMap<String, i64>,
    pub authoritative: bool,
    raw: Value,
}

impl MuteSnapshot {
    pub fn from_wire(raw: Value, now_unix: i64) -> Self {
        match extract_mute_map(&raw, now_unix) {
            Some(mutes) => Self {
                mutes,
                authoritative: true,
                raw,
            },
            None => Self {
                mutes: std::collections::HashMap::new(),
                authoritative: false,
                raw,
            },
        }
    }

    pub fn merge_into(&self, threads: &mut [Thread]) {
        merge_mute_metadata(threads, &self.raw);
    }

    pub fn entry_timestamps_ms(&self) -> std::collections::HashMap<String, i64> {
        extract_mute_timestamps_ms(&self.raw)
    }
}

pub async fn get_mute_snapshot(
    s: &crate::protocol::session::Session,
    now_unix: i64,
) -> anyhow::Result<MuteSnapshot> {
    let raw = get_mute_conversations(s).await?;
    Ok(MuteSnapshot::from_wire(raw, now_unix))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct MuteControlEvent {
    pub thread_id: String,
    pub is_group: bool,
    pub muted: bool,
    pub muted_until: Option<i64>,
    pub settings_until: Option<i64>,
}

pub fn extract_mute_controls(data_node: &Value, now_unix: i64) -> Vec<MuteControlEvent> {
    let mut out = Vec::new();
    for c in crate::protocol::wire::iter_control_items(data_node) {
        if c.get("act_type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            != "mute"
        {
            continue;
        }
        let act = c.get("act").and_then(Value::as_str).unwrap_or_default();
        let d = match c.get("data") {
            Some(Value::String(s)) => match serde_json::from_str::<Value>(s.as_str()) {
                Ok(v) => v,
                Err(_) => continue,
            },
            Some(v) => v.clone(),
            None => c.clone(),
        };
        let raw_id = d
            .get("toId")
            .or_else(|| d.get("toid"))
            .or_else(|| d.get("id"))
            .and_then(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        let clean = crate::protocol::wire::strip_group_prefix(raw_id.trim());
        if clean.is_empty() || clean == "0" {
            continue;
        }

        let mute_type = crate::protocol::wire::val_i64(d.get("muteType")).unwrap_or(1);
        let is_group = mute_type == 2 || raw_id.starts_with('g') || raw_id.starts_with("group_");
        let thread_id = if is_group {
            format!("g{clean}")
        } else {
            clean.to_string()
        };
        let duration = crate::protocol::wire::val_i64(d.get("duration")).unwrap_or(-1);
        let mute_mode = crate::protocol::wire::val_i64(d.get("muteMode")).unwrap_or(1);
        let start_time =
            crate::protocol::wire::val_i64(d.get("startTime").or_else(|| d.get("systemTime")))
                .unwrap_or(now_unix);

        let is_set = match act {
            "set" => mute_mode != 0 && duration != 0,
            "unset" => false,
            _ => {
                d.get("action").and_then(Value::as_i64).unwrap_or(1) == 1
                    && mute_mode != 0
                    && duration != 0
            }
        };

        if !is_set {
            out.push(MuteControlEvent {
                thread_id,
                is_group,
                muted: false,
                muted_until: None,
                settings_until: None,
            });
            continue;
        }

        if duration < 0 {
            out.push(MuteControlEvent {
                thread_id,
                is_group,
                muted: true,
                muted_until: None,
                settings_until: Some(-1),
            });
        } else {
            let until = start_time.saturating_add(duration);
            if until > now_unix {
                out.push(MuteControlEvent {
                    thread_id,
                    is_group,
                    muted: true,
                    muted_until: Some(until),
                    settings_until: Some(until),
                });
            } else {
                out.push(MuteControlEvent {
                    thread_id,
                    is_group,
                    muted: false,
                    muted_until: None,
                    settings_until: None,
                });
            }
        }
    }
    out
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct MuteControlEnvelopeWireData {
    #[serde(rename = "act_type")]
    act_type: Option<String>,
    #[serde(rename = "ts")]
    ts: Option<Value>,
    #[serde(rename = "data")]
    data: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct MuteControlItemWireData {
    #[serde(rename = "toId")]
    to_id_camel: Option<Value>,
    #[serde(rename = "toid")]
    to_id_lower: Option<Value>,
    #[serde(rename = "id")]
    id: Option<Value>,
    #[serde(rename = "muteType")]
    mute_type: Option<Value>,
    #[serde(rename = "startTime")]
    start_time: Option<Value>,
    #[serde(rename = "systemTime")]
    system_time: Option<Value>,
    #[serde(rename = "ts")]
    ts: Option<Value>,
}

impl MuteControlItemWireData {
    fn raw_id(&self) -> Option<String> {
        crate::protocol::wire::field_str(self.to_id_camel.as_ref())
            .or_else(|| crate::protocol::wire::field_str(self.to_id_lower.as_ref()))
            .or_else(|| crate::protocol::wire::field_str(self.id.as_ref()))
    }

    fn timestamp_ms(&self, envelope_ts: Option<&Value>) -> Option<i64> {
        let raw_ts = crate::protocol::wire::val_i64(
            self.start_time
                .as_ref()
                .or(self.system_time.as_ref())
                .or(self.ts.as_ref())
                .or(envelope_ts),
        )?;
        (raw_ts > 0).then(|| crate::common::clock::normalize_ts_ms(raw_ts))
    }

    fn entity_key(&self) -> Option<String> {
        let raw = self.raw_id()?;
        let trimmed = raw.trim();
        let clean = crate::protocol::wire::strip_group_prefix(trimmed);
        if clean.is_empty() || clean == "0" {
            return None;
        }
        let mute_type = crate::protocol::wire::val_i64(self.mute_type.as_ref()).unwrap_or(1);
        let is_group = mute_type == 2
            || trimmed.starts_with('g')
            || trimmed.starts_with('G')
            || trimmed.starts_with("group_");
        Some(if is_group {
            format!("g{clean}")
        } else {
            clean.to_string()
        })
    }
}

/// Extracts per-entity server timestamps in Unix milliseconds from WS/polling `mute` controls.
pub fn extract_mute_control_timestamps_ms(
    data_node: &Value,
) -> std::collections::HashMap<String, i64> {
    let mut out = std::collections::HashMap::new();
    for c in crate::protocol::wire::iter_control_items(data_node) {
        let env = MuteControlEnvelopeWireData::from_value(c);
        if env.act_type.as_deref() != Some("mute") {
            continue;
        }
        let payload = crate::protocol::wire::parse_control_data(env.data.as_ref());
        let item = if payload.is_object() {
            MuteControlItemWireData::from_value(&payload)
        } else {
            MuteControlItemWireData::from_value(c)
        };
        let (Some(key), Some(ts_ms)) = (item.entity_key(), item.timestamp_ms(env.ts.as_ref()))
        else {
            continue;
        };
        out.entry(key)
            .and_modify(|prev: &mut i64| *prev = (*prev).max(ts_ms))
            .or_insert(ts_ms);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_mute_snapshot_handles_indefinite_expiry_and_omitted_entries() {
        let mut threads = vec![Thread {
            presentation: Default::default(),
            id: "42".into(),
            name: String::new(),
            preview: String::new(),
            time: String::new(),
            avatar: None,
            phone: None,
            is_group: false,
            messages: vec![],
            pinned_messages: vec![],
            unread: Default::default(),
        }];
        merge_mute_metadata(
            &mut threads,
            &serde_json::json!({"chatEntries":[{"id":"42","muteMode":1,"duration":-1,"startTime":10}],"groupChatEntries":[]}),
        );
        assert!(threads[0].unread.is_muted());
        merge_mute_metadata(
            &mut threads,
            &serde_json::json!({"chatEntries":[{"id":"42","muteMode":1,"duration":10,"startTime":10}],"groupChatEntries":[]}),
        );
        assert!(!threads[0].unread.is_muted());
        merge_mute_metadata(
            &mut threads,
            &serde_json::json!({"chatEntries":[],"groupChatEntries":[]}),
        );
        assert!(!threads[0].unread.muted);
        assert!(!threads[0].presentation.muted);
    }

    #[test]
    fn unread_mute_snapshot_unwraps_data_envelope_and_extracts_mute_map() {
        let mut threads = vec![
            Thread {
                presentation: Default::default(),
                id: "12345".into(),
                name: String::new(),
                preview: String::new(),
                time: String::new(),
                avatar: None,
                phone: None,
                is_group: false,
                messages: vec![],
                pinned_messages: vec![],
                unread: Default::default(),
            },
            Thread {
                presentation: Default::default(),
                id: "g999888".into(),
                name: String::new(),
                preview: String::new(),
                time: String::new(),
                avatar: None,
                phone: None,
                is_group: true,
                messages: vec![],
                pinned_messages: vec![],
                unread: Default::default(),
            },
        ];
        let payload = serde_json::json!({
            "error_code": 0,
            "data": {
                "chatEntries": [{"id": "12345", "muteMode": 1, "duration": -1, "startTime": 1700000000}],
                "groupChatEntries": [{"id": "999888", "muteMode": 1, "duration": 3600, "startTime": 4000000000_i64}]
            }
        });
        merge_mute_metadata(&mut threads, &payload);
        assert!(threads[0].unread.is_muted());
        assert!(threads[0].presentation.muted);
        assert!(threads[1].unread.is_muted());
        assert!(threads[1].presentation.muted);

        let map = extract_mute_map(&payload, 1700000100).expect("valid mute snapshot");
        assert_eq!(map.get("12345"), Some(&-1));
        assert_eq!(map.get("g999888"), Some(&(4000000000_i64 + 3600)));
    }

    #[test]
    fn extract_mute_controls_parses_set_and_unset_events_for_peers_and_groups() {
        let now = 1700000000_i64;
        let payload = serde_json::json!({
            "controls": [
                {
                    "content": {
                        "act_type": "mute",
                        "act": "set",
                        "data": {
                            "toId": "123456789",
                            "muteType": 1,
                            "duration": -1,
                            "startTime": now,
                            "muteMode": 1
                        }
                    }
                },
                {
                    "content": {
                        "act_type": "mute",
                        "act": "set",
                        "data": "{\"toId\":\"987654321\",\"muteType\":2,\"duration\":3600,\"startTime\":1700000000,\"muteMode\":1}"
                    }
                },
                {
                    "content": {
                        "act_type": "mute",
                        "act": "unset",
                        "data": {
                            "toId": "123456789",
                            "muteType": 1,
                            "duration": 0,
                            "muteMode": 0
                        }
                    }
                }
            ]
        });
        let events = extract_mute_controls(&payload, now);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].settings_until, Some(-1));
        assert_eq!(events[1].thread_id, "g987654321");
        assert_eq!(events[1].muted_until, Some(now + 3600));
        assert!(!events[2].muted);
    }

    #[test]
    fn set_mute_payload_uses_action_3_and_negative_one_duration_when_unmuting() {
        let peer_unmute = build_set_mute_payload("10001", false, 0, false, 1_700_000_000, "imei-1");
        assert_eq!(peer_unmute["toid"], "10001");
        assert_eq!(peer_unmute["action"], 3);
        assert_eq!(peer_unmute["duration"], -1);
        assert_eq!(peer_unmute["muteType"], 1);
        assert_eq!(peer_unmute["startTime"], 1_700_000_000);
        assert_eq!(peer_unmute["imei"], "imei-1");

        let group_unmute =
            build_set_mute_payload("g98765", true, 3600, false, 1_700_000_000, "imei-1");
        assert_eq!(group_unmute["toid"], "98765");
        assert_eq!(group_unmute["action"], 3);
        assert_eq!(group_unmute["duration"], -1);
        assert_eq!(group_unmute["muteType"], 2);
    }

    #[test]
    fn set_mute_payload_uses_action_1_and_preserves_duration_when_muting() {
        let timed = build_set_mute_payload("g555", true, 900, true, 1_700_000_000, "imei-1");
        assert_eq!(timed["toid"], "555");
        assert_eq!(timed["action"], 1);
        assert_eq!(timed["duration"], 900);
        assert_eq!(timed["muteType"], 2);

        let indefinite = build_set_mute_payload("10001", false, -1, true, 1_700_000_000, "imei-1");
        assert_eq!(indefinite["action"], 1);
        assert_eq!(indefinite["duration"], -1);
        assert_eq!(indefinite["muteType"], 1);
    }

    #[test]
    fn extract_mute_timestamps_normalizes_seconds_and_millis_for_snapshot_and_controls() {
        let snap_payload = serde_json::json!({
            "error_code": 0,
            "data": {
                "chatEntries": [{"id": "101", "muteMode": 1, "duration": -1, "startTime": 1_700_000_050}],
                "groupChatEntries": [{"id": "202", "muteMode": 1, "duration": -1, "systemTime": 1_700_000_090_123_i64}]
            }
        });
        let snap = MuteSnapshot::from_wire(snap_payload, 1_700_000_100);
        let ts_map = snap.entry_timestamps_ms();
        assert_eq!(ts_map.get("101"), Some(&1_700_000_050_000));
        assert_eq!(ts_map.get("g202"), Some(&1_700_000_090_123));

        let ctrl_payload = serde_json::json!({
            "controls": [
                {
                    "content": {
                        "act_type": "mute",
                        "act": "unset",
                        "data": {
                            "toId": "101",
                            "muteType": 1,
                            "systemTime": 1_700_000_200
                        }
                    }
                }
            ]
        });
        let ctrl_ts = extract_mute_control_timestamps_ms(&ctrl_payload);
        assert_eq!(ctrl_ts.get("101"), Some(&1_700_000_200_000));
    }

    #[test]
    fn extract_mute_map_accepts_partial_group_only_payload_and_string_fields() {
        let now = 1_700_000_100_i64;
        let payload = serde_json::json!({
            "error_code": 0,
            "data": {
                "groupChatEntries": [
                    {
                        "id": 998877,
                        "muteMode": "2",
                        "duration": "3600",
                        "startTime": "1700000000000"
                    }
                ]
            }
        });
        let snap = MuteSnapshot::from_wire(payload, now);
        assert!(snap.authoritative);
        assert_eq!(snap.mutes.get("g998877"), Some(&(1_700_000_000 + 3600)));
    }
}
