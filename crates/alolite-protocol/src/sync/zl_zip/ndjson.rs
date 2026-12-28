//! NDJSON parsing and V0 `.zb` XOR decoding for `.zl.zip` database dumps.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::types::{ZlZipConversationRecord, ZlZipDumpFormat, ZlZipMessageRecord};
use crate::messaging::attachments::jxl_to_jpg_url;
use crate::wire::val_i64;

/// Decodes V0 `.zb` message strings using repeating-key UTF-16 code-unit XOR (`charCodeAt`).
#[must_use]
pub fn xor_decode_zb_message(raw: &str, dkey: &str) -> String {
    if raw.is_empty() || dkey.is_empty() {
        return raw.to_string();
    }
    let key_units: Vec<u16> = dkey.encode_utf16().collect();
    if key_units.is_empty() {
        return raw.to_string();
    }
    let decoded: Vec<u16> = raw
        .encode_utf16()
        .enumerate()
        .map(|(i, unit)| unit ^ key_units[i % key_units.len()])
        .collect();
    String::from_utf16_lossy(&decoded)
}

fn value_as_nonempty_string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn normalize_ts_ms(ts: i64) -> i64 {
    if ts > 0 && ts < 10_000_000_000 {
        ts.saturating_mul(1000)
    } else {
        ts
    }
}

/// Parses one NDJSON line from `<uid>_zconversation.{zdb,zb}`.
#[must_use]
pub fn parse_zconversation_line(line: &str) -> Option<ZlZipConversationRecord> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let obj = val.as_object()?;
    let user_id = value_as_nonempty_string(obj.get("userId"))?;
    let display_name = value_as_nonempty_string(obj.get("zaloName"))
        .or_else(|| value_as_nonempty_string(obj.get("displayName")))
        .or_else(|| value_as_nonempty_string(obj.get("name")));
    let is_group =
        user_id.starts_with('g') || obj.get("isGroup").and_then(Value::as_bool).unwrap_or(false);
    let responded_by_me = match obj.get("respondedByMe") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    };
    let num_msg = val_i64(obj.get("numMsg")).unwrap_or(0).max(0) as u64;
    Some(ZlZipConversationRecord {
        user_id,
        display_name,
        is_group,
        first_sms_local_id: value_as_nonempty_string(obj.get("firstSmsLocalId")),
        last_sms_local_id: value_as_nonempty_string(obj.get("lastSmsLocalId")),
        responded_by_me,
        num_msg,
    })
}

fn normalize_msg_type(raw: Option<&Value>) -> &'static str {
    match raw {
        Some(Value::String(s)) => match s.as_str() {
            "MSG_PHOTO" | "MSG_PHOTO_2" | "chat.photo" => "chat.photo",
            "MSG_VIDEO" | "chat.video" => "chat.video",
            "MSG_FILE" | "share.file" | "chat.file" => "chat.file",
            "MSG_STICKER" | "chat.sticker" => "chat.sticker",
            "MSG_LINK" | "chat.recommended" | "chat.link" => "chat.link",
            "MSG_DOODLE" | "chat.doodle" => "chat.photo",
            "MSG_VOICE" | "chat.voice" => "chat.voice",
            _ => "chat.text",
        },
        Some(Value::Number(n)) => match n.as_i64().unwrap_or(1) {
            2 | 3 => "chat.photo",
            4 => "chat.sticker",
            6 => "chat.link",
            18 => "chat.video",
            19 => "chat.file",
            _ => "chat.text",
        },
        _ => "chat.text",
    }
}

fn extract_path_basename(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let base = without_query.rsplit(['/', '\\']).next()?.trim();
    (!base.is_empty()).then(|| base.to_string())
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !item.is_empty() && !list.iter().any(|existing| existing == &item) {
        list.push(item);
    }
}

