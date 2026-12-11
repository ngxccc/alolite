use std::collections::HashMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::registry;
use crate::protocol::session::{Session, SessionError};
use crate::protocol::wire::{
    error_text, obj, require_login, strip_group_prefix, unwrap_data, val_i64, ErrorEnvelopeWireData,
};

const MAX_VERSION_CONFLICT_RETRIES: usize = 2;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ConversationLabel {
    pub id: u32,
    pub text: String,
    pub emoji: String,
    pub color: String,
    pub conversations: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ConversationLabelsSnapshot {
    pub labels: Vec<ConversationLabel>,
    pub version: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ConversationLabelWireData {
    #[serde(alias = "labelId")]
    id: Option<Value>,
    #[serde(alias = "name", alias = "label")]
    text: Option<String>,
    emoji: Option<String>,
    color: Option<String>,
    conversations: Vec<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ConversationLabelsWireData {
    version: Option<Value>,
    #[serde(rename = "lastUpdateTime")]
    last_update_time: Option<Value>,
    ver: Option<Value>,
    #[serde(rename = "labelData")]
    label_data: Option<Value>,
    labels: Option<Value>,
}

impl ConversationLabelsWireData {
    fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }

    fn resolved_version(&self) -> i64 {
        val_i64(
            self.version
                .as_ref()
                .or(self.ver.as_ref())
                .or(self.last_update_time.as_ref()),
        )
        .unwrap_or(0)
    }

    fn resolved_label_data(&self) -> Option<&Value> {
        self.label_data.as_ref().or(self.labels.as_ref())
    }
}

fn opt_u32(v: Option<&Value>) -> Option<u32> {
    val_i64(v).and_then(|n| u32::try_from(n).ok())
}

fn normalize_group_id(raw: &str) -> &str {
    let trimmed = raw.trim();
    let without_g_underscore = trimmed
        .strip_prefix("g_")
        .or_else(|| trimmed.strip_prefix("G_"))
        .unwrap_or(trimmed);
    strip_group_prefix(without_g_underscore).trim()
}

fn is_group_prefixed(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.starts_with("g_")
        || trimmed.starts_with("G_")
        || trimmed.starts_with("group_")
        || trimmed.starts_with('g')
        || trimmed.starts_with('G')
}

pub fn canonical_label_conv_id(thread_id: &str, is_group: bool) -> String {
    let trimmed = thread_id.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if is_group {
        let clean = normalize_group_id(trimmed);
        if clean.is_empty() {
            String::new()
        } else {
            format!("g_{clean}")
        }
    } else {
        trimmed.to_string()
    }
}

fn entry_matches_thread(entry: &str, target: &str, is_group: bool) -> bool {
    let trimmed = entry.trim();
    if trimmed == target {
        return true;
    }
    if is_group {
        let clean_target = normalize_group_id(target);
        !clean_target.is_empty() && normalize_group_id(trimmed) == clean_target
    } else {
        !is_group_prefixed(trimmed) && trimmed == target
    }
}

fn parse_label_entry(val: &Value) -> Option<ConversationLabel> {
    let wire: ConversationLabelWireData = serde_json::from_value(val.clone()).ok()?;
    let id = opt_u32(wire.id.as_ref())?;
    let text = wire.text.unwrap_or_default().trim().to_string();
    if text.is_empty() {
        return None;
    }
    let emoji = wire.emoji.unwrap_or_default().trim().to_string();
    let color = wire.color.unwrap_or_default().trim().to_string();

    let mut conversations = Vec::new();
    for item in wire.conversations {
        let raw = item
            .as_str()
            .map(str::trim)
            .map(str::to_string)
            .or_else(|| item.as_u64().map(|n| n.to_string()));
        if let Some(cid) = raw.filter(|s| !s.is_empty()) {
            if !conversations.contains(&cid) {
                conversations.push(cid);
            }
        }
    }

    Some(ConversationLabel {
        id,
        text,
        emoji,
        color,
        conversations,
    })
}

fn extract_labels_array(val: &Value) -> Vec<ConversationLabel> {
    match val {
        Value::Array(arr) => arr.iter().filter_map(parse_label_entry).collect(),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Vec::new();
            }
            serde_json::from_str::<Value>(trimmed)
                .map(|parsed| extract_labels_array(&parsed))
                .unwrap_or_default()
        }
        Value::Object(_) => {
            let wire = ConversationLabelsWireData::from_value(val);
            wire.resolved_label_data()
                .map(extract_labels_array)
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

pub fn parse_labels_snapshot(dec: &Value) -> ConversationLabelsSnapshot {
    let payload = unwrap_data(dec);
    let wire = ConversationLabelsWireData::from_value(payload);
    let version = wire.resolved_version();
    let labels = wire
        .resolved_label_data()
        .map(extract_labels_array)
        .unwrap_or_else(|| extract_labels_array(payload));

    ConversationLabelsSnapshot { labels, version }
}

pub fn build_thread_labels_map(labels: &[ConversationLabel]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for label in labels {
        for conv_id in &label.conversations {
            let trimmed = conv_id.trim();
            if !trimmed.is_empty() {
                map.entry(trimmed.to_string())
                    .or_insert_with(|| label.text.clone());
            }
        }
    }
    map
}

pub fn apply_thread_label_assignment(
    labels: &mut [ConversationLabel],
    thread_id: &str,
    is_group: bool,
    label_id: Option<u32>,
) {
    let target = thread_id.trim();
    if target.is_empty() {
        return;
    }
    let canonical = canonical_label_conv_id(target, is_group);
    if canonical.is_empty() {
        return;
    }
    for label in labels.iter_mut() {
        label
            .conversations
            .retain(|c| !entry_matches_thread(c, target, is_group));
        if label_id == Some(label.id) {
            label.conversations.push(canonical.clone());
        }
    }
}

pub fn upsert_label_definition(
    labels: &mut Vec<ConversationLabel>,
    id: Option<u32>,
    text: String,
    emoji: String,
    color: String,
) -> u32 {
    let clean_text = text.trim().to_string();
    let clean_emoji = emoji.trim().to_string();
    let clean_color = color.trim().to_string();

    if let Some(target_id) = id {
        if let Some(existing) = labels.iter_mut().find(|l| l.id == target_id) {
            existing.text = clean_text;
            existing.emoji = clean_emoji;
            existing.color = clean_color;
            return target_id;
        }
    }

    let next_id = labels
        .iter()
        .map(|l| l.id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    labels.push(ConversationLabel {
        id: next_id,
        text: clean_text,
        emoji: clean_emoji,
        color: clean_color,
        conversations: Vec::new(),
    });
    next_id
}

pub fn delete_label_definition(labels: &mut Vec<ConversationLabel>, id: u32) -> bool {
    let before = labels.len();
    labels.retain(|l| l.id != id);
    labels.len() != before
}

pub fn is_version_conflict_error(err: &anyhow::Error) -> bool {
    if let Some(se) = err.downcast_ref::<SessionError>() {
        if matches!(se.code, 0 | 114 | 18022 | 18060 | 600 | -102) {
            return false;
        }
        let msg = se.message.to_lowercase();
        return matches!(se.code, 230 | 409)
            || msg.contains("version")
            || msg.contains("conflict")
            || msg.contains("outdated")
            || msg.contains("mismatch");
    }
    false
}

fn check_label_envelope_error(resp: &Value) -> Result<()> {
    let outer = ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = outer.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(outer.message())).into());
        }
    }
    if let Some(inner_val) = resp.get("data") {
        let inner = ErrorEnvelopeWireData::parse(inner_val);
        if let Some(code) = inner.code_opt() {
            if code != 0 {
                return Err(SessionError::new(code, error_text(inner.message())).into());
            }
        }
    }
    Ok(())
}

