use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clock::message_time;
use crate::protocol::messaging::attachments::{
    extract_link_info, is_zalo_photo_cdn_url, resolve_attachment_file_name,
};
use crate::protocol::messaging::model::WireMessageRef;
use crate::protocol::messaging::reactions::icon_to_emoji;
use crate::protocol::messaging::send::format_incoming_zalo_rtf;
use crate::protocol::messaging::threads::ChatMessage;
use crate::protocol::wire::{
    field_str, is_group_flag, opt_url_str, pick_str, val_i64, wire_identity, WireData,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentTextWireData {
    #[serde(rename = "action")]
    pub action: Option<Value>,
    #[serde(rename = "title")]
    pub title: Option<Value>,
    #[serde(rename = "params")]
    pub params: Option<Value>,
    #[serde(rename = "href")]
    pub href: Option<Value>,
    #[serde(rename = "description")]
    pub description: Option<Value>,
    #[serde(rename = "caption")]
    pub caption: Option<Value>,
    #[serde(rename = "text")]
    pub text: Option<Value>,
    #[serde(rename = "msg")]
    pub msg: Option<Value>,
    #[serde(rename = "fileName")]
    pub file_name: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "thumb")]
    pub thumb_url: Option<Value>,
}

impl ContentTextWireData {
    pub fn href(&self) -> Option<&str> {
        opt_url_str(self.href.as_ref())
    }

    pub fn is_rtf(&self) -> bool {
        self.action.as_ref().and_then(Value::as_str) == Some("rtf")
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_ref().and_then(Value::as_str)
    }

    pub fn params(&self) -> Option<&str> {
        self.params.as_ref().and_then(Value::as_str)
    }

    pub fn caption_text(&self) -> Option<&str> {
        [
            &self.caption,
            &self.msg,
            &self.text,
            &self.description,
            &self.title,
        ]
        .into_iter()
        .find_map(|f| {
            let s = f.as_ref().and_then(Value::as_str)?;
            let t = s.trim();
            (!t.is_empty() && t != "sendBubbleMessage").then_some(s)
        })
    }

    pub fn attachment_name(&self) -> Option<&str> {
        self.file_name
            .as_ref()
            .or(self.name.as_ref())
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    }
}

/// Normalizes numeric and string `msgType` spellings into `chat.*` tokens; unknown numbers keep decimal form.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageTypeWireData {
    #[serde(rename = "msgType")]
    pub msg_type: Option<Value>,
    #[serde(rename = "messageType")]
    pub message_type: Option<Value>,
    #[serde(rename = "type")]
    pub entry_type: Option<Value>,
}

impl MessageTypeWireData {
    pub fn normalized(&self) -> String {
        let raw = self
            .msg_type
            .as_ref()
            .or(self.message_type.as_ref())
            .or(self.entry_type.as_ref());
        match raw {
            Some(Value::String(s)) => s.to_ascii_lowercase(),
            Some(Value::Number(n)) => match n.as_i64() {
                Some(1) => "chat.text".into(),
                Some(2) => "chat.photo".into(),
                Some(3) => "chat.voice".into(),
                Some(4) => "chat.video".into(),
                Some(5) => "chat.sticker".into(),
                Some(19) => "chat.file".into(),
                Some(24) => "chat.location".into(),
                Some(31) => "chat.undo".into(),
                _ => n.to_string(),
            },
            _ => String::new(),
        }
    }
}

/// Embedded sticker card; a bare `id` only counts as a sticker when a category key is present.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerContentWireData {
    #[serde(rename = "catId")]
    pub cat_id: Option<Value>,
    #[serde(rename = "cateId")]
    pub cate_id: Option<Value>,
    #[serde(rename = "stickerId")]
    pub sticker_id: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "type")]
    pub sticker_type: Option<Value>,
}

impl StickerContentWireData {
    fn parse_u64(val: &Value) -> Option<u64> {
        match val {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.parse::<u64>().ok(),
            _ => None,
        }
    }