fn parse_message_payload(
    raw_msg: Option<&Value>,
    format: ZlZipDumpFormat,
    dkey: &str,
    msg_type: &mut String,
) -> (String, Map<String, Value>, Vec<String>, Vec<String>) {
    let mut meta = Map::new();
    let mut remote_urls = Vec::new();
    let mut media_hints = Vec::new();

    let decoded_val: Option<Value> = match raw_msg {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let text = match format {
                ZlZipDumpFormat::V0Zb => xor_decode_zb_message(s, dkey),
                ZlZipDumpFormat::V4Zdb => s.clone(),
            };
            match serde_json::from_str::<Value>(&text) {
                Ok(parsed) => Some(parsed),
                Err(_) => return (text, meta, remote_urls, media_hints),
            }
        }
        Some(other) => Some(other.clone()),
    };

    let Some(val) = decoded_val else {
        return (String::new(), meta, remote_urls, media_hints);
    };

    if let Some(s) = val.as_str() {
        return (s.to_string(), meta, remote_urls, media_hints);
    }

    if let Some(obj) = val.as_object() {
        let ori = value_as_nonempty_string(obj.get("oriUrl"))
            .or_else(|| value_as_nonempty_string(obj.get("normalUrl")))
            .map(|u| jxl_to_jpg_url(&u));
        let thumb = value_as_nonempty_string(obj.get("thumbUrl"))
            .or_else(|| value_as_nonempty_string(obj.get("thumb")))
            .map(|u| jxl_to_jpg_url(&u));
        let href = value_as_nonempty_string(obj.get("href"));
        let title = value_as_nonempty_string(obj.get("title"));
        let desc = value_as_nonempty_string(obj.get("description"))
            .or_else(|| value_as_nonempty_string(obj.get("desc")));

        if let Some(u) = &ori {
            push_unique(&mut remote_urls, u.clone());
            if let Some(b) = extract_path_basename(u) {
                push_unique(&mut media_hints, b);
            }
        }
        if let Some(u) = &thumb {
            push_unique(&mut remote_urls, u.clone());
            if let Some(b) = extract_path_basename(u) {
                push_unique(&mut media_hints, b);
            }
        }
        if let Some(u) = &href {
            push_unique(&mut remote_urls, u.clone());
            if let Some(b) = extract_path_basename(u) {
                push_unique(&mut media_hints, b);
            }
        }
        if let Some(t) = &title {
            if t.contains('.') && !t.contains('/') && !t.contains('\\') {
                push_unique(&mut media_hints, t.clone());
            }
        }
        if let Some(params_val) = obj.get("params") {
            let params_obj = match params_val {
                Value::Object(m) => Some(m.clone()),
                Value::String(s) => serde_json::from_str::<Value>(s)
                    .ok()
                    .and_then(|v| v.as_object().cloned()),
                _ => None,
            };
            if let Some(pm) = params_obj {
                for key in ["fileName", "filename", "checksum", "oriName"] {
                    if let Some(v) = value_as_nonempty_string(pm.get(key)) {
                        if let Some(b) = extract_path_basename(&v) {
                            push_unique(&mut media_hints, b);
                        }
                    }
                }
            }
        }

        if msg_type == "chat.sticker" || obj.contains_key("catId") || obj.contains_key("cateId") {
            if let Some(sid) = obj.get("id").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            }) {
                *msg_type = "chat.sticker".to_string();
                let cid = val_i64(obj.get("catId").or_else(|| obj.get("cateId")))
                    .unwrap_or(0)
                    .max(0) as u64;
                let stype = val_i64(obj.get("type")).unwrap_or(0).max(0) as u64;
                meta.insert("stickerId".into(), Value::from(sid));
                meta.insert("cateId".into(), Value::from(cid));
                meta.insert(
                    "type".into(),
                    Value::from(if stype == 0 { 7 } else { stype }),
                );
                return ("[Nhãn dán]".to_string(), meta, remote_urls, media_hints);
            }
        }

        if msg_type == "chat.photo" || ori.is_some() {
            if msg_type == "chat.text" {
                *msg_type = "chat.photo".to_string();
            }
            if let Some(u) = ori.or_else(|| href.clone()) {
                meta.insert("link_url".into(), Value::String(u));
            }
            if let Some(t) = thumb {
                meta.insert("link_thumb".into(), Value::String(t));
            }
            let label = title.unwrap_or_else(|| "[Hình ảnh]".to_string());
            meta.insert("link_title".into(), Value::String(label.clone()));
            meta.insert(
                "link_src".into(),
                Value::String("Hình ảnh Zalo".to_string()),
            );
            return (label, meta, remote_urls, media_hints);
        }

        if let Some(u) = &href {
            meta.insert("link_url".into(), Value::String(u.clone()));
        }
        if let Some(t) = &title {
            meta.insert("link_title".into(), Value::String(t.clone()));
        }
        if let Some(d) = &desc {
            meta.insert("link_desc".into(), Value::String(d.clone()));
        }
        if let Some(th) = &thumb {
            meta.insert("link_thumb".into(), Value::String(th.clone()));
        }

        let fallback = title
            .or(desc)
            .or(href)
            .unwrap_or_else(|| match msg_type.as_str() {
                "chat.video" => "[Video]".to_string(),
                "chat.file" => "[Tệp đính kèm]".to_string(),
                _ => String::new(),
            });
        return (fallback, meta, remote_urls, media_hints);
    }

    (val.to_string(), meta, remote_urls, media_hints)
}

