use std::path::PathBuf;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::common::data_dir::AppPaths;
use crate::protocol::messaging::{ChatMessage, MessageKind};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredMessage {
    pub msg_id: String,
    pub thread_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub text: String,
    pub msg_type: String,
    pub ts: i64,
    pub is_outgoing: bool,
    pub raw_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredThread {
    pub thread_id: String,
    pub name: String,
    pub is_group: bool,
    pub last_ts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MessageCursor {
    pub before_ts: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_msg_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MessagePage {
    pub messages: Vec<StoredMessage>,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<MessageCursor>,
}

pub struct MessageStore {
    pub conn: Connection,
}

impl MessageStore {
    /// Startup preload count per thread; deeper history loads on demand via `LoadGroupHistory`.
    pub const PRELOAD_MSGS: usize = 20;
}

/// Falls back to legacy `zalo_history.db` when `uin` is empty.
pub fn db_path_for_account(paths: &AppPaths, uin: &str) -> PathBuf {
    if uin.is_empty() {
        paths.legacy_history_db()
    } else {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort accounts directory creation before path construction"
        )]
        let _ = std::fs::create_dir_all(paths.accounts_dir());
        paths.account_history_db(uin)
    }
}

pub(super) fn parse_non_empty_mention_array(val: &serde_json::Value) -> Option<serde_json::Value> {
    match val {
        serde_json::Value::Array(items) if !items.is_empty() => Some(val.clone()),
        serde_json::Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            match serde_json::from_str::<serde_json::Value>(trimmed).ok()? {
                serde_json::Value::Array(items) if !items.is_empty() => {
                    Some(serde_json::Value::Array(items))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn extract_cacheable_mentions(m: &ChatMessage) -> Option<serde_json::Value> {
    for key in ["mentions", "mentionInfo", "mentionsList"] {
        if let Some(parsed) = m
            .wire_ref
            .fields
            .get(key)
            .and_then(parse_non_empty_mention_array)
        {
            return Some(parsed);
        }
    }
    m.history_source
        .as_ref()
        .and_then(|src| src.get("meta"))
        .and_then(|meta| meta.get("mentionsList"))
        .and_then(parse_non_empty_mention_array)
}

impl From<&ChatMessage> for StoredMessage {
    fn from(m: &ChatMessage) -> Self {
        let mut meta = serde_json::Map::new();
        let msg_type = if m.kind == MessageKind::Call {
            "chat.call".to_string()
        } else if let Some(sid) = m.sticker_id {
            let cid = m.sticker_cate_id.unwrap_or(0);
            let st = m.sticker_type.unwrap_or(7);
            meta.insert("stickerId".into(), serde_json::json!(sid));
            meta.insert("cateId".into(), serde_json::json!(cid));
            meta.insert("type".into(), serde_json::json!(st));
            "chat.sticker".to_string()
        } else {
            "chat.text".to_string()
        };
        if let Some(outcome) = m.call_outcome {
            meta.insert("call_outcome".into(), serde_json::json!(outcome));
        }
        if let Some(duration_secs) = m.call_duration_secs {
            meta.insert(
                "call_duration_secs".into(),
                serde_json::json!(duration_secs),
            );
        }
        if let Some(ref rid) = m.reply_to_id {
            meta.insert("reply_to_id".into(), serde_json::json!(rid));
        }
        if let Some(ref rsender) = m.reply_to_sender {
            meta.insert("reply_to_sender".into(), serde_json::json!(rsender));
        }
        if let Some(ref rtext) = m.reply_to_text {
            meta.insert("reply_to_text".into(), serde_json::json!(rtext));
        }
        if !m.reactions.is_empty() {
            meta.insert("reactions".into(), serde_json::json!(m.reactions));
        }
        if m.is_pinned {
            meta.insert("is_pinned".into(), serde_json::json!(true));
        }
        if m.is_starred {
            meta.insert("is_starred".into(), serde_json::json!(true));
        }
        if let Some(lurl) = &m.link_url {
            meta.insert("link_url".into(), serde_json::json!(lurl));
        }
        if let Some(ltitle) = &m.link_title {
            meta.insert("link_title".into(), serde_json::json!(ltitle));
        }
        if let Some(ldesc) = &m.link_desc {
            meta.insert("link_desc".into(), serde_json::json!(ldesc));
        }
        if let Some(lthumb) = &m.link_thumb {
            meta.insert("link_thumb".into(), serde_json::json!(lthumb));
        }
        if let Some(lsrc) = &m.link_src {
            meta.insert("link_src".into(), serde_json::json!(lsrc));
        }
        if !m.client_message_id.is_empty() {
            meta.insert(
                "client_message_id".into(),
                serde_json::json!(m.client_message_id),
            );
        }
        if let Some(mentions) = extract_cacheable_mentions(m) {
            meta.insert("mentions".into(), mentions);
        }
        let raw_json = if meta.is_empty() {
            String::new()
        } else {
            serde_json::Value::Object(meta).to_string()
        };
        Self {
            msg_id: if !m.id.is_empty() {
                m.id.clone()
            } else {
                format!("msg_{}", m.ts)
            },
            thread_id: String::new(),
            sender_id: if m.is_outgoing {
                "0".into()
            } else if let Some(uid) = m
                .sender_id
                .as_deref()
                .map(str::trim)
                .filter(|uid| !uid.is_empty())
            {
                uid.to_string()
            } else if !m.sender.trim().is_empty()
                && m.sender.trim().chars().all(|c| c.is_ascii_digit())
            {
                m.sender.trim().to_string()
            } else {
                String::new()
            },
            sender_name: m.sender.clone(),
            text: m.text.clone(),
            msg_type,
            ts: m.ts,
            is_outgoing: m.is_outgoing,
            raw_json,
        }
    }
}