    pub fn sticker_info(&self) -> Option<(u64, u64, u32)> {
        let cat_id = self
            .cat_id
            .as_ref()
            .or(self.cate_id.as_ref())
            .and_then(Self::parse_u64);
        let stk_id = self
            .sticker_id
            .as_ref()
            .or(self.id.as_ref())
            .and_then(Self::parse_u64);
        let stk_type = self
            .sticker_type
            .as_ref()
            .and_then(Self::parse_u64)
            .map(|t| t as u32)
            .unwrap_or(7);
        let sid = stk_id?;
        if cat_id.is_some()
            || self.sticker_id.is_some()
            || self.cat_id.is_some()
            || self.cate_id.is_some()
        {
            return Some((sid, cat_id.unwrap_or(0), stk_type));
        }
        None
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RawContentWireData {
    #[serde(rename = "content")]
    pub content: Option<Value>,
    #[serde(rename = "message")]
    pub message: Option<Value>,
    #[serde(rename = "msg")]
    pub msg: Option<Value>,
}

impl RawContentWireData {
    pub fn raw(&self) -> Option<&Value> {
        self.content
            .as_ref()
            .or_else(|| {
                self.message
                    .as_ref()
                    .and_then(|m| m.get("content").or(Some(m)))
            })
            .or(self.msg.as_ref())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QuoteWireData {
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "globalMsgId")]
    pub global_msg_id: Option<Value>,
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "fromD")]
    pub from_d: Option<Value>,
    #[serde(rename = "dName")]
    pub d_name: Option<Value>,
    #[serde(rename = "ownerId")]
    pub owner_id: Option<Value>,
    #[serde(rename = "fromUid")]
    pub from_uid: Option<Value>,
    #[serde(rename = "uidFrom")]
    pub uid_from: Option<Value>,
    #[serde(rename = "msg")]
    pub msg: Option<Value>,
    #[serde(rename = "message")]
    pub message: Option<Value>,
    #[serde(rename = "content")]
    pub content: Option<Value>,
    #[serde(rename = "attach")]
    pub attach: Option<Value>,
}

impl QuoteWireData {
    pub fn from_wire_value(raw: &Value) -> Option<Self> {
        if raw.is_object() {
            return Some(Self::from_value(raw));
        }
        let s = raw.as_str()?.trim();
        if s.starts_with('{') && s.ends_with('}') {
            let parsed = serde_json::from_str::<Value>(s).ok()?;
            return parsed.is_object().then(|| Self::from_value(&parsed));
        }
        None
    }

    pub fn message_id(&self) -> Option<String> {
        [&self.global_msg_id, &self.msg_id, &self.cli_msg_id]
            .into_iter()
            .find_map(|f| field_str(f.as_ref()))
    }

    pub fn sender(&self) -> Option<String> {
        [
            &self.from_d,
            &self.d_name,
            &self.owner_id,
            &self.from_uid,
            &self.uid_from,
        ]
        .into_iter()
        .find_map(|f| field_str(f.as_ref()))
    }

    pub fn text(&self) -> Option<String> {
        let non_empty = |s: String| (!s.trim().is_empty()).then_some(s);
        field_str(self.msg.as_ref())
            .and_then(non_empty)
            .or_else(|| field_str(self.message.as_ref()).and_then(non_empty))
            .or_else(|| field_str(self.content.as_ref()).and_then(non_empty))
            .or_else(|| {
                self.msg
                    .as_ref()
                    .or(self.content.as_ref())
                    .and_then(extract_content_text)
                    .and_then(non_empty)
            })
            .or_else(|| {
                self.attach
                    .as_ref()
                    .filter(|v| {
                        !v.is_null() && v.as_str().map_or(v.is_object(), |s| !s.trim().is_empty())
                    })
                    .map(|_| "[Đính kèm]".to_string())
            })
    }
}

fn non_zero_wire_id(v: Option<&Value>) -> Option<String> {
    let raw = field_str(v)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "0" || trimmed.starts_with('-') {
        return None;
    }
    Some(trimmed.to_string())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UndoTargetRef {
    pub server_id: Option<String>,
    pub client_id: Option<String>,
}

impl UndoTargetRef {
    fn merge(&mut self, other: Self) {
        if self.server_id.is_none() {
            self.server_id = other.server_id;
        }
        if self.client_id.is_none() {
            self.client_id = other.client_id;
        }
    }

    fn is_empty(&self) -> bool {
        self.server_id.is_none() && self.client_id.is_none()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UndoContentWireData {
    #[serde(rename = "globalMsgId")]
    pub global_msg_id: Option<Value>,
    #[serde(rename = "globalMsgIdUndo")]
    pub global_msg_id_undo: Option<Value>,
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "msgIdUndo")]
    pub msg_id_undo: Option<Value>,
    #[serde(rename = "realMsgId")]
    pub real_msg_id: Option<Value>,
    #[serde(rename = "undoMsgId")]
    pub undo_msg_id: Option<Value>,
    #[serde(rename = "rMsgId")]
    pub r_msg_id: Option<Value>,
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "cliMsgIdUndo")]
    pub cli_msg_id_undo: Option<Value>,
    #[serde(rename = "rClientMsgId")]
    pub r_client_msg_id: Option<Value>,
    #[serde(rename = "clientId")]
    pub client_id: Option<Value>,
    #[serde(rename = "params")]
    pub params: Option<Value>,
    #[serde(rename = "data")]
    pub data: Option<Value>,
}

