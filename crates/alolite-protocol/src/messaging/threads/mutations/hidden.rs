//! Hidden chat, PIN management, and conversation deletion RPCs and parsers.

use anyhow::Result;
use serde_json::{json, Value};

use super::types::{
    DeleteConversationAnchor, HiddenChatControlEvent, HiddenChatSnapshot, HiddenChatThreadRef,
};
use crate::registry;
use crate::session::Session;
use crate::wire::{
    ensure_ok_code, field_str, iter_control_items, next_client_message_id, parse_control_data,
    require_login, strip_group_prefix, unwrap_data, ActionAck,
};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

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
    alolite_common::logger::log_tag(
        "threads",
        alolite_common::logger::LogLevel::Debug,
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