fn value_has_label_sync_signal(v: &Value) -> bool {
    let parsed;
    let obj = match v {
        Value::String(s) => {
            parsed = serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::Null);
            &parsed
        }
        other => other,
    };
    let act_type_match = obj
        .get("act_type")
        .and_then(Value::as_str)
        .is_some_and(|t| {
            let lower = t.to_ascii_lowercase();
            lower.contains("label")
        });
    let act_match = obj.get("act").and_then(Value::as_str).is_some_and(|a| {
        let lower = a.to_ascii_lowercase();
        lower.contains("label")
    });
    act_type_match || act_match || obj.get("labelData").is_some() || obj.get("conv_label").is_some()
}

pub fn extract_label_sync_signal(data_node: &Value) -> bool {
    data_node.get("label").is_some()
        || data_node.get("conv_label").is_some()
        || data_node.get("labelData").is_some()
        || crate::protocol::wire::iter_control_items(data_node)
            .into_iter()
            .any(value_has_label_sync_signal)
}

pub async fn fetch_conversation_labels(s: &Session) -> Result<ConversationLabelsSnapshot> {
    require_login(s)?;
    let body = obj(&[("imei", json!(s.imei))]);
    let resp = s.api_get(registry::conv::LABEL_GET, Some(&body)).await?;
    check_label_envelope_error(&resp)?;
    Ok(parse_labels_snapshot(&resp))
}

