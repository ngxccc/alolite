//! Archived chat list, update RPCs, and realtime control event extraction.

use anyhow::Result;
use serde_json::{json, Value};

use super::types::{
    ArchivedChatControlEvent, ArchivedChatItemWireData, ArchivedChatListWireData,
    ArchivedChatSnapshot, ArchivedChatUpdateAck, ArchivedChatUpdateWireData, ArchivedThreadRef,
};
use crate::registry;
use crate::session::Session;
use crate::wire::{
    ensure_ok_code, iter_control_items, parse_control_data, require_login, strip_group_prefix,
    unwrap_data, val_i64, ActionAck, WireData,
};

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
