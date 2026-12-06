use std::path::PathBuf;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::common::data_dir::AppPaths;
use crate::protocol::messaging::model::{CallOutcome, MessageKind, WireMessageRef};
use crate::protocol::messaging::{ChatMessage, RECALLED_PLACEHOLDER};
use crate::protocol::wire::{opt_string, opt_u64, WireData};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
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
    #[serde(default)]
    pub is_recalled: bool,
}

impl StoredMessage {
    pub(crate) const SELECT_COLS: &'static str =
        "msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json, is_recalled";

    pub(crate) const SELECT_COLS_QUALIFIED: &'static str =
        "m.msg_id, m.thread_id, m.sender_id, m.sender_name, m.text, m.msg_type, m.ts, m.is_outgoing, m.raw_json, m.is_recalled";

    pub(crate) fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        let is_outgoing_num: i64 = row.get(7).unwrap_or(0);
        let is_recalled_num: i64 = row.get(9).unwrap_or(0);
        Ok(Self {
            msg_id: row.get(0)?,
            thread_id: row.get(1)?,
            sender_id: row.get(2).unwrap_or_default(),
            sender_name: row.get(3).unwrap_or_default(),
            text: row.get(4).unwrap_or_default(),
            msg_type: row.get(5).unwrap_or_default(),
            ts: row.get(6).unwrap_or(0),
            is_outgoing: is_outgoing_num != 0,
            raw_json: row.get(8).unwrap_or_default(),
            is_recalled: is_recalled_num != 0,
        })
    }

    pub fn client_message_id(&self) -> Option<String> {
        if self.raw_json.is_empty() {
            return None;
        }
        serde_json::from_str::<CachedMessageWireData>(&self.raw_json)
            .ok()
            .and_then(|meta| meta.client_message_id())
    }

    pub fn set_reaction(&mut self, reaction: &str) {
        self.apply_reaction(reaction, false);
    }

    pub fn apply_reaction(&mut self, reaction: &str, remove: bool) {
        let mut map = match serde_json::from_str::<serde_json::Value>(&self.raw_json) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        let mut list: Vec<String> = map
            .get("reactions")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if remove {
            if reaction.is_empty() {
                list.clear();
            } else {
                list.retain(|r| r != reaction);
            }
        } else if !reaction.is_empty() && !list.iter().any(|r| r == reaction) {
            list.push(reaction.to_string());
        }
        map.insert("reactions".into(), serde_json::json!(list));
        self.raw_json = serde_json::Value::Object(map).to_string();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredThread {
    pub thread_id: String,
    pub name: String,
    pub is_group: bool,
    pub last_ts: i64,
}

impl StoredThread {
    pub(crate) const SELECT_COLS: &'static str = "thread_id, name, is_group, last_ts";

    pub(crate) fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        let is_group_num: i64 = row.get(2).unwrap_or(0);
        Ok(Self {
            thread_id: row.get(0)?,
            name: row.get(1).unwrap_or_default(),
            is_group: is_group_num != 0,
            last_ts: row.get(3).unwrap_or(0),
        })
    }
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
    pub(crate) conn: Connection,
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

pub(crate) fn normalize_ts_ms(ts: i64) -> i64 {
    if ts > 0 && ts < 10_000_000_000 {
        ts.saturating_mul(1000)
    } else {
        ts
    }
}

/// `messages.raw_json` schema; newest `raw_json` wins on upsert.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CachedMessageWireData {
    #[serde(rename = "stickerId")]
    pub sticker_id_camel: Option<serde_json::Value>,
    #[serde(rename = "id")]
    pub id: Option<serde_json::Value>,
    #[serde(rename = "cateId")]
    pub cate_id: Option<serde_json::Value>,
    #[serde(rename = "catId")]
    pub cat_id: Option<serde_json::Value>,
    #[serde(rename = "type")]
    pub sticker_type: Option<serde_json::Value>,
    #[serde(rename = "reply_to_id")]
    pub reply_to_id: Option<serde_json::Value>,
    #[serde(rename = "reply_to_sender")]
    pub reply_to_sender: Option<serde_json::Value>,
    #[serde(rename = "reply_to_text")]
    pub reply_to_text: Option<serde_json::Value>,
    #[serde(rename = "quote")]
    pub quote: Option<serde_json::Value>,
    #[serde(rename = "reactions")]
    pub reactions: Option<Vec<serde_json::Value>>,
    #[serde(rename = "is_pinned")]
    pub is_pinned: Option<serde_json::Value>,
    #[serde(rename = "is_starred")]
    pub is_starred: Option<serde_json::Value>,
    #[serde(rename = "link_url")]
    pub link_url: Option<serde_json::Value>,
    #[serde(rename = "link_title")]
    pub link_title: Option<serde_json::Value>,
    #[serde(rename = "link_desc")]
    pub link_desc: Option<serde_json::Value>,
    #[serde(rename = "link_thumb")]
    pub link_thumb: Option<serde_json::Value>,
    #[serde(rename = "link_src")]
    pub link_src: Option<serde_json::Value>,
    #[serde(rename = "client_message_id")]
    pub client_message_id: Option<serde_json::Value>,
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<serde_json::Value>,
    #[serde(rename = "call_outcome")]
    pub call_outcome: Option<serde_json::Value>,
    #[serde(rename = "call_duration_secs")]
    pub call_duration_secs: Option<serde_json::Value>,
    #[serde(rename = "mentions")]
    pub mentions: Option<serde_json::Value>,
    #[serde(rename = "mentionsList")]
    pub mentions_list: Option<serde_json::Value>,
    #[serde(rename = "rich_card")]
    pub rich_card: Option<serde_json::Value>,
}