pub async fn update_conversation_labels(
    s: &Session,
    labels: &[ConversationLabel],
    version: i64,
) -> Result<ConversationLabelsSnapshot> {
    require_login(s)?;
    let label_data = serde_json::to_string(labels)?;
    let body = obj(&[
        ("labelData", json!(label_data)),
        ("version", json!(version)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s
        .api_post(registry::conv::LABEL_UPDATE, Some(&body))
        .await?;
    check_label_envelope_error(&resp)?;

    let parsed = parse_labels_snapshot(&resp);
    if parsed.labels.is_empty() && !labels.is_empty() {
        return Ok(ConversationLabelsSnapshot {
            labels: labels.to_vec(),
            version: if parsed.version > 0 {
                parsed.version
            } else {
                version.saturating_add(1)
            },
        });
    }
    Ok(ConversationLabelsSnapshot {
        labels: parsed.labels,
        version: if parsed.version > 0 {
            parsed.version
        } else {
            version.saturating_add(1)
        },
    })
}

pub async fn update_conversation_labels_with_retry<F>(
    s: &Session,
    current: Option<ConversationLabelsSnapshot>,
    mut mutate: F,
) -> Result<ConversationLabelsSnapshot>
where
    F: FnMut(&mut Vec<ConversationLabel>),
{
    let mut snapshot = match current {
        Some(snap) if snap.version > 0 || !snap.labels.is_empty() => snap,
        _ => fetch_conversation_labels(s).await?,
    };

    for attempt in 0..=MAX_VERSION_CONFLICT_RETRIES {
        let mut next_labels = snapshot.labels.clone();
        mutate(&mut next_labels);
        if next_labels == snapshot.labels {
            return Ok(snapshot);
        }
        match update_conversation_labels(s, &next_labels, snapshot.version).await {
            Ok(updated) => return Ok(updated),
            Err(err)
                if attempt < MAX_VERSION_CONFLICT_RETRIES && is_version_conflict_error(&err) =>
            {
                snapshot = fetch_conversation_labels(s).await?;
            }
            Err(err) => return Err(err),
        }
    }

    unreachable!("retry loop always returns on final attempt")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn spawn_mock_http(responses: Vec<(u16, String)>) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let mut paths = Vec::new();
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_string();
                paths.push(path);
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
            paths
        });
        (format!("http://{addr}"), handle)
    }

    fn mock_session(host: String, key: Vec<u8>) -> Session {
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains
            .service_map_candidates
            .insert("label".into(), vec![host]);
        s
    }

    #[test]
    fn parses_stringified_array_and_nested_data_label_snapshots() {
        let stringified = json!({
            "error_code": 0,
            "data": {
                "version": 42,
                "labelData": r##"[{"id":1,"text":"Khách hàng","emoji":"💼","color":"#2563eb","conversations":["1001","g_2002"]}]"##
            }
        });
        let snap = parse_labels_snapshot(&stringified);
        assert_eq!(snap.version, 42);
        assert_eq!(snap.labels.len(), 1);
        assert_eq!(snap.labels[0].id, 1);
        assert_eq!(snap.labels[0].text, "Khách hàng");
        assert_eq!(snap.labels[0].conversations, vec!["1001", "g_2002"]);

        let array_payload = json!({
            "version": "7",
            "labelData": [
                {"id": 2, "name": "Gia đình", "color": "#16a34a", "conversations": ["1001"]}
            ]
        });
        let snap2 = parse_labels_snapshot(&array_payload);
        assert_eq!(snap2.version, 7);
        assert_eq!(snap2.labels[0].text, "Gia đình");
    }

    #[test]
    fn mutates_and_normalizes_direct_and_group_thread_labels() {
        let mut labels = vec![
            ConversationLabel {
                id: 1,
                text: "Công việc".into(),
                emoji: String::new(),
                color: "#2563eb".into(),
                conversations: vec!["1001".into(), "g_2002".into()],
            },
            ConversationLabel {
                id: 2,
                text: "Gia đình".into(),
                emoji: String::new(),
                color: "#16a34a".into(),
                conversations: vec![],
            },
        ];

        apply_thread_label_assignment(&mut labels, "1001", false, Some(2));
        assert_eq!(labels[0].conversations, vec!["g_2002"]);
        assert_eq!(labels[1].conversations, vec!["1001"]);

        // Assigning a bare group ID writes canonical `g_<id>` and does not collide with DM IDs.
        apply_thread_label_assignment(&mut labels, "2002", true, Some(2));
        assert!(labels[0].conversations.is_empty());
        assert_eq!(labels[1].conversations, vec!["1001", "g_2002"]);

        apply_thread_label_assignment(&mut labels, "group_2002", true, None);
        assert_eq!(labels[1].conversations, vec!["1001"]);

        let created_id = upsert_label_definition(
            &mut labels,
            None,
            "Quan trọng".into(),
            "⭐".into(),
            "#dc2626".into(),
        );
        assert_eq!(created_id, 3);
        apply_thread_label_assignment(&mut labels, "u_3", false, Some(created_id));

        let map = build_thread_labels_map(&labels);
        assert_eq!(map.get("1001").map(String::as_str), Some("Gia đình"));
        assert_eq!(map.get("u_3").map(String::as_str), Some("Quan trọng"));

        assert!(delete_label_definition(&mut labels, 1));
        assert_eq!(labels.len(), 2);
    }

    #[test]
    fn rejects_protocol_bug_and_auth_codes_from_version_conflict_retry() {
        for code in [0, 114, 18022, 18060, 600, -102] {
            let err: anyhow::Error = SessionError::new(code, "version mismatch").into();
            assert!(
                !is_version_conflict_error(&err),
                "code {code} must never trigger conflict retry"
            );
        }

        let conflict: anyhow::Error = SessionError::new(409, "conflict").into();
        assert!(is_version_conflict_error(&conflict));
        let msg_conflict: anyhow::Error = SessionError::new(500, "version outdated").into();
        assert!(is_version_conflict_error(&msg_conflict));
    }

    #[tokio::test]
    async fn retries_convlabel_update_on_version_conflict() {
        let key = b"1234567890123456".to_vec();
        let conflict_resp = json!({
            "error_code": 409,
            "error_message": "version mismatch",
            "data": ""
        })
        .to_string();
        let fresh_get_payload = json!({
            "error_code": 0,
            "data": {
                "version": 11,
                "labelData": [{"id": 1, "text": "Khách hàng", "color": "#2563eb", "conversations": []}]
            }
        })
        .to_string();
        let fresh_get_resp = json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, &fresh_get_payload).unwrap()
        })
        .to_string();
        let update_ok_payload = json!({
            "error_code": 0,
            "data": {
                "version": 12,
                "labelData": [{"id": 1, "text": "Khách hàng", "color": "#2563eb", "conversations": ["u_99"]}]
            }
        })
        .to_string();
        let update_ok_resp = json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, &update_ok_payload).unwrap()
        })
        .to_string();

        let (host, h) = spawn_mock_http(vec![
            (200, conflict_resp),
            (200, fresh_get_resp),
            (200, update_ok_resp),
        ]);
        let s = mock_session(host, key);

        let stale = ConversationLabelsSnapshot {
            version: 10,
            labels: vec![ConversationLabel {
                id: 1,
                text: "Khách hàng".into(),
                emoji: String::new(),
                color: "#2563eb".into(),
                conversations: vec![],
            }],
        };

        let updated = update_conversation_labels_with_retry(&s, Some(stale), |labels| {
            apply_thread_label_assignment(labels, "u_99", false, Some(1));
        })
        .await
        .unwrap();

        assert_eq!(updated.version, 12);
        assert_eq!(updated.labels[0].conversations, vec!["u_99"]);

        let paths = h.join().unwrap();
        assert_eq!(paths.len(), 3);
        assert!(paths[0].starts_with("/api/convlabel/update"));
        assert!(paths[1].starts_with("/api/convlabel/get"));
        assert!(paths[2].starts_with("/api/convlabel/update"));
    }

    #[tokio::test]
    async fn does_not_retry_protocol_error_114_or_send_noop_update() {
        let key = b"1234567890123456".to_vec();
        let err_114_resp = json!({
            "error_code": 114,
            "error_message": "invalid parameter type",
            "data": ""
        })
        .to_string();

        let (host, h) = spawn_mock_http(vec![(200, err_114_resp)]);
        let s = mock_session(host, key);

        let snap = ConversationLabelsSnapshot {
            version: 10,
            labels: vec![ConversationLabel {
                id: 1,
                text: "Khách hàng".into(),
                emoji: String::new(),
                color: "#2563eb".into(),
                conversations: vec!["u_1".into()],
            }],
        };

        // No-op mutation returns cached snapshot without issuing any HTTP request.
        let unchanged = update_conversation_labels_with_retry(&s, Some(snap.clone()), |labels| {
            delete_label_definition(labels, 999);
        })
        .await
        .unwrap();
        assert_eq!(unchanged, snap);

        // Protocol error 114 fails fast after a single attempt without retrying.
        let err = update_conversation_labels_with_retry(&s, Some(snap), |labels| {
            apply_thread_label_assignment(labels, "u_2", false, Some(1));
        })
        .await
        .unwrap_err();
        let se = err.downcast_ref::<SessionError>().unwrap();
        assert_eq!(se.code, 114);

        let paths = h.join().unwrap();
        assert_eq!(paths.len(), 1);
        assert!(paths[0].starts_with("/api/convlabel/update"));
    }

    #[test]
    fn parses_live_double_envelope_with_both_version_and_last_update_time() {
        let live_get = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": {
                "error_code": 0,
                "error_message": "Successful.",
                "data": {
                    "labelData": r##"[{"id":1,"text":"test","textKey":"","conversations":["7849722722307246318"],"color":"#2563eb","offset":0,"emoji":"","createTime":0}]"##,
                    "lastUpdateTime": 1_796_483_549_038_i64,
                    "version": 18
                }
            }
        });
        check_label_envelope_error(&live_get).unwrap();
        let snap = parse_labels_snapshot(&live_get);
        assert_eq!(snap.version, 18);
        assert_eq!(snap.labels.len(), 1);
        assert_eq!(snap.labels[0].id, 1);
        assert_eq!(snap.labels[0].text, "test");
        assert_eq!(snap.labels[0].conversations, vec!["7849722722307246318"]);
    }

    #[tokio::test]
    async fn retries_on_nested_inner_error_code_230_outdated_input() {
        let key = b"1234567890123456".to_vec();
        let inner_230 = json!({
            "error_code": 230,
            "error_message": "Outdated input",
            "data": null
        })
        .to_string();
        let conflict_resp = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": crate::crypto::encode_aes(&key, &inner_230).unwrap()
        })
        .to_string();
        let fresh_get_inner = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": {
                "labelData": r##"[{"id":1,"text":"test","textKey":"","conversations":["7849722722307246318"],"color":"#2563eb","offset":0,"emoji":"","createTime":0}]"##,
                "lastUpdateTime": 1_796_483_549_038_i64,
                "version": 18
            }
        })
        .to_string();
        let fresh_get_resp = json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, &fresh_get_inner).unwrap()
        })
        .to_string();
        let update_ok_inner = json!({
            "error_code": 0,
            "data": {
                "version": 19,
                "lastUpdateTime": 1_796_483_550_000_i64,
                "labelData": r##"[{"id":1,"text":"test","conversations":["7849722722307246318","u_99"],"color":"#2563eb","emoji":""}]"##
            }
        })
        .to_string();
        let update_ok_resp = json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, &update_ok_inner).unwrap()
        })
        .to_string();

        let (host, h) = spawn_mock_http(vec![
            (200, conflict_resp),
            (200, fresh_get_resp),
            (200, update_ok_resp),
        ]);
        let s = mock_session(host, key);
        let stale = ConversationLabelsSnapshot {
            version: 17,
            labels: vec![ConversationLabel {
                id: 1,
                text: "old".into(),
                emoji: String::new(),
                color: "#2563eb".into(),
                conversations: vec![],
            }],
        };

        let updated = update_conversation_labels_with_retry(&s, Some(stale), |labels| {
            apply_thread_label_assignment(labels, "u_99", false, Some(1));
        })
        .await
        .unwrap();

        assert_eq!(updated.version, 19);
        assert_eq!(updated.labels[0].text, "test");
        assert_eq!(
            updated.labels[0].conversations,
            vec!["7849722722307246318", "u_99"]
        );
        let paths = h.join().unwrap();
        assert_eq!(paths.len(), 3);
        assert!(paths[0].starts_with("/api/convlabel/update"));
        assert!(paths[1].starts_with("/api/convlabel/get"));
        assert!(paths[2].starts_with("/api/convlabel/update"));
    }

    #[test]
    fn detects_label_sync_signal_in_control_frames() {
        let frame = json!({
            "controls": [{
                "content": {
                    "act_type": "conv_label",
                    "act": "update",
                    "data": "{}"
                }
            }]
        });
        assert!(extract_label_sync_signal(&frame));
        let unrelated = json!({
            "controls": [{
                "content": {
                    "act_type": "pinned_convers",
                    "act": "update"
                }
            }]
        });
        assert!(!extract_label_sync_signal(&unrelated));
    }
}