/// Parses one NDJSON line from `<uid>_zmessage.{zdb,zb}` and strips transient fields (`actionId`, `zglobalMsgId`).
#[must_use]
pub fn parse_zmessage_line(
    line: &str,
    format: ZlZipDumpFormat,
    dkey: &str,
) -> Option<ZlZipMessageRecord> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let obj = val.as_object()?;
    let msg_id = value_as_nonempty_string(obj.get("msgId"))?;
    let cli_msg_id = value_as_nonempty_string(obj.get("cliMsgId"));
    let from_uid = value_as_nonempty_string(obj.get("fromUid")).unwrap_or_else(|| "0".into());
    let to_uid = value_as_nonempty_string(obj.get("toUid")).unwrap_or_default();
    let sender_name = value_as_nonempty_string(obj.get("dName")).unwrap_or_default();

    let send_ts = val_i64(obj.get("sendDttm")).unwrap_or(0);
    let server_ts = val_i64(obj.get("serverTime")).unwrap_or(0);
    let ts_ms = normalize_ts_ms(if send_ts > 0 { send_ts } else { server_ts });

    let is_starred = match obj.get("staredDttm") {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) > 0,
        Some(Value::String(s)) => !s.trim().is_empty() && s.trim() != "0",
        Some(Value::Bool(b)) => *b,
        _ => false,
    };

    let local_path = value_as_nonempty_string(obj.get("localPath"));
    let mut msg_type = normalize_msg_type(obj.get("msgType")).to_string();
    let (text, mut meta, remote_urls, mut media_file_hints) =
        parse_message_payload(obj.get("message"), format, dkey, &mut msg_type);

    if let Some(ref lp) = local_path {
        if let Some(base) = extract_path_basename(lp) {
            push_unique(&mut media_file_hints, base);
        }
    }
    if let Some(ref cid) = cli_msg_id {
        meta.insert("client_message_id".into(), Value::String(cid.clone()));
    }
    if is_starred {
        meta.insert("is_starred".into(), Value::Bool(true));
    }
    if let Some(quote) = obj.get("quote").filter(|v| !v.is_null()) {
        if let Some(qs) = quote.as_str() {
            if !qs.is_empty() {
                meta.insert("quote".into(), Value::String(qs.to_string()));
            }
        } else {
            meta.insert("quote".into(), quote.clone());
        }
    }

    // Explicitly never carry transient `actionId` or `zglobalMsgId` into persisted metadata.
    meta.remove("actionId");
    meta.remove("zglobalMsgId");

    Some(ZlZipMessageRecord {
        msg_id,
        cli_msg_id,
        from_uid,
        to_uid,
        sender_name,
        msg_type,
        ts_ms,
        text,
        is_starred,
        local_path,
        remote_urls,
        media_file_hints,
        meta,
    })
}

/// Deduplicates a batch of parsed backup messages by `msg_id`, keeping the first occurrence.
#[must_use]
pub fn deduplicate_message_records(records: Vec<ZlZipMessageRecord>) -> Vec<ZlZipMessageRecord> {
    let mut seen: HashMap<String, ()> = HashMap::with_capacity(records.len());
    let mut out = Vec::with_capacity(records.len());
    for rec in records {
        if seen.insert(rec.msg_id.clone(), ()).is_none() {
            out.push(rec);
        }
    }
    out
}