impl CachedMessageWireData {
    pub fn sticker_id(&self) -> Option<u64> {
        opt_u64(self.sticker_id_camel.as_ref()).or_else(|| opt_u64(self.id.as_ref()))
    }

    pub fn sticker_cate_id(&self) -> Option<u64> {
        opt_u64(self.cate_id.as_ref()).or_else(|| opt_u64(self.cat_id.as_ref()))
    }

    pub fn sticker_type(&self) -> Option<u32> {
        opt_u64(self.sticker_type.as_ref()).map(|n| n as u32)
    }

    pub fn reply_to_id(&self) -> Option<String> {
        opt_string(self.reply_to_id.as_ref()).or_else(|| {
            self.quote
                .as_ref()
                .and_then(
                    crate::protocol::messaging::polling::parse::QuoteWireData::from_wire_value,
                )
                .and_then(|q| q.message_id())
        })
    }

    pub fn reply_to_sender(&self) -> Option<String> {
        opt_string(self.reply_to_sender.as_ref()).or_else(|| {
            self.quote
                .as_ref()
                .and_then(
                    crate::protocol::messaging::polling::parse::QuoteWireData::from_wire_value,
                )
                .and_then(|q| q.sender())
        })
    }

    pub fn reply_to_text(&self) -> Option<String> {
        opt_string(self.reply_to_text.as_ref()).or_else(|| {
            self.quote
                .as_ref()
                .and_then(
                    crate::protocol::messaging::polling::parse::QuoteWireData::from_wire_value,
                )
                .and_then(|q| q.text())
        })
    }

    pub fn reactions(&self) -> Vec<String> {
        self.reactions
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    }

    pub fn is_pinned(&self) -> bool {
        self.is_pinned
            .as_ref()
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    pub fn is_starred(&self) -> bool {
        self.is_starred
            .as_ref()
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    pub fn link_url(&self) -> Option<String> {
        opt_string(self.link_url.as_ref())
    }

    pub fn link_title(&self) -> Option<String> {
        opt_string(self.link_title.as_ref())
    }

    pub fn link_desc(&self) -> Option<String> {
        opt_string(self.link_desc.as_ref())
    }

    pub fn link_thumb(&self) -> Option<String> {
        opt_string(self.link_thumb.as_ref())
    }

    pub fn link_src(&self) -> Option<String> {
        opt_string(self.link_src.as_ref())
    }

    pub fn client_message_id(&self) -> Option<String> {
        opt_string(self.client_message_id.as_ref()).or_else(|| opt_string(self.cli_msg_id.as_ref()))
    }

    pub fn call_outcome(&self) -> Option<CallOutcome> {
        self.call_outcome
            .as_ref()
            .and_then(|v| serde_json::from_value::<CallOutcome>(v.clone()).ok())
    }

    pub fn call_duration_secs(&self) -> Option<u64> {
        opt_u64(self.call_duration_secs.as_ref())
    }

    pub fn mentions(&self) -> Option<serde_json::Value> {
        [self.mentions.as_ref(), self.mentions_list.as_ref()]
            .into_iter()
            .flatten()
            .find_map(parse_non_empty_mention_array)
    }
}

fn parse_non_empty_mention_array(val: &serde_json::Value) -> Option<serde_json::Value> {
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
        let is_recalled = m.is_recalled_message();
        let msg_type = if is_recalled && !m.has_original_content() {
            "chat.undo".to_string()
        } else if m.kind == MessageKind::Call {
            "chat.call".to_string()
        } else if let Some(sid) = m.sticker_id {
            let cid = m.sticker_cate_id.unwrap_or(0);
            let st = m.sticker_type.unwrap_or(7);
            meta.insert("stickerId".into(), serde_json::json!(sid));
            meta.insert("cateId".into(), serde_json::json!(cid));
            meta.insert("type".into(), serde_json::json!(st));
            "chat.sticker".to_string()
        } else {
            m.kind.canonical_wire_name().to_string()
        };
        if let Some(ref card) = m.rich_card {
            if let Ok(val) = serde_json::to_value(card) {
                meta.insert("rich_card".into(), val);
            }
        }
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
            is_recalled,
        }
    }
}