impl UndoContentWireData {
    pub fn target_ref(&self) -> UndoTargetRef {
        let mut out = UndoTargetRef {
            server_id: [
                &self.global_msg_id,
                &self.global_msg_id_undo,
                &self.real_msg_id,
                &self.undo_msg_id,
                &self.r_msg_id,
                &self.msg_id_undo,
                &self.msg_id,
            ]
            .into_iter()
            .find_map(|f| non_zero_wire_id(f.as_ref())),
            client_id: [
                &self.cli_msg_id_undo,
                &self.cli_msg_id,
                &self.r_client_msg_id,
                &self.client_id,
            ]
            .into_iter()
            .find_map(|f| non_zero_wire_id(f.as_ref())),
        };
        if let Some(params) = self.params.as_ref() {
            out.merge(Self::extract_target_ref(params));
        }
        if let Some(data) = self.data.as_ref() {
            out.merge(Self::extract_target_ref(data));
        }
        out
    }

    pub fn extract_target_ref(raw: &Value) -> UndoTargetRef {
        match raw {
            Value::Object(_) => Self::from_value(raw).target_ref(),
            Value::String(s) if s.trim().starts_with('{') => {
                serde_json::from_str::<Value>(s.trim())
                    .ok()
                    .map(|parsed| Self::from_value(&parsed).target_ref())
                    .unwrap_or_default()
            }
            _ => UndoTargetRef::default(),
        }
    }

    pub fn extract_from_envelope(it: &Value, raw_content: Option<&Value>) -> UndoTargetRef {
        let mut out = raw_content
            .map(Self::extract_target_ref)
            .unwrap_or_default();
        if let Some(params) = it.get("params") {
            out.merge(Self::extract_target_ref(params));
        }
        // Check explicit undo-target keys on the outer envelope (never the undo packet's own msgId/cliMsgId).
        let outer = Self::from_value(it);
        out.merge(UndoTargetRef {
            server_id: [
                &outer.global_msg_id_undo,
                &outer.real_msg_id,
                &outer.undo_msg_id,
                &outer.r_msg_id,
                &outer.msg_id_undo,
            ]
            .into_iter()
            .find_map(|f| non_zero_wire_id(f.as_ref())),
            client_id: [&outer.cli_msg_id_undo, &outer.r_client_msg_id]
                .into_iter()
                .find_map(|f| non_zero_wire_id(f.as_ref())),
        });
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatMessageWireData {
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "globalMsgId")]
    pub global_msg_id: Option<Value>,
    #[serde(rename = "lastMsgId")]
    pub last_msg_id: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "clientId")]
    pub client_id: Option<Value>,
    #[serde(rename = "client_message_id")]
    pub client_message_id: Option<Value>,
    #[serde(rename = "uidFrom")]
    pub uid_from: Option<Value>,
    #[serde(rename = "fromUid")]
    pub from_uid: Option<Value>,
    #[serde(rename = "fromId")]
    pub from_id: Option<Value>,
    #[serde(rename = "senderId")]
    pub sender_id: Option<Value>,
    #[serde(rename = "sender")]
    pub sender: Option<Value>,
    #[serde(rename = "dName")]
    pub d_name: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name: Option<Value>,
    #[serde(rename = "fromName")]
    pub from_name: Option<Value>,
    #[serde(rename = "senderName")]
    pub sender_name: Option<Value>,
    #[serde(rename = "isOutgoing")]
    pub is_outgoing: Option<Value>,
    #[serde(rename = "is_outgoing")]
    pub is_outgoing_snake: Option<Value>,
    #[serde(rename = "ts")]
    pub ts: Option<Value>,
    #[serde(rename = "sendTime")]
    pub send_time: Option<Value>,
    #[serde(rename = "serverTime")]
    pub server_time: Option<Value>,
    #[serde(rename = "time")]
    pub time: Option<Value>,
    #[serde(rename = "quote")]
    pub quote: Option<Value>,
}

impl ChatMessageWireData {
    pub fn uid_from(&self) -> String {
        [
            &self.uid_from,
            &self.from_uid,
            &self.from_id,
            &self.sender_id,
            &self.sender,
        ]
        .into_iter()
        .find_map(|f| field_str(f.as_ref()))
        .unwrap_or_default()
    }

