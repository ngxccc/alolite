use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::message_time;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::messaging::model::{MessageKind, WireMessageRef};
use crate::protocol::messaging::threads::ChatMessage;
use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    ensure_ok_code, field_str, iter_control_items, next_client_message_id, parse_control_data,
    require_login, strip_group_prefix, unwrap_data, val_i64, ActionAck, WireData,
};

/// Accepts either a wrapped `conversations` array or a bare array root.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedConversationsWireData {
    #[serde(rename = "conversations")]
    pub conversations: Option<Vec<Value>>,
}

impl PinnedConversationsWireData {
    pub fn entries(&self, root: &Value) -> Vec<Value> {
        self.conversations
            .clone()
            .or_else(|| root.as_array().cloned())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedConversationWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "threadId")]
    pub thread_id_camel: Option<Value>,
    #[serde(rename = "thread_id")]
    pub thread_id_snake: Option<Value>,
}

impl PinnedConversationWireData {
    pub fn thread_id(&self) -> Option<String> {
        crate::protocol::wire::field_str(self.id.as_ref())
            .or_else(|| crate::protocol::wire::field_str(self.thread_id_camel.as_ref()))
            .or_else(|| crate::protocol::wire::field_str(self.thread_id_snake.as_ref()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedThreadRef {
    pub thread_id: String,
    pub is_group: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedControlEvent {
    pub items: Vec<PinnedThreadRef>,
    pub pin: bool,
    pub ts: i64,
}

pub fn parse_pinned_thread_ref(raw: &str) -> Option<PinnedThreadRef> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "0" || trimmed.eq_ignore_ascii_case("m1") {
        return None;
    }
    let (clean, is_group) = if let Some(rest) = trimmed
        .split_at_checked(6)
        .and_then(|(prefix, rest)| prefix.eq_ignore_ascii_case("group_").then_some(rest))
    {
        (rest.trim(), true)
    } else if trimmed.starts_with('g') || trimmed.starts_with('G') {
        (strip_group_prefix(trimmed).trim(), true)
    } else if let Some(rest) = trimmed
        .strip_prefix('u')
        .or_else(|| trimmed.strip_prefix('U'))
    {
        (rest.trim(), false)
    } else {
        (trimmed, false)
    };
    if clean.is_empty() || clean == "0" {
        return None;
    }
    Some(PinnedThreadRef {
        thread_id: clean.to_string(),
        is_group,
    })
}

/// Parses `GET /api/pinconvers/list` (`12120`) into ordered, deduplicated [`PinnedThreadRef`]s.
/// Error code `212` means the account has no pinned conversations on the server yet.
pub fn parse_pinned_conversations_response(resp: &Value) -> Result<Vec<PinnedThreadRef>> {
    if val_i64(resp.get("error_code")) == Some(212) {
        return Ok(Vec::new());
    }
    ensure_ok_code(resp, "get_pinned")?;
    let data = unwrap_data(resp);
    let wire = PinnedConversationsWireData::from_value(data);
    let mut out = Vec::new();
    for item in wire.entries(data) {
        let raw = field_str(Some(&item))
            .or_else(|| PinnedConversationWireData::from_value(&item).thread_id());
        if let Some(parsed) = raw.as_deref().and_then(parse_pinned_thread_ref) {
            if !out.contains(&parsed) {
                out.push(parsed);
            }
        }
    }
    Ok(out)
}

pub async fn get_pinned(s: &Session) -> Result<Vec<String>> {
    require_login(s)?;
    let params = json!({ "imei": s.imei });
    let resp = s.api_get(registry::conv::PIN_LIST, Some(&params)).await?;
    if val_i64(resp.get("error_code")) == Some(212) {
        return Ok(Vec::new());
    }
    ensure_ok_code(&resp, "get_pinned")?;
    let data = unwrap_data(&resp);
    let wire = PinnedConversationsWireData::from_value(data);
    Ok(wire
        .entries(data)
        .into_iter()
        .filter_map(|item| {
            field_str(Some(&item))
                .or_else(|| PinnedConversationWireData::from_value(&item).thread_id())
        })
        .collect())
}

pub async fn get_pinned_refs(s: &Session) -> Result<Vec<PinnedThreadRef>> {
    require_login(s)?;
    let params = json!({ "imei": s.imei });
    let resp = s.api_get(registry::conv::PIN_LIST, Some(&params)).await?;
    parse_pinned_conversations_response(&resp)
}

/// Extracts `act_type == "pinned_convers"` (`act == "update"`) realtime control events
/// delivered via WS (`601`/`602`/`603`) or long-polling.
pub fn extract_pinned_controls(data_node: &Value) -> Vec<PinnedControlEvent> {
    let mut out = Vec::new();
    for c in iter_control_items(data_node) {
        if c.get("act_type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            != "pinned_convers"
        {
            continue;
        }
        if c.get("act").and_then(Value::as_str).unwrap_or_default() != "update" {
            continue;
        }
        let d = parse_control_data(c.get("data"));
        let pin = match val_i64(d.get("action")) {
            Some(1) => true,
            Some(2) => false,
            _ => continue,
        };
        let ts = val_i64(d.get("ts")).unwrap_or(0);
        let items: Vec<PinnedThreadRef> = d
            .get("pinIds")
            .and_then(Value::as_array)
            .map(|arr| {
                let mut parsed = Vec::new();
                for v in arr {
                    if let Some(r) = field_str(Some(v))
                        .as_deref()
                        .and_then(parse_pinned_thread_ref)
                    {
                        if !parsed.contains(&r) {
                            parsed.push(r);
                        }
                    }
                }
                parsed
            })
            .unwrap_or_default();
        if !items.is_empty() {
            out.push(PinnedControlEvent { items, pin, ts });
        }
    }
    out
}

fn parse_pin_topic_item(item: &Value) -> Option<ChatMessage> {
    let params_val = match item.get("params") {
        Some(Value::String(raw)) => serde_json::from_str::<Value>(raw).unwrap_or(Value::Null),
        Some(v) if v.is_object() => v.clone(),
        _ => Value::Null,
    };
    let lookup = |keys: &[&str]| -> Option<String> {
        for k in keys {
            if let Some(s) = field_str(params_val.get(*k)).or_else(|| field_str(item.get(*k))) {
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    };

    let topic_type = val_i64(item.get("type").or_else(|| item.get("topicType"))).unwrap_or(2);
    let start_time =
        val_i64(item.get("startTime").or_else(|| item.get("start_time"))).unwrap_or(-1);
    let poll_id = val_i64(
        params_val
            .get("pollId")
            .or_else(|| item.get("poll_id"))
            .or_else(|| (topic_type == 3).then(|| item.get("id")).flatten()),
    );
    let (kind, board_tag) = match topic_type {
        3 => (MessageKind::Poll, "board.poll"),
        0 if start_time > 0 => (MessageKind::Action, "board.reminder"),
        0 => (MessageKind::System, "board.note"),
        _ => (MessageKind::default(), "board.message"),
    };
    let mut wire_ref = WireMessageRef::from_raw(item);
    wire_ref.original_type = Some(json!(board_tag));

    let id = lookup(&[
        "global_msg_id",
        "globalMsgId",
        "msgId",
        "msg_id",
        "pollId",
        "id",
    ])
    .unwrap_or_default();
    let client_message_id =
        lookup(&["cliMsgId", "client_msg_id", "clientMsgId"]).unwrap_or_default();
    let text = lookup(&[
        "title",
        "question",
        "linkCaption",
        "content",
        "msg",
        "message",
        "description",
    ])
    .unwrap_or_else(|| "[Tin nhắn ghim]".to_string());
    let sender = lookup(&["sender_name", "senderName", "dName", "creatorName"])
        .unwrap_or_else(|| "Tin nhắn ghim".to_string());
    let sender_id = lookup(&[
        "senderUid",
        "sender_uid",
        "senderId",
        "creatorId",
        "fromUid",
    ]);
    let ts = params_val
        .get("ts")
        .or_else(|| params_val.get("time"))
        .or_else(|| item.get("createTime"))
        .or_else(|| item.get("ts"))
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .unwrap_or(0);
    let time = if ts > 0 {
        message_time(ts)
    } else {
        String::new()
    };

    if id.is_empty() && text == "[Tin nhắn ghim]" {
        return None;
    }

    Some(ChatMessage {
        kind,
        wire_ref,
        id,
        client_message_id,
        sender,
        sender_id,
        text,
        time,
        ts,
        is_pinned: true,
        poll_id,
        link_thumb: lookup(&["thumb"]),
        link_url: lookup(&["href"]),
        ..Default::default()
    })
}

pub async fn fetch_pinned_topics(
    s: &Session,
    thread_id: &str,
    is_group: bool,
) -> Result<Vec<ChatMessage>> {
    require_login(s)?;
    if is_group {
        let (_, _, raw_items) =
            crate::protocol::messaging::group_board::fetch_group_pinned_topics(s, thread_id, 0)
                .await?;
        return Ok(raw_items.iter().filter_map(parse_pin_topic_item).collect());
    }
    let (_, _, raw_items) =
        crate::protocol::messaging::group_board::fetch_friend_pinned_topics(s, thread_id, 0)
            .await?;
    Ok(raw_items.iter().filter_map(parse_pin_topic_item).collect())
}

pub async fn update_pinned_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    pin: bool,
) -> Result<ActionAck> {
    require_login(s)?;
    let clean = strip_group_prefix(thread_id).trim_start_matches('u').trim();
    let prefixed = if is_group {
        format!("g{clean}")
    } else {
        format!("u{clean}")
    };
    let body = json!({
        "actionType": if pin { 1 } else { 2 },
        "conversations": [prefixed],
        "tab": 0
    });
    let dec = s
        .api_post(registry::conv::PIN_UPDATE_V2, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn set_hidden_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    hide: bool,
) -> Result<ActionAck> {
    require_login(s)?;
    let clean = strip_group_prefix(thread_id).trim();
    let entry = json!([{
        "thread_id": clean,
        "is_group": if is_group { 1 } else { 0 }
    }]);
    let (add_str, del_str) = if hide {
        (entry.to_string(), "[]".to_string())
    } else {
        ("[]".to_string(), entry.to_string())
    };
    let body = json!({
        "del_threads": del_str,
        "add_threads": add_str,
        "imei": s.imei
    });
    let dec = s
        .api_post(registry::conv::HIDDEN_ADD_REMOVE, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteConversationAnchor {
    pub owner_id: String,
    pub cli_msg_id: String,
    pub global_msg_id: String,
}

impl DeleteConversationAnchor {
    pub fn normalized_with_self(&self, own_uin: &str) -> Self {
        let raw_owner = self.owner_id.trim();
        let owner_id = if raw_owner == "0" {
            own_uin.trim().to_string()
        } else {
            raw_owner.to_string()
        };
        Self {
            owner_id,
            cli_msg_id: self.cli_msg_id.trim().to_string(),
            global_msg_id: self.global_msg_id.trim().to_string(),
        }
    }

    pub fn is_valid(&self) -> bool {
        let owner = self.owner_id.trim();
        let cli = self.cli_msg_id.trim();
        let global = self.global_msg_id.trim();
        !owner.is_empty()
            && owner != "0"
            && !cli.is_empty()
            && !cli.starts_with("local_")
            && !cli.starts_with("out_")
            && !global.is_empty()
            && global != "0"
            && !global.starts_with("local_")
            && !global.starts_with("out_")
    }

    pub fn to_wire_json(&self) -> Value {
        json!({
            "ownerId": self.owner_id.trim(),
            "cliMsgId": self.cli_msg_id.trim(),
            "globalMsgId": self.global_msg_id.trim()
        })
    }
}

pub async fn update_hidden_pin(s: &Session, pin: &str) -> Result<ActionAck> {
    require_login(s)?;
    let params = json!({
        "new_pin": pin,
        "imei": s.imei,
    });
    let dec = s
        .api_get(registry::conv::HIDDEN_UPDATE_PIN, Some(&params))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn reset_hidden_pin(s: &Session) -> Result<ActionAck> {
    require_login(s)?;
    let dec = s.api_get(registry::conv::HIDDEN_RESET_PIN, None).await?;
    Ok(ActionAck::from_wire(&dec))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenChatThreadRef {
    pub thread_id: String,
    pub is_group: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenChatSnapshot {
    pub pin_hash: Option<String>,
    pub threads: Vec<HiddenChatThreadRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HiddenChatControlEvent {
    AddRemove {
        add_items: Vec<HiddenChatThreadRef>,
        del_items: Vec<HiddenChatThreadRef>,
    },
    ChangePin {
        pin_hash: String,
    },
    Reset,
}

fn parse_hidden_chat_is_group(v: Option<&Value>, raw_id: &str) -> bool {
    v.and_then(|g| {
        g.as_bool()
            .or_else(|| g.as_i64().map(|n| n != 0))
            .or_else(|| {
                g.as_str()
                    .map(|s| s == "1" || s.eq_ignore_ascii_case("true"))
            })
    })
    .unwrap_or_else(|| raw_id.starts_with("group_") || raw_id.starts_with('g'))
}

fn parse_hidden_chat_thread_ref(item: &Value) -> Option<HiddenChatThreadRef> {
    if let Some(raw) = item.as_str() {
        let trimmed = raw.trim();
        let is_group = trimmed.starts_with("group_") || trimmed.starts_with('g');
        let clean = strip_group_prefix(trimmed).trim();
        if clean.is_empty() || clean == "0" {
            return None;
        }
        return Some(HiddenChatThreadRef {
            thread_id: clean.to_string(),
            is_group,
        });
    }
    let raw_id = field_str(item.get("thread_id")).or_else(|| field_str(item.get("id")))?;
    let trimmed = raw_id.trim();
    let is_group = parse_hidden_chat_is_group(
        item.get("is_group").or_else(|| item.get("isGroup")),
        trimmed,
    );
    let clean = strip_group_prefix(trimmed).trim();
    if clean.is_empty() || clean == "0" {
        return None;
    }
    Some(HiddenChatThreadRef {
        thread_id: clean.to_string(),
        is_group,
    })
}

pub fn parse_hidden_conversations_response(dec: &Value) -> Result<HiddenChatSnapshot> {
    ensure_ok_code(dec, "get_hidden_conversations")?;
    let data = unwrap_data(dec);
    let pin_hash = data
        .get("pin")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let threads = data
        .get("threads")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(parse_hidden_chat_thread_ref)
                .collect()
        })
        .unwrap_or_default();
    Ok(HiddenChatSnapshot { pin_hash, threads })
}

pub async fn get_hidden_conversations(s: &Session) -> Result<HiddenChatSnapshot> {
    require_login(s)?;
    let params = json!({
        "imei": s.imei,
    });
    let dec = s
        .api_get(registry::conv::HIDDEN_GET_ALL, Some(&params))
        .await?;
    parse_hidden_conversations_response(&dec)
}

/// Extracts `act_type == "hidden_chat"` control events pushed via WS (`601`/`602`/`603`)
/// or long-polling (`add_remove`, `change_pin`, `reset`).
pub fn extract_hidden_chat_controls(data_node: &Value) -> Vec<HiddenChatControlEvent> {
    let mut out = Vec::new();
    for c in iter_control_items(data_node) {
        if c.get("act_type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            != "hidden_chat"
        {
            continue;
        }
        let act = c.get("act").and_then(Value::as_str).unwrap_or_default();
        let d = parse_control_data(c.get("data"));
        match act {
            "add_remove" => {
                let add_items = d
                    .get("add_items")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(parse_hidden_chat_thread_ref)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let del_items = d
                    .get("del_items")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(parse_hidden_chat_thread_ref)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if !add_items.is_empty() || !del_items.is_empty() {
                    out.push(HiddenChatControlEvent::AddRemove {
                        add_items,
                        del_items,
                    });
                }
            }
            "change_pin" => {
                if let Some(pin_hash) = d
                    .get("pin")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    out.push(HiddenChatControlEvent::ChangePin {
                        pin_hash: pin_hash.to_string(),
                    });
                }
            }
            "reset" => {
                out.push(HiddenChatControlEvent::Reset);
            }
            _ => {}
        }
    }
    out
}

pub async fn delete_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    anchor: &DeleteConversationAnchor,
) -> Result<ActionAck> {
    let login = require_login(s)?;
    let normalized = anchor.normalized_with_self(&login.uin);
    if !normalized.is_valid() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidDeleteThreadAnchor,
            "delete conversation requires valid ownerId, cliMsgId, and globalMsgId",
        )
        .into());
    }
    let clean = strip_group_prefix(thread_id).trim();
    let req_cli_msg_id = next_client_message_id().to_string();
    let conver = normalized.to_wire_json();
    crate::logger::log_tag(
        "threads",
        crate::logger::LogLevel::Debug,
        &format!(
            "delete_conversation target={clean} is_group={is_group} req_cli={req_cli_msg_id} conver={conver}"
        ),
    );
    if is_group {
        let body = json!({
            "grid": clean,
            "cliMsgId": req_cli_msg_id,
            "conver": conver,
            "onlyMe": 1,
            "imei": s.imei
        });
        let dec = s
            .api_post(registry::group::DELETE_CONVER, Some(&body))
            .await?;
        Ok(ActionAck::from_wire(&dec))
    } else {
        let body = json!({
            "toid": clean,
            "cliMsgId": req_cli_msg_id,
            "conver": conver,
            "onlyMe": 1,
            "imei": s.imei
        });
        let dec = s
            .api_post(registry::message::DELETE_CONVER, Some(&body))
            .await?;
        Ok(ActionAck::from_wire(&dec))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchivedChatItemWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "type")]
    pub thread_type: Option<Value>,
}

impl ArchivedChatItemWireData {
    pub fn to_ref(&self) -> Option<ArchivedThreadRef> {
        let raw_id = field_str(self.id.as_ref())?;
        let clean = strip_group_prefix(&raw_id).trim().to_string();
        if clean.is_empty() || clean == "0" {
            return None;
        }
        let is_group = val_i64(self.thread_type.as_ref()).is_some_and(|t| t == 1);
        Some(ArchivedThreadRef {
            thread_id: clean,
            is_group,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchivedChatListWireData {
    pub version: Option<Value>,
    pub items: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchivedChatUpdateWireData {
    pub version: Option<Value>,
    #[serde(alias = "needResync", alias = "needSync")]
    pub need_resync: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedThreadRef {
    pub thread_id: String,
    pub is_group: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchivedChatSnapshot {
    pub version: i64,
    pub items: Vec<ArchivedThreadRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchivedChatUpdateAck {
    pub version: i64,
    pub need_resync: bool,
    pub ack: ActionAck,
}

impl ArchivedChatUpdateAck {
    pub fn is_ok(&self) -> bool {
        self.ack.is_ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedChatControlEvent {
    pub version: i64,
    pub items: Vec<ArchivedThreadRef>,
    pub ts: i64,
}

fn parse_archived_items(raw_items: Option<&[Value]>) -> Vec<ArchivedThreadRef> {
    let mut out = Vec::new();
    for item in raw_items.unwrap_or_default() {
        if let Some(parsed) = ArchivedChatItemWireData::from_value(item).to_ref() {
            if !out.contains(&parsed) {
                out.push(parsed);
            }
        }
    }
    out
}

pub fn parse_archived_chat_list_response(resp: &Value) -> Result<ArchivedChatSnapshot> {
    ensure_ok_code(resp, "get_archived_conversations")?;
    let data = unwrap_data(resp);
    let wire = ArchivedChatListWireData::from_value(data);
    let version = val_i64(wire.version.as_ref()).unwrap_or(0);
    let items = parse_archived_items(wire.items.as_deref());
    Ok(ArchivedChatSnapshot { version, items })
}

/// Parses `POST /api/archivedchat/update` (`12077`), accepting both `needSync` and `needResync`.
pub fn parse_archived_chat_update_response(resp: &Value) -> ArchivedChatUpdateAck {
    let ack = ActionAck::from_wire(resp);
    let data = unwrap_data(resp);
    let wire = ArchivedChatUpdateWireData::from_value(data);
    let version = val_i64(wire.version.as_ref()).unwrap_or(0);
    let need_resync = wire.need_resync.as_ref().is_some_and(|v| {
        v.as_bool()
            .or_else(|| val_i64(Some(v)).map(|n| n != 0))
            .unwrap_or(false)
    });
    ArchivedChatUpdateAck {
        version,
        need_resync,
        ack,
    }
}

pub async fn get_archived_conversations(s: &Session, version: i64) -> Result<ArchivedChatSnapshot> {
    require_login(s)?;
    let params = json!({
        "version": version.max(0),
        "imei": s.imei
    });
    let resp = s
        .api_get(registry::conv::ARCHIVED_LIST, Some(&params))
        .await?;
    parse_archived_chat_list_response(&resp)
}

pub async fn update_archived_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    archive: bool,
    version: i64,
) -> Result<ArchivedChatUpdateAck> {
    require_login(s)?;
    let clean = strip_group_prefix(thread_id).trim();
    let body = json!({
        "ids": [{
            "id": clean,
            "type": if is_group { 1 } else { 0 }
        }],
        "version": version.max(0),
        "actionType": if archive { 0 } else { 1 },
        "imei": s.imei
    });
    let resp = s
        .api_post(registry::conv::ARCHIVED_UPDATE, Some(&body))
        .await?;
    Ok(parse_archived_chat_update_response(&resp))
}

/// Extracts `act_type == "archived_chat"` (`act == "update"`) realtime control pushes.
pub fn extract_archived_chat_controls(data_node: &Value) -> Vec<ArchivedChatControlEvent> {
    let mut out = Vec::new();
    for c in iter_control_items(data_node) {
        if c.get("act_type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            != "archived_chat"
        {
            continue;
        }
        if c.get("act").and_then(Value::as_str).unwrap_or_default() != "update" {
            continue;
        }
        let d = parse_control_data(c.get("data"));
        let version = val_i64(d.get("version")).unwrap_or(0);
        let ts = val_i64(d.get("ts")).unwrap_or(0);
        let items =
            parse_archived_items(d.get("items").and_then(Value::as_array).map(Vec::as_slice));
        if version > 0 || !items.is_empty() {
            out.push(ArchivedChatControlEvent { version, items, ts });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn thread_mutations_fail_over_on_404_and_decrypt() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let spawn = |responses: Vec<(u16, String)>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let h = std::thread::spawn(move || {
                let mut paths = Vec::new();
                for (status, body) in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut raw = Vec::new();
                    while !raw.ends_with(b"\r\n\r\n") {
                        let mut b = [0u8];
                        stream.read_exact(&mut b).unwrap();
                        raw.push(b[0]);
                    }
                    let head = String::from_utf8(raw).unwrap();
                    let target = head
                        .lines()
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .to_string();
                    let clen: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    if clen > 0 {
                        let mut buf = vec![0u8; clen];
                        stream.read_exact(&mut buf).unwrap();
                    }
                    paths.push(target);
                    let reason = if status == 404 { "Not Found" } else { "OK" };
                    write!(
                        stream,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
                paths
            });
            (host, h)
        };

        let key = b"1234567890123456".to_vec();
        let pinned_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(
                &key,
                r#"{"error_code":0,"data":{"conversations":["u1"]}}"#
            ).unwrap()
        })
        .to_string();
        let ack_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{}}"#).unwrap()
        })
        .to_string();

        let (bad_conv, bad_ch) = spawn(vec![(404, "missing".into())]);
        let (good_conv, good_ch) = spawn(vec![
            (200, pinned_enc),
            (200, ack_enc.clone()),
            (200, ack_enc.clone()),
        ]);
        let (bad_chat, bad_chat_h) = spawn(vec![(404, "missing".into())]);
        let (good_chat, good_chat_h) = spawn(vec![(200, ack_enc)]);

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.convers_api = bad_conv.clone();
        s.domains.conversation = bad_conv;
        s.domains
            .service_map_candidates
            .insert("conversation".into(), vec![good_conv]);
        s.domains.chat = bad_chat;
        s.domains
            .service_map_candidates
            .insert("chat".into(), vec![good_chat]);

        assert_eq!(get_pinned(&s).await.unwrap(), vec!["u1".to_string()]);
        assert!(update_pinned_conversation(&s, "u1", false, true)
            .await
            .unwrap()
            .is_ok());
        assert!(set_hidden_conversation(&s, "u1", false, true)
            .await
            .unwrap()
            .is_ok());
        let anchor = DeleteConversationAnchor {
            owner_id: "u1".into(),
            cli_msg_id: "1".into(),
            global_msg_id: "9001".into(),
        };
        assert!(delete_conversation(&s, "u1", false, &anchor)
            .await
            .unwrap()
            .is_ok());

        let _ = bad_ch.join().unwrap();
        let _ = bad_chat_h.join().unwrap();
        assert_eq!(good_ch.join().unwrap().len(), 3);
        assert_eq!(good_chat_h.join().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn delete_conversation_rejects_empty_anchor() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(dir.path()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        let empty = DeleteConversationAnchor::default();
        let err = delete_conversation(&s, "u1", false, &empty)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("ownerId"));
    }

    #[test]
    fn parse_hidden_conversations_response_handles_nested_data_and_types() {
        let payload = json!({
            "error_code": 0,
            "data": {
                "pin": "81dc9bdb52d04dc20036dbd8313ed055",
                "threads": [
                    { "thread_id": "10001", "is_group": 0 },
                    { "thread_id": 20002, "is_group": 1 },
                    { "thread_id": "group_30003", "is_group": true },
                    { "thread_id": "0", "is_group": 0 }
                ]
            }
        });
        let snap = parse_hidden_conversations_response(&payload).unwrap();
        assert_eq!(
            snap.pin_hash.as_deref(),
            Some("81dc9bdb52d04dc20036dbd8313ed055")
        );
        assert_eq!(
            snap.threads,
            vec![
                HiddenChatThreadRef {
                    thread_id: "10001".into(),
                    is_group: false,
                },
                HiddenChatThreadRef {
                    thread_id: "20002".into(),
                    is_group: true,
                },
                HiddenChatThreadRef {
                    thread_id: "30003".into(),
                    is_group: true,
                },
            ]
        );

        let err_payload = json!({
            "error_code": 112,
            "error_message": "rate limit"
        });
        assert!(parse_hidden_conversations_response(&err_payload).is_err());
    }

    #[test]
    fn extract_hidden_chat_controls_parses_add_remove_change_pin_and_reset() {
        let payload = json!({
            "controls": [
                {
                    "content": {
                        "act_type": "mute",
                        "act": "set",
                        "data": "{}"
                    }
                },
                {
                    "content": {
                        "act_type": "hidden_chat",
                        "act": "add_remove",
                        "data": "{\"add_items\":[{\"thread_id\":\"1001\",\"is_group\":0},{\"thread_id\":\"2002\",\"is_group\":1}],\"del_items\":[{\"thread_id\":\"3003\",\"is_group\":0}]}"
                    }
                },
                {
                    "content": {
                        "act_type": "hidden_chat",
                        "act": "change_pin",
                        "data": { "pin": "d93591bdf7860e1e4ee2fca799911215" }
                    }
                },
                {
                    "content": {
                        "act_type": "hidden_chat",
                        "act": "reset",
                        "data": ""
                    }
                }
            ]
        });
        let events = extract_hidden_chat_controls(&payload);
        assert_eq!(
            events,
            vec![
                HiddenChatControlEvent::AddRemove {
                    add_items: vec![
                        HiddenChatThreadRef {
                            thread_id: "1001".into(),
                            is_group: false,
                        },
                        HiddenChatThreadRef {
                            thread_id: "2002".into(),
                            is_group: true,
                        },
                    ],
                    del_items: vec![HiddenChatThreadRef {
                        thread_id: "3003".into(),
                        is_group: false,
                    }],
                },
                HiddenChatControlEvent::ChangePin {
                    pin_hash: "d93591bdf7860e1e4ee2fca799911215".into(),
                },
                HiddenChatControlEvent::Reset,
            ]
        );
    }

    #[test]
    fn parse_pinned_conversations_response_normalizes_prefixes_skips_m1_and_handles_212() {
        let payload = json!({
            "error_code": 0,
            "data": {
                "version": 4,
                "conversations": ["m1", "M1", "u10001", "g20002", "GROUP_30003", "u10001", 40004]
            }
        });
        let refs = parse_pinned_conversations_response(&payload).unwrap();
        assert_eq!(
            refs,
            vec![
                PinnedThreadRef {
                    thread_id: "10001".into(),
                    is_group: false,
                },
                PinnedThreadRef {
                    thread_id: "20002".into(),
                    is_group: true,
                },
                PinnedThreadRef {
                    thread_id: "30003".into(),
                    is_group: true,
                },
                PinnedThreadRef {
                    thread_id: "40004".into(),
                    is_group: false,
                },
            ]
        );

        let empty_212 = json!({ "error_code": 212, "error_message": "empty" });
        assert!(parse_pinned_conversations_response(&empty_212)
            .unwrap()
            .is_empty());

        let err_112 = json!({ "error_code": 112, "error_message": "rate limit" });
        assert!(parse_pinned_conversations_response(&err_112).is_err());
    }

    #[test]
    fn extract_pinned_controls_parses_pin_and_unpin_events() {
        let payload = json!({
            "controls": [
                {
                    "content": {
                        "act_type": "pinned_convers",
                        "act": "update",
                        "data": "{\"pinIds\":[\"u1001\",\"g2002\",\"m1\"],\"action\":1,\"ts\":1731215400000}"
                    }
                },
                {
                    "content": {
                        "act_type": "pinned_convers",
                        "act": "update",
                        "data": {
                            "pinIds": ["u1001"],
                            "action": 2,
                            "ts": 1_731_215_401_000_i64
                        }
                    }
                },
                {
                    "content": {
                        "act_type": "pinned_convers",
                        "act": "update",
                        "data": {
                            "pinIds": ["u9999"],
                            "action": 3,
                            "ts": 1_731_215_402_000_i64
                        }
                    }
                },
                {
                    "content": {
                        "act_type": "pinned_convers",
                        "act": "update",
                        "data": {
                            "pinIds": ["u8888"]
                        }
                    }
                }
            ]
        });
        let events = extract_pinned_controls(&payload);
        assert_eq!(
            events,
            vec![
                PinnedControlEvent {
                    items: vec![
                        PinnedThreadRef {
                            thread_id: "1001".into(),
                            is_group: false,
                        },
                        PinnedThreadRef {
                            thread_id: "2002".into(),
                            is_group: true,
                        },
                    ],
                    pin: true,
                    ts: 1_731_215_400_000,
                },
                PinnedControlEvent {
                    items: vec![PinnedThreadRef {
                        thread_id: "1001".into(),
                        is_group: false,
                    }],
                    pin: false,
                    ts: 1_731_215_401_000,
                },
            ]
        );
    }

    #[test]
    fn delete_conversation_anchor_validates_fields_and_normalizes_self_owner() {
        let self_shorthand = DeleteConversationAnchor {
            owner_id: "0".into(),
            cli_msg_id: " 1796304718676 ".into(),
            global_msg_id: " 8558233949971 ".into(),
        };
        assert!(!self_shorthand.is_valid());

        let normalized = self_shorthand.normalized_with_self("100001");
        assert!(normalized.is_valid());
        assert_eq!(
            normalized.to_wire_json(),
            json!({
                "ownerId": "100001",
                "cliMsgId": "1796304718676",
                "globalMsgId": "8558233949971"
            })
        );

        let synthetic_cli = DeleteConversationAnchor {
            owner_id: "100001".into(),
            cli_msg_id: "local_123".into(),
            global_msg_id: "8558233949971".into(),
        };
        assert!(!synthetic_cli.is_valid());

        let synthetic_global = DeleteConversationAnchor {
            owner_id: "100001".into(),
            cli_msg_id: "1796304718676".into(),
            global_msg_id: "out_456".into(),
        };
        assert!(!synthetic_global.is_valid());

        let zero_global = DeleteConversationAnchor {
            owner_id: "100001".into(),
            cli_msg_id: "1796304718676".into(),
            global_msg_id: "0".into(),
        };
        assert!(!zero_global.is_valid());
    }
    #[test]
    fn parse_archived_chat_list_and_update_responses_accept_need_sync_and_need_resync() {
        let list_resp = json!({
            "error_code": 0,
            "data": {
                "version": 12,
                "items": [
                    { "id": "1001", "type": 0 },
                    { "id": "g2002", "type": 1 },
                    { "id": "2002", "type": 1 },
                    { "id": "0", "type": 0 }
                ]
            }
        });
        let snap = parse_archived_chat_list_response(&list_resp).unwrap();
        assert_eq!(snap.version, 12);
        assert_eq!(
            snap.items,
            vec![
                ArchivedThreadRef {
                    thread_id: "1001".into(),
                    is_group: false,
                },
                ArchivedThreadRef {
                    thread_id: "2002".into(),
                    is_group: true,
                },
            ]
        );

        let update_sync = parse_archived_chat_update_response(&json!({
            "error_code": 0,
            "data": { "version": 13, "needSync": true }
        }));
        assert!(update_sync.is_ok());
        assert_eq!(update_sync.version, 13);
        assert!(update_sync.need_resync);

        let update_resync = parse_archived_chat_update_response(&json!({
            "error_code": 0,
            "data": { "version": 14, "needResync": true }
        }));
        assert!(update_resync.is_ok());
        assert_eq!(update_resync.version, 14);
        assert!(update_resync.need_resync);

        let update_clean = parse_archived_chat_update_response(&json!({
            "error_code": 0,
            "data": { "version": 15, "needResync": false }
        }));
        assert!(update_clean.is_ok());
        assert!(!update_clean.need_resync);
    }

    #[test]
    fn extract_archived_chat_controls_parses_version_and_items() {
        let payload = json!({
            "controls": [
                {
                    "content": {
                        "act_type": "archived_chat",
                        "act": "update",
                        "data": {
                            "version": 42,
                            "ts": 1_731_215_500_000_i64,
                            "items": [
                                { "id": "1001", "type": 0 },
                                { "id": "3003", "type": 1 }
                            ]
                        }
                    }
                },
                {
                    "content": {
                        "act_type": "archived_chat",
                        "act": "other",
                        "data": { "version": 99 }
                    }
                }
            ]
        });
        let events = extract_archived_chat_controls(&payload);
        assert_eq!(
            events,
            vec![ArchivedChatControlEvent {
                version: 42,
                ts: 1_731_215_500_000,
                items: vec![
                    ArchivedThreadRef {
                        thread_id: "1001".into(),
                        is_group: false,
                    },
                    ArchivedThreadRef {
                        thread_id: "3003".into(),
                        is_group: true,
                    },
                ],
            }]
        );
    }

    #[test]
    fn parse_pin_topic_item_extracts_global_and_client_msg_ids() {
        let raw = json!({
            "id": "topic-888",
            "type": 2,
            "createTime": 1_765_000_000_000i64,
            "params": "{\"client_msg_id\":\"1765000000123\",\"global_msg_id\":\"777888999\",\"senderUid\":\"1001\",\"senderName\":\"Ngọc\",\"msg_type\":1,\"title\":\"Pin me\"}"
        });
        let msg = parse_pin_topic_item(&raw).unwrap();
        assert_eq!(msg.id, "777888999");
        assert_eq!(msg.client_message_id, "1765000000123");
        assert_eq!(msg.sender_id.as_deref(), Some("1001"));
        assert_eq!(msg.sender, "Ngọc");
        assert_eq!(msg.text, "Pin me");
        assert_eq!(msg.wire_ref.original_type, Some(json!("board.message")));
        assert!(msg.is_pinned);

        let note = json!({
            "id": "note-1",
            "type": 0,
            "startTime": -1,
            "params": "{\"title\":\"Nội quy\"}"
        });
        let parsed_note = parse_pin_topic_item(&note).unwrap();
        assert_eq!(parsed_note.id, "note-1");
        assert_eq!(parsed_note.kind, MessageKind::System);
        assert_eq!(
            parsed_note.wire_ref.original_type,
            Some(json!("board.note"))
        );

        let poll = json!({
            "id": "4455",
            "type": 3,
            "params": "{\"title\":\"Ăn trưa?\",\"pollId\":4455}"
        });
        let parsed_poll = parse_pin_topic_item(&poll).unwrap();
        assert_eq!(parsed_poll.kind, MessageKind::Poll);
        assert_eq!(parsed_poll.poll_id, Some(4455));
        assert_eq!(
            parsed_poll.wire_ref.original_type,
            Some(json!("board.poll"))
        );
    }
}