pub(crate) fn stored_message_to_chat_message(sm: StoredMessage) -> ChatMessage {
    let time = if sm.ts > 0 {
        crate::clock::message_time(sm.ts)
    } else {
        String::new()
    };
    let mut sticker_id = None;
    let mut sticker_cate_id = None;
    let mut sticker_type = None;
    let mut reply_to_id = None;
    let mut reply_to_sender = None;
    let mut reply_to_text = None;
    let mut reactions = Vec::new();
    let mut is_pinned = false;
    let mut is_starred = false;
    let mut link_url = None;
    let mut link_title = None;
    let mut link_desc = None;
    let mut link_thumb = None;
    let mut link_src = None;
    let mut call_outcome = None;
    let mut call_duration_secs = None;
    let mut rich_card = None;
    let mut client_message_id = String::new();
    let mut wire_ref = WireMessageRef::default();
    if !sm.raw_json.is_empty() {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&sm.raw_json) {
            let cached = CachedMessageWireData::from_value(&val);
            sticker_id = cached.sticker_id();
            sticker_cate_id = cached.sticker_cate_id();
            sticker_type = cached.sticker_type();
            reply_to_id = cached.reply_to_id();
            reply_to_sender = cached.reply_to_sender();
            reply_to_text = cached.reply_to_text();
            let r_summaries = crate::protocol::messaging::reactions::parse_reactions(&val);
            if !r_summaries.is_empty() {
                reactions = crate::protocol::messaging::reactions::legacy_emojis(&r_summaries);
            } else {
                reactions = cached.reactions();
            }
            is_pinned = cached.is_pinned();
            is_starred = cached.is_starred();
            link_url = cached.link_url();
            link_title = cached.link_title();
            link_desc = cached.link_desc();
            link_thumb = cached.link_thumb();
            link_src = cached.link_src();
            call_outcome = cached.call_outcome();
            call_duration_secs = cached.call_duration_secs();
            if let Some(ref rc) = cached.rich_card {
                rich_card = serde_json::from_value(rc.clone()).ok();
            }
            if let Some(cid) = cached.client_message_id() {
                client_message_id = cid;
            }
            if let Some(mentions) = cached.mentions() {
                wire_ref.fields.insert("mentions".into(), mentions);
            }
        }
    }
    let sender_id_opt = if !sm.sender_id.is_empty() {
        Some(sm.sender_id.clone())
    } else if sm.sender_name.chars().all(|c| c.is_ascii_digit()) && !sm.sender_name.is_empty() {
        Some(sm.sender_name.clone())
    } else {
        None
    };
    let is_recalled = sm.is_recalled
        || matches!(sm.msg_type.as_str(), "chat.undo" | "undo" | "31")
        || sm.text.trim() == RECALLED_PLACEHOLDER;
    ChatMessage {
        kind: MessageKind::from_wire_name(&sm.msg_type),
        id: sm.msg_id,
        sender: if !sm.sender_name.is_empty() {
            sm.sender_name
        } else {
            sm.sender_id
        },
        sender_id: sender_id_opt,
        text: sm.text,
        time,
        is_outgoing: sm.is_outgoing,
        ts: sm.ts,
        sticker_id,
        sticker_cate_id,
        sticker_type,
        reply_to_id,
        reply_to_sender,
        reply_to_text,
        reactions,
        is_pinned,
        is_starred,
        is_recalled,
        link_url,
        link_title,
        link_desc,
        link_thumb,
        link_src,
        call_outcome,
        call_duration_secs,
        rich_card,
        client_message_id,
        wire_ref,
        ..Default::default()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use crate::protocol::messaging::Thread;
    use crate::storage::migrations::CURRENT_SCHEMA_VERSION;
    use crate::storage::threads::persist_threads;

    #[test]
    fn test_persist_and_load_client_message_id() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let t = Thread {
            id: "user_99".into(),
            name: "Test Client Msg ID".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "srv_99".into(),
                client_message_id: "cli_123456789".into(),
                sender: "Peer".into(),
                text: "Hello with cli id".into(),
                time: "12:00".into(),
                is_outgoing: false,
                ts: 1731215400000,
                ..Default::default()
            }],
            ..Default::default()
        };
        persist_threads(&mut store, std::slice::from_ref(&t)).unwrap();
        let mut loaded = vec![Thread {
            id: "user_99".into(),
            name: "Test Client Msg ID".into(),
            is_group: false,
            ..Default::default()
        }];
        store.hydrate_threads(&mut loaded, 10).unwrap();
        assert_eq!(loaded[0].messages.len(), 1);
        assert_eq!(loaded[0].messages[0].client_message_id, "cli_123456789");
    }

    #[test]
    fn persist_and_hydrate_roundtrips_mentions_from_wire_ref_and_mention_info() {
        let mut store = MessageStore::open(":memory:").unwrap();

        let mut live_wire = WireMessageRef::default();
        live_wire.fields.insert(
            "mentions".into(),
            serde_json::json!([{ "uid": "user-1", "pos": 0, "len": 18, "type": 0 }]),
        );

        let mut string_wire = WireMessageRef::default();
        string_wire.fields.insert(
            "mentionInfo".into(),
            serde_json::json!(r#"[{"uid":"-1","pos":0,"len":4,"type":1}]"#),
        );

        let t = Thread {
            id: "group_42".into(),
            name: "Group Mentions".into(),
            is_group: true,
            messages: vec![
                ChatMessage {
                    id: "srv_m1".into(),
                    sender: "Duy Lam".into(),
                    text: "@Nguyễn Quốc Đương nộp báo cáo".into(),
                    time: "10:51".into(),
                    is_outgoing: false,
                    ts: 1_731_215_400_000,
                    wire_ref: live_wire,
                    ..Default::default()
                },
                ChatMessage {
                    id: "srv_m2".into(),
                    sender: "Tôi".into(),
                    text: "@all vào họp".into(),
                    time: "10:52".into(),
                    is_outgoing: true,
                    ts: 1_731_215_460_000,
                    wire_ref: string_wire,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        persist_threads(&mut store, std::slice::from_ref(&t)).unwrap();
        let mut loaded = vec![Thread {
            id: "group_42".into(),
            name: "Group Mentions".into(),
            is_group: true,
            ..Default::default()
        }];
        store.hydrate_threads(&mut loaded, 10).unwrap();
        assert_eq!(loaded[0].messages.len(), 2);
        assert_eq!(
            loaded[0].messages[0].wire_ref.fields.get("mentions"),
            Some(&serde_json::json!([{ "uid": "user-1", "pos": 0, "len": 18, "type": 0 }]))
        );
        assert_eq!(
            loaded[0].messages[1].wire_ref.fields.get("mentions"),
            Some(&serde_json::json!([{ "uid": "-1", "pos": 0, "len": 4, "type": 1 }]))
        );
    }

    #[test]
    fn call_message_roundtrips_outcome_and_duration_without_extra_schema_columns() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            ver, CURRENT_SCHEMA_VERSION,
            "schema version should match CURRENT_SCHEMA_VERSION"
        );

        let call_msg = ChatMessage {
            id: "call_9001".into(),
            kind: MessageKind::Call,
            sender: "Tôi".into(),
            sender_id: Some("0".into()),
            text: "Cuộc gọi thoại (01:23)".into(),
            time: "12:00".into(),
            is_outgoing: true,
            ts: 1_700_000_000_000,
            call_outcome: Some(CallOutcome::Completed),
            call_duration_secs: Some(83),
            ..Default::default()
        };

        let mut sm = StoredMessage::from(&call_msg);
        sm.thread_id = "peer-1".into();
        assert_eq!(sm.msg_type, "chat.call");

        assert!(store.upsert_message(&sm).unwrap());
        assert!(!store.upsert_message(&sm).unwrap());

        let mut threads = vec![Thread {
            id: "peer-1".into(),
            name: "Bạn bè".into(),
            ..Default::default()
        }];
        store.hydrate_threads(&mut threads, 20).unwrap();

        assert_eq!(threads[0].messages.len(), 1);
        let hydrated = &threads[0].messages[0];
        assert_eq!(hydrated.id, "call_9001");
        assert_eq!(hydrated.kind, MessageKind::Call);
        assert_eq!(hydrated.call_outcome, Some(CallOutcome::Completed));
        assert_eq!(hydrated.call_duration_secs, Some(83));
    }

    #[test]
    fn stored_message_client_message_id_reads_both_wire_keys_and_handles_empty() {
        let mut msg = StoredMessage {
            msg_id: "m1".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: "hi".into(),
            msg_type: "chat.text".into(),
            ts: 1000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        };
        assert_eq!(msg.client_message_id(), None);

        msg.raw_json = r#"{"client_message_id":"cli_123"}"#.into();
        assert_eq!(msg.client_message_id().as_deref(), Some("cli_123"));

        msg.raw_json = r#"{"cliMsgId":"987654321"}"#.into();
        assert_eq!(msg.client_message_id().as_deref(), Some("987654321"));

        msg.raw_json = "not-json".into();
        assert_eq!(msg.client_message_id(), None);
    }

    #[test]
    fn stored_message_set_reaction_preserves_metadata_and_handles_non_object_json() {
        let mut msg = StoredMessage {
            msg_id: "m1".into(),
            thread_id: "t1".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: "hi".into(),
            msg_type: "chat.text".into(),
            ts: 1000,
            is_outgoing: false,
            raw_json: r#"{"client_message_id":"cli_42","is_pinned":true}"#.into(),
            is_recalled: false,
        };

        msg.set_reaction("/-heart");
        assert_eq!(msg.client_message_id().as_deref(), Some("cli_42"));
        let hydrated = stored_message_to_chat_message(msg.clone());
        assert!(hydrated.is_pinned);
        assert_eq!(hydrated.reactions, vec!["❤️".to_string()]);

        // Non-object raw_json must coerce to a JSON object instead of failing or dropping the reaction.
        msg.raw_json = "[]".into();
        msg.set_reaction("/-strong");
        let hydrated2 = stored_message_to_chat_message(msg);
        assert_eq!(hydrated2.reactions, vec!["👍".to_string()]);
    }

    #[test]
    fn rich_card_and_canonical_msg_type_roundtrip_without_schema_bump() {
        let mut cm = ChatMessage {
            kind: MessageKind::Location,
            id: "loc-1".into(),
            sender: "Alice".into(),
            text: "Ben Thanh".into(),
            ts: 1_700_000_000_000,
            rich_card: Some(
                crate::protocol::messaging::cards::RichCardPayload::Location(
                    crate::protocol::messaging::cards::LocationCard {
                        title: "Ben Thanh".into(),
                        description: "District 1".into(),
                        href: Some("https://maps.google.com/?q=10.77,106.69".into()),
                        latitude: Some(10.77),
                        longitude: Some(106.69),
                        ..Default::default()
                    },
                ),
            ),
            ..Default::default()
        };
        let stored = StoredMessage::from(&cm);
        assert_eq!(stored.msg_type, "chat.location.new");
        let hydrated = stored_message_to_chat_message(stored);
        assert_eq!(hydrated.kind, MessageKind::Location);
        assert_eq!(hydrated.rich_card, cm.rich_card);

        cm.kind = MessageKind::Oa;
        cm.rich_card = Some(crate::protocol::messaging::cards::RichCardPayload::Oa(
            crate::protocol::messaging::cards::OaCardList { items: Vec::new() },
        ));
        let stored_oa = StoredMessage::from(&cm);
        assert_eq!(stored_oa.msg_type, "chat.list.action");
        let hydrated_oa = stored_message_to_chat_message(stored_oa);
        assert!(hydrated_oa.is_oa());
    }

    #[test]
    fn stored_message_hydrates_stringified_quote_metadata() {
        let sm = StoredMessage {
            msg_id: "m-quote-1".into(),
            thread_id: "t-1".into(),
            sender_id: "0".into(),
            sender_name: "Me".into(),
            text: "reply".into(),
            msg_type: "webchat".into(),
            ts: 1_700_000_000_000,
            is_outgoing: true,
            raw_json: serde_json::json!({
                "quote": r#"{"globalMsgId":"m-orig","fromD":"Duy Lam","msg":"original"}"#
            })
            .to_string(),
            is_recalled: false,
        };
        let hydrated = stored_message_to_chat_message(sm);
        assert_eq!(hydrated.reply_to_id.as_deref(), Some("m-orig"));
        assert_eq!(hydrated.reply_to_sender.as_deref(), Some("Duy Lam"));
        assert_eq!(hydrated.reply_to_text.as_deref(), Some("original"));
    }
}