    pub fn display_sender(&self) -> Option<String> {
        [
            &self.d_name,
            &self.display_name,
            &self.from_name,
            &self.sender_name,
        ]
        .into_iter()
        .find_map(|f| f.as_ref().and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    }

    pub fn is_outgoing_flag(&self) -> bool {
        self.is_outgoing
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || self
                .is_outgoing_snake
                .as_ref()
                .and_then(Value::as_i64)
                .map(|n| n == 1)
                .unwrap_or(false)
    }

    pub fn timestamp(&self) -> i64 {
        [
            &self.ts,
            &self.cli_msg_id,
            &self.send_time,
            &self.server_time,
            &self.time,
        ]
        .into_iter()
        .find_map(|f| val_i64(f.as_ref()))
        .unwrap_or(0)
    }

    pub fn message_id(&self) -> String {
        [
            &self.msg_id,
            &self.cli_msg_id,
            &self.global_msg_id,
            &self.last_msg_id,
            &self.id,
        ]
        .into_iter()
        .find_map(|f| wire_identity(f.as_ref()))
        .unwrap_or_default()
    }

    pub fn client_message_id(&self) -> String {
        [&self.cli_msg_id, &self.client_id, &self.client_message_id]
            .into_iter()
            .find_map(|f| wire_identity(f.as_ref()))
            .unwrap_or_default()
    }

    pub fn quote(&self) -> Option<QuoteWireData> {
        let raw = self.quote.as_ref()?;
        QuoteWireData::from_wire_value(raw)
    }
}

fn extract_content_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed == "sendBubbleMessage" {
                return None;
            }
            if trimmed.starts_with('{') && trimmed.ends_with('}') {
                if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                    if let Some(inner) = extract_content_text(&parsed) {
                        if !inner.is_empty() {
                            return Some(inner);
                        }
                    }
                    return None;
                }
            }
            Some(s.clone())
        }
        Value::Object(_) => {
            let wire = ContentTextWireData::from_value(v);
            let href = wire.href();
            if wire.is_rtf() {
                if let Some(title) = wire.title() {
                    if let Some(params_s) = wire.params() {
                        return Some(format_incoming_zalo_rtf(title, params_s));
                    }
                    return Some(title.to_string());
                }
            }
            if let Some(s) = wire.caption_text() {
                return Some(s.to_string());
            }
            if let Some(name) = wire.attachment_name() {
                return Some(format!("[Tập tin] {name}"));
            }
            href.map(str::to_string)
        }
        _ => None,
    }
}

fn normalize_msg_type(it: &Value) -> String {
    MessageTypeWireData::from_value(it).normalized()
}

fn extract_sticker_info(v: &Value) -> Option<(u64, u64, u32)> {
    match v {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') && trimmed.ends_with('}') {
                if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                    return extract_sticker_info(&parsed);
                }
            }
            None
        }
        Value::Object(_) => StickerContentWireData::from_value(v).sticker_info(),
        _ => None,
    }
}

fn extract_reactions(it: &Value) -> Vec<String> {
    let summaries = crate::protocol::messaging::reactions::parse_reactions(it);
    if !summaries.is_empty() {
        return crate::protocol::messaging::reactions::legacy_emojis(&summaries);
    }
    let mut res = Vec::new();
    let root = it.get("reacts").unwrap_or(it);
    let payload = root.get("reactions").unwrap_or(root);
    if let Some(arr) = payload.as_array() {
        for item in arr {
            if let Some(s) = item.as_str() {
                res.push(s.to_string());
            } else if let Some(icon) = item
                .get("rIcon")
                .or_else(|| item.get("icon"))
                .and_then(Value::as_str)
            {
                let em = icon_to_emoji(icon);
                if !res.iter().any(|existing| existing == em) {
                    res.push(em.to_string());
                }
            }
        }
    }
    res
}

fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

