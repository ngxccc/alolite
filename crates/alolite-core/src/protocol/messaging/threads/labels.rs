use std::collections::HashMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::registry;
use crate::protocol::session::{Session, SessionError};
use crate::protocol::wire::{error_text, obj, require_login, ErrorEnvelopeWireData, WireData};

const MAX_VERSION_CONFLICT_RETRIES: usize = 2;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct ConversationLabel {
    pub id: u32,
    pub text: String,
    pub emoji: String,
    pub color: String,
    pub conversations: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct ConversationLabelsSnapshot {
    pub labels: Vec<ConversationLabel>,
    pub version: i64,
}

fn opt_i64_flex(v: Option<&Value>) -> Option<i64> {
    v.and_then(|val| {
        val.as_i64()
            .or_else(|| val.as_u64().and_then(|n| i64::try_from(n).ok()))
            .or_else(|| val.as_str().and_then(|s| s.trim().parse().ok()))
    })
}

fn opt_u32_flex(v: Option<&Value>) -> Option<u32> {
    opt_i64_flex(v).and_then(|n| u32::try_from(n).ok())
}

fn normalize_thread_ref(raw: &str) -> String {
    raw.trim()
        .strip_prefix("g_")
        .unwrap_or(raw.trim())
        .to_string()
}

fn parse_label_entry(val: &Value) -> Option<ConversationLabel> {
    let obj = val.as_object()?;
    let id = opt_u32_flex(obj.get("id").or_else(|| obj.get("labelId")))?;
    let text = obj
        .get("text")
        .or_else(|| obj.get("name"))
        .or_else(|| obj.get("label"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if text.is_empty() {
        return None;
    }
    let emoji = obj
        .get("emoji")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let color = obj
        .get("color")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    let mut conversations = Vec::new();
    if let Some(arr) = obj.get("conversations").and_then(Value::as_array) {
        for item in arr {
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
        Value::Object(map) => {
            if let Some(inner) = map.get("labelData").or_else(|| map.get("labels")) {
                extract_labels_array(inner)
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

pub fn parse_labels_snapshot(dec: &Value) -> ConversationLabelsSnapshot {
    let payload = dec.get("data").unwrap_or(dec);
    let version = opt_i64_flex(
        payload
            .get("version")
            .or_else(|| payload.get("lastUpdateTime"))
            .or_else(|| payload.get("ver")),
    )
    .unwrap_or(0);

    let labels = payload
        .get("labelData")
        .or_else(|| payload.get("labels"))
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
    label_id: Option<u32>,
) {
    let target = thread_id.trim();
    if target.is_empty() {
        return;
    }
    let normalized_target = normalize_thread_ref(target);
    for label in labels.iter_mut() {
        label
            .conversations
            .retain(|c| c != target && normalize_thread_ref(c) != normalized_target);
        if label_id == Some(label.id) {
            label.conversations.push(target.to_string());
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
        let msg = se.message.to_lowercase();
        return se.code != 0
            && (msg.contains("version")
                || msg.contains("conflict")
                || msg.contains("outdated")
                || msg.contains("mismatch")
                || matches!(se.code, -1 | 100 | 101 | 114 | 132 | 212 | 409));
    }
    false
}

pub async fn fetch_conversation_labels(s: &Session) -> Result<ConversationLabelsSnapshot> {
    require_login(s)?;
    let body = obj(&[("imei", json!(s.imei))]);
    let resp = s
        .api_get(registry::conversation::LABEL_GET, Some(&body))
        .await?;
    let env = ErrorEnvelopeWireData::parse(&resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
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
        .api_post(registry::conversation::LABEL_UPDATE, Some(&body))
        .await?;
    let env = ErrorEnvelopeWireData::parse(&resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }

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

    #[test]
    fn parses_stringified_and_array_label_snapshots() {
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
    fn mutates_and_reconciles_thread_label_assignments() {
        let mut labels = vec![
            ConversationLabel {
                id: 1,
                text: "Công việc".into(),
                emoji: String::new(),
                color: "#2563eb".into(),
                conversations: vec!["u_1".into(), "g_2".into()],
            },
            ConversationLabel {
                id: 2,
                text: "Gia đình".into(),
                emoji: String::new(),
                color: "#16a34a".into(),
                conversations: vec![],
            },
        ];

        apply_thread_label_assignment(&mut labels, "u_1", Some(2));
        assert_eq!(labels[0].conversations, vec!["g_2"]);
        assert_eq!(labels[1].conversations, vec!["u_1"]);

        apply_thread_label_assignment(&mut labels, "g_2", None);
        assert!(labels[0].conversations.is_empty());

        let created_id = upsert_label_definition(
            &mut labels,
            None,
            "Quan trọng".into(),
            "⭐".into(),
            "#dc2626".into(),
        );
        assert_eq!(created_id, 3);
        apply_thread_label_assignment(&mut labels, "u_3", Some(created_id));

        let map = build_thread_labels_map(&labels);
        assert_eq!(map.get("u_1").map(String::as_str), Some("Gia đình"));
        assert_eq!(map.get("u_3").map(String::as_str), Some("Quan trọng"));

        assert!(delete_label_definition(&mut labels, 1));
        assert_eq!(labels.len(), 2);
    }

    #[tokio::test]
    async fn retries_convlabel_update_on_version_conflict() {
        let key = b"1234567890123456".to_vec();
        let conflict_resp = json!({
            "error_code": 114,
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
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.label = host.clone();
        s.domains
            .service_map_candidates
            .insert("label".into(), vec![host]);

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
            apply_thread_label_assignment(labels, "u_99", Some(1));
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
}
