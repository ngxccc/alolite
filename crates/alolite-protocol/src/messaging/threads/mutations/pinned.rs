//! Pinned conversations and pinned topic board parsing and RPCs.

use anyhow::Result;
use serde_json::{json, Value};

use super::types::{
    PinnedControlEvent, PinnedConversationWireData, PinnedConversationsWireData, PinnedThreadRef,
};
use crate::messaging::model::{MessageKind, WireMessageRef};
use crate::messaging::threads::ChatMessage;
use crate::registry;
use crate::session::Session;
use crate::wire::{
    ensure_ok_code, field_str, iter_control_items, parse_control_data, require_login,
    strip_group_prefix, unwrap_data, val_i64, ActionAck, WireData,
};
use alolite_common::clock::message_time;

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

pub(super) fn parse_pin_topic_item(item: &Value) -> Option<ChatMessage> {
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
            crate::messaging::group_board::fetch_group_pinned_topics(s, thread_id, 0).await?;
        return Ok(raw_items.iter().filter_map(parse_pin_topic_item).collect());
    }
    let (_, _, raw_items) =
        crate::messaging::group_board::fetch_friend_pinned_topics(s, thread_id, 0).await?;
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