pub(crate) fn parse_chat_message(it: &Value) -> Option<ChatMessage> {
    let msg_type = normalize_msg_type(it);
    if matches!(msg_type.as_str(), "chat.delete" | "delete" | "30") {
        return None;
    }
    let wire = ChatMessageWireData::from_value(it);
    let raw_content = RawContentWireData::from_value(it);
    let raw_content_val = raw_content.raw();

    let mut sticker_meta = raw_content_val.and_then(extract_sticker_info);
    if sticker_meta.is_none()
        && (msg_type == "chat.sticker" || msg_type == "sticker" || msg_type == "5")
    {
        sticker_meta = extract_sticker_info(it);
    }
    let (link_url, mut link_title, link_desc, mut link_thumb, mut link_src) = raw_content_val
        .map(extract_link_info)
        .unwrap_or((None, None, None, None, None));

    let mut content = raw_content_val
        .and_then(extract_content_text)
        .unwrap_or_default();
    if msg_type == "chat.recommended" && link_url.is_some() {
        if let Some(title) = link_title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            if link_desc.as_deref().map(str::trim) == Some(content.trim()) {
                content = title.to_string();
            }
        }
    }

    let is_photo_msg = matches!(msg_type.as_str(), "chat.photo" | "photo" | "2")
        || link_src.as_deref() == Some("Hình ảnh Zalo")
        || link_url.as_deref().is_some_and(is_zalo_photo_cdn_url)
        || link_thumb.as_deref().is_some_and(is_zalo_photo_cdn_url);
    let is_file_msg = matches!(
        msg_type.as_str(),
        "chat.file" | "file" | "19" | "share.file"
    ) || link_src.as_deref() == Some("Tập tin Zalo")
        || link_url
            .as_deref()
            .is_some_and(|u| contains_ascii_case_insensitive(u, b"/renewmedia"));

    if is_photo_msg && !is_file_msg && sticker_meta.is_none() {
        link_src = Some("Hình ảnh Zalo".to_string());
        if link_thumb.is_none() {
            link_thumb = link_url.clone();
        }
        let is_raw_uri = |value: &str| {
            let trimmed = value.trim();
            trimmed.starts_with("http://")
                || trimmed.starts_with("https://")
                || trimmed.starts_with("content://")
                || trimmed.starts_with("file://")
                || trimmed.starts_with("ph://")
                || trimmed.starts_with("assets-library://")
        };
        let trimmed_c = content.trim();
        if trimmed_c.is_empty() || is_raw_uri(trimmed_c) {
            if let Some(cap) = link_desc
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty() && !is_raw_uri(d))
            {
                content = format!("[Hình ảnh] {cap}");
            } else {
                content = "[Hình ảnh]".to_string();
            }
        }
    } else if is_file_msg && sticker_meta.is_none() {
        link_src = Some("Tập tin Zalo".to_string());
        if link_url.is_some() || link_title.is_some() {
            let resolved_name = resolve_attachment_file_name(
                link_title.as_deref(),
                &content,
                link_url.as_deref().unwrap_or_default(),
            );
            if link_title.is_none()
                || link_title
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("renewmedia"))
            {
                link_title = Some(resolved_name.clone());
            }
            let final_title = link_title.as_deref().unwrap_or(&resolved_name);
            let trimmed_c = content.trim();
            if !trimmed_c.starts_with("[Tập tin]") {
                content = format!("[Tập tin] {final_title}");
            }
        }
    }
    let is_undo_type = matches!(msg_type.as_str(), "chat.undo" | "undo" | "31");
    let is_sticker_placeholder = {
        let trimmed = content.trim();
        trimmed
            .strip_prefix("[^")
            .and_then(|s| s.strip_suffix("^]"))
            .and_then(|inner| inner.split_once(','))
            .is_some_and(|(a, b)| {
                !a.is_empty()
                    && !b.is_empty()
                    && a.bytes().all(|c| c.is_ascii_digit())
                    && b.bytes().all(|c| c.is_ascii_digit())
            })
    };
    if is_undo_type {
        content = "[Tin nhắn đã thu hồi]".to_string();
        sticker_meta = None;
    } else if (sticker_meta.is_some()
        && (content.is_empty() || content.starts_with('{') || is_sticker_placeholder))
        || is_sticker_placeholder
    {
        content = "[Nhãn dán]".to_string();
    }
    if sticker_meta.is_none() {
        let parse_ami = |s: &str| -> Option<(u64, u64, u32)> {
            let pos = s.find("ami_fat_cat_")?;
            let num_str = s.get(pos + 12..pos + 14)?;
            let idx = num_str.parse::<u64>().ok()?;
            (1..=15).contains(&idx).then_some((999000 + idx, 99901, 7))
        };
        if let Some(m) = parse_ami(&content)
            .or_else(|| link_desc.as_deref().and_then(parse_ami))
            .or_else(|| link_title.as_deref().and_then(parse_ami))
            .or_else(|| link_url.as_deref().and_then(parse_ami))
        {
            sticker_meta = Some(m);
            content = "[Nhãn dán]".to_string();
        }
    }

    if content.is_empty() {
        content = match msg_type.as_str() {
            "chat.sticker" | "sticker" | "5" => "[Nhãn dán]".to_string(),
            "chat.photo" | "photo" | "2" => "[Hình ảnh]".to_string(),
            "chat.gif" | "gif" | "23" => "[GIF]".to_string(),
            "chat.voice" | "voice" | "3" => "[Tin nhắn thoại]".to_string(),
            "chat.video" | "video" | "4" => "[Video]".to_string(),
            "chat.file" | "file" | "19" => "[Tập tin]".to_string(),
            "chat.location" | "chat.location.new" | "location" | "24" => "[Vị trí]".to_string(),
            "chat.ecard" => "[Thiệp]".to_string(),
            "msginfo.actionlist" => "[Thông báo]".to_string(),
            "chat.list.action" => "[Tin nhắn OA]".to_string(),
            "chat.contact" | "contact" => "[Danh thiếp]".to_string(),
            "chat.undo" | "undo" | "31" => "[Tin nhắn đã thu hồi]".to_string(),
            "chat.recommended" | "share.file" => "[Chia sẻ]".to_string(),
            t if crate::protocol::messaging::polls::is_poll_msg_type(t) => {
                "[Bình chọn]".to_string()
            }
            _ => match it.get("content").or_else(|| it.get("message")) {
                Some(o) => {
                    let sticker = StickerContentWireData::from_value(o);
                    let card = ContentTextWireData::from_value(o);
                    if sticker.sticker_id.is_some()
                        || sticker.cat_id.is_some()
                        || sticker.id.is_some()
                    {
                        "[Nhãn dán]".to_string()
                    } else if card.href.is_some() || card.thumb_url.is_some() {
                        "[Hình ảnh]".to_string()
                    } else if o.is_object() {
                        "[Tin nhắn]".to_string()
                    } else {
                        String::new()
                    }
                }
                None => String::new(),
            },
        };
    }

    let undo_target = if is_undo_type {
        UndoContentWireData::extract_from_envelope(it, raw_content_val)
    } else {
        UndoTargetRef::default()
    };

    let msg_id = if is_undo_type && !undo_target.is_empty() {
        undo_target
            .server_id
            .clone()
            .or_else(|| undo_target.client_id.clone())
            .unwrap_or_else(|| wire.message_id())
    } else {
        wire.message_id()
    };
    let client_message_id = if is_undo_type {
        undo_target
            .client_id
            .clone()
            .unwrap_or_else(|| wire.client_message_id())
    } else {
        wire.client_message_id()
    };

    if content.is_empty() && msg_id.is_empty() {
        return None;
    }

    let uid_from = wire.uid_from();
    let is_outgoing = uid_from == "0" || uid_from.is_empty() || wire.is_outgoing_flag();
    let (display_sender, sender_id) = match wire.display_sender() {
        Some(name) => {
            let sid = (!is_outgoing && !uid_from.is_empty() && uid_from != "0").then_some(uid_from);
            (name, sid)
        }
        None => {
            let sid =
                (!is_outgoing && !uid_from.is_empty() && uid_from != "0").then(|| uid_from.clone());
            (uid_from, sid)
        }
    };

    let ts = wire.timestamp();

    let time = if ts > 0 {
        message_time(ts)
    } else {
        String::new()
    };

    let (reply_to_id, reply_to_sender, reply_to_text) = match wire.quote() {
        Some(quote) => (quote.message_id(), quote.sender(), quote.text()),
        None => (None, None, None),
    };

    let parsed_card =
        crate::protocol::messaging::cards::parse_rich_card(&msg_type, raw_content_val);

    if parsed_card.is_none()
        && content.trim().is_empty()
        && link_url.is_none()
        && sticker_meta.is_none()
        && link_src.is_none()
    {
        return None;
    }
    let (kind, rich_card, content, link_url, link_title, link_desc, link_thumb, link_src) =
        match parsed_card {
            Some((card_kind, card_payload, card_text)) => (
                card_kind,
                Some(card_payload),
                card_text,
                None,
                None,
                None,
                None,
                None,
            ),
            None => (
                crate::protocol::messaging::MessageKind::from_wire_name(&msg_type),
                None,
                content,
                link_url,
                link_title,
                link_desc,
                link_thumb,
                link_src,
            ),
        };
    let poll_id = if kind == crate::protocol::messaging::MessageKind::Poll {
        crate::protocol::messaging::polls::extract_poll_id_from_message(it)
    } else {
        None
    };
    Some(ChatMessage {
        kind,
        poll_id,
        rich_card,
        id: msg_id,
        client_message_id,
        wire_ref: {
            let mut wr = WireMessageRef::from_raw(it);
            if is_undo_type && !undo_target.is_empty() {
                wr.server_id = undo_target.server_id.clone().map(Value::String);
                wr.client_id = undo_target.client_id.clone().map(Value::String);
            }
            wr
        },
        sender: display_sender,
        sender_id,
        text: content,
        time,
        is_outgoing,
        ts,
        sticker_id: sticker_meta.map(|(sid, _, _)| sid),
        sticker_cate_id: sticker_meta.map(|(_, cid, _)| cid),
        sticker_type: sticker_meta.map(|(_, _, st)| st),
        reply_to_id,
        reply_to_sender,
        reply_to_text,
        reactions: extract_reactions(it),
        link_url,
        link_title,
        link_desc,
        link_thumb,
        link_src,
        is_recalled: is_undo_type,
        ..Default::default()
    })
}

fn is_group_prefixed_id(s: &str) -> bool {
    s.starts_with("group_")
        || s.strip_prefix('g')
            .is_some_and(|rest| rest.len() > 1 && rest.chars().all(|c| c.is_ascii_digit()))
}

pub(super) fn extract_message_thread_id_ext(
    entry: &Value,
    m_val: &Value,
    in_group_bucket: bool,
    cloud_thread_id: Option<&str>,
) -> Option<(String, bool)> {
    let raw = extract_message_thread_id_ext_inner(entry, m_val, in_group_bucket, cloud_thread_id)?;
    if is_group_prefixed_id(&raw.0) {
        Some((raw.0.trim_start_matches("group_").to_string(), true))
    } else {
        Some(raw)
    }
}

fn extract_message_thread_id_ext_inner(
    entry: &Value,
    m_val: &Value,
    in_group_bucket: bool,
    cloud_thread_id: Option<&str>,
) -> Option<(String, bool)> {
    let is_group = in_group_bucket || is_group_flag(m_val) || is_group_flag(entry);

    for obj in [m_val, entry] {
        if let Some(grid) = pick_str(obj, &["grid", "groupId"]) {
            if !grid.is_empty() && grid != "0" {
                let clean = grid.trim_start_matches("group_").to_string();
                return Some((clean, true));
            }
        }
    }
    if is_group {
        if let Some(gid) = pick_str(m_val, &["idTo", "toid", "toId", "threadId", "conversId"])
            .or_else(|| pick_str(entry, &["idTo", "toid", "toId", "threadId", "conversId"]))
        {
            if !gid.is_empty() && gid != "0" {
                let clean = gid.trim_start_matches("group_").to_string();
                return Some((clean, true));
            }
        }
    }

    let uid_from = pick_str(m_val, &["uidFrom", "fromUid", "fromId", "senderId"])
        .or_else(|| pick_str(entry, &["uidFrom", "fromUid", "fromId", "senderId"]))
        .unwrap_or_default();
    let id_to = pick_str(m_val, &["idTo", "toid", "toId"])
        .or_else(|| pick_str(entry, &["idTo", "toid", "toId"]))
        .unwrap_or_default();

    if (id_to.is_empty() || id_to == "0") && (uid_from.is_empty() || uid_from == "0") {
        if let Some(cid) = cloud_thread_id {
            if !cid.is_empty() {
                return Some((cid.to_string(), false));
            }
        }
    }

    if !uid_from.is_empty()
        && uid_from != "0"
        && (id_to.is_empty() || id_to == "0" || Some(id_to.as_str()) == cloud_thread_id)
    {
        Some((uid_from, false))
    } else if !id_to.is_empty() && id_to != "0" {
        Some((id_to, false))
    } else if !uid_from.is_empty() && uid_from != "0" {
        Some((uid_from, false))
    } else {
        pick_str(
            m_val,
            &["threadId", "conversId", "userId", "friendId", "id"],
        )
        .or_else(|| {
            pick_str(
                entry,
                &["threadId", "conversId", "userId", "friendId", "id"],
            )
        })
        .filter(|s| s != "0" && !s.is_empty())
        .map(|s| (s, is_group))
    }
}

pub(super) fn unwrap_polling_data(resp: &Value) -> (Option<Value>, &Value) {
    let parsed_str_data: Option<Value> = resp
        .get("data")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str::<Value>(s.trim()).ok());
    (parsed_str_data, resp.get("data").unwrap_or(resp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn local_time_when_parsing_millisecond_and_second_timestamps() {
        let expected = message_time(1_793_467_800_000);
        for ts in [
            json!(1_793_467_800),
            json!("1793467800"),
            json!(1_793_467_800_000_i64),
        ] {
            let message = parse_chat_message(&json!({
                "msgId": "msg-0001", "content": "hello", "ts": ts
            }))
            .unwrap();
            assert_eq!(message.time, expected);
        }
        let message = parse_chat_message(&json!({
            "msgId": "msg-0001", "content": "hello", "ts": i64::MAX
        }))
        .unwrap();
        assert_eq!(message.time, "");
    }

    #[test]
    fn parse_photo_and_share_file_messages_preserve_filenames_and_hide_cdn_text() {
        let raw_photo = json!({
            "msgId": "photo_72",
            "msgType": "chat.photo",
            "uidFrom": "1000001",
            "ts": 1700000000000_i64,
            "content": {
                "href": "https://photo-stal-zmp.zdn.vn/jpg/55022364c4202d7e7431/999888777.jpg",
                "thumb": "https://photo-stal-zmp.zdn.vn/jpg/55022364c4202d7e7431/999888777_thumb.jpg"
            }
        });
        let photo = parse_chat_message(&raw_photo).unwrap();
        assert_eq!(photo.link_src.as_deref(), Some("Hình ảnh Zalo"));
        assert_eq!(photo.text, "[Hình ảnh]");

        let raw_file = json!({
            "msgId": "file_74",
            "msgType": "share.file",
            "uidFrom": "1000002",
            "ts": 1700000001000_i64,
            "content": {
                "title": "De_cuong_mon_hoc",
                "href": "https://f16-zpc.zdn.vn/renewMedia?p=def456",
                "params": "{\"fileSize\":\"12345\",\"fileExt\":\"doc\"}"
            }
        });
        let file = parse_chat_message(&raw_file).unwrap();
        assert_eq!(file.link_src.as_deref(), Some("Tập tin Zalo"));
        assert_eq!(file.link_title.as_deref(), Some("De_cuong_mon_hoc.doc"));
    }

    #[test]
    fn parse_chat_message_sticker_and_integer_msg_types() {
        let stk = parse_chat_message(&json!({
            "msgId": "stk_1", "msgType": "chat.sticker",
            "content": "{\"catId\":1002,\"id\":2005,\"type\":1}", "uidFrom": "a", "ts": 1000_i64
        }))
        .unwrap();
        assert_eq!(stk.text, "[Nhãn dán]");
        assert_eq!(stk.sticker_id, Some(2005));

        for (code, expected) in [
            (5, "[Nhãn dán]"),
            (2, "[Hình ảnh]"),
            (3, "[Tin nhắn thoại]"),
            (19, "[Tập tin]"),
            (31, "[Tin nhắn đã thu hồi]"),
        ] {
            let m = parse_chat_message(&json!({
                "msgId": "m", "msgType": code, "content": "", "uidFrom": "b", "ts": 1000_i64
            }))
            .unwrap();
            assert_eq!(m.text, expected);
        }
    }

    #[test]
    fn parse_message_item_preserves_sender_id_when_display_name_present() {
        let msg = parse_chat_message(&json!({
            "msgId": "88001",
            "cliMsgId": "1710000000777",
            "uidFrom": "800099",
            "dName": "Group Member Name",
            "content": "hello group",
            "ts": 1710000000888_i64
        }))
        .unwrap();
        assert_eq!(msg.sender, "Group Member Name");
        assert_eq!(msg.sender_id.as_deref(), Some("800099"));
        assert_eq!(msg.client_message_id, "1710000000777");
        assert!(!msg.is_outgoing);
    }

    #[test]
    fn parse_chat_recommended_link_preserves_user_text_over_opengraph_desc() {
        let item = json!({
            "msgId": "90001",
            "uidFrom": "12345",
            "msgType": "chat.recommended",
            "ts": "1733400000000",
            "content": {
                "title": "https://github.com/ngxccc/alolite/pull/308\n\ntest",
                "description": "Summary Implements Zalo's scanURL link safety check",
                "href": "https://github.com/ngxccc/alolite/pull/308",
                "params": "{\"src\":\"github.com\"}"
            }
        });
        let parsed = parse_chat_message(&item).expect("must parse chat.recommended link");
        assert_eq!(
            parsed.text,
            "https://github.com/ngxccc/alolite/pull/308\n\ntest"
        );
        assert_eq!(
            parsed.link_desc.as_deref(),
            Some("Summary Implements Zalo's scanURL link safety check")
        );
    }

    #[test]
    fn parse_chat_undo_extracts_target_from_nested_params_and_zero_global_id() {
        let nested_params = serde_json::json!({
            "msgId": "999999",
            "cliMsgId": "1764996409999",
            "uidFrom": "12345",
            "msgType": "chat.undo",
            "ts": "1764996409999",
            "content": {
                "title": "",
                "params": r#"{"globalMsgId":777777,"cliMsgId":1764996390000,"deleteMsg":0}"#
            }
        });
        let parsed = parse_chat_message(&nested_params).unwrap();
        assert!(parsed.is_recalled);
        assert_eq!(parsed.id, "777777");
        assert_eq!(parsed.client_message_id, "1764996390000");
        assert_eq!(parsed.wire_ref.server_id, Some(serde_json::json!("777777")));
        assert_eq!(
            parsed.wire_ref.client_id,
            Some(serde_json::json!("1764996390000"))
        );

        let zero_global = serde_json::json!({
            "msgId": "888888",
            "cliMsgId": "1764996408888",
            "uidFrom": "12345",
            "msgType": "chat.undo",
            "ts": "1764996408888",
            "content": {
                "globalMsgId": 0,
                "cliMsgId": "1764996390001"
            }
        });
        let parsed_zero = parse_chat_message(&zero_global).unwrap();
        assert!(parsed_zero.is_recalled);
        assert_eq!(parsed_zero.id, "1764996390001");
        assert_eq!(parsed_zero.client_message_id, "1764996390001");
        assert_eq!(parsed_zero.wire_ref.server_id, None);
        assert_eq!(
            parsed_zero.wire_ref.client_id,
            Some(serde_json::json!("1764996390001"))
        );
    }

    #[test]
    fn parse_message_extracts_stringified_quote_and_attach_fallback() {
        let stringified = serde_json::json!({
            "msgId": "90010",
            "cliMsgId": "1764996500001",
            "uidFrom": "0",
            "content": "reply text",
            "ts": 1764996500001_i64,
            "quote": r#"{"ownerId":"800099","cliMsgId":1764996490000,"globalMsgId":"89999","fromD":"Duy Lam","msg":"ma chua thay gi"}"#
        });
        let parsed = parse_chat_message(&stringified).unwrap();
        assert_eq!(parsed.reply_to_id.as_deref(), Some("89999"));
        assert_eq!(parsed.reply_to_sender.as_deref(), Some("Duy Lam"));
        assert_eq!(parsed.reply_to_text.as_deref(), Some("ma chua thay gi"));

        let attach_only = serde_json::json!({
            "msgId": "90011",
            "cliMsgId": "1764996500002",
            "uidFrom": "0",
            "content": "reply to media",
            "ts": 1764996500002_i64,
            "quote": {
                "ownerId": "800099",
                "globalMsgId": "89998",
                "fromD": "Duy Lam",
                "msg": "",
                "attach": "{\"href\":\"https://example.invalid/photo.jpg\"}"
            }
        });
        let parsed_attach = parse_chat_message(&attach_only).unwrap();
        assert_eq!(parsed_attach.reply_to_id.as_deref(), Some("89998"));
        assert_eq!(parsed_attach.reply_to_sender.as_deref(), Some("Duy Lam"));
        assert_eq!(parsed_attach.reply_to_text.as_deref(), Some("[Đính kèm]"));
    }
}
