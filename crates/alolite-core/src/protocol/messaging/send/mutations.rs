use anyhow::Result;
use serde_json::{json, Value};

use crate::clock::now_ms;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::messaging::threads::ChatMessage;
use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{obj, require_login, strip_group_prefix, ActionAck};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub enum MessageDeleteTarget {
    #[default]
    ForMe,
    GroupAdmin,
}

impl MessageDeleteTarget {
    pub fn only_me_flag(self) -> u8 {
        match self {
            Self::ForMe => 1,
            Self::GroupAdmin => 0,
        }
    }
}

pub fn build_delete_message_payload(
    login_uin: &str,
    imei: &str,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
    target: MessageDeleteTarget,
    req_cli_msg_id: u64,
) -> Result<(registry::CommandSpec, Value)> {
    if target == MessageDeleteTarget::GroupAdmin {
        if !is_group {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::GroupAdminDeleteRequiresGroup,
                "group admin delete is only valid for group chats",
            )
            .into());
        }
        if msg.is_recalled_message() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::GroupAdminDeleteRecalledUnsupported,
                "cannot delete a recalled message as group admin",
            )
            .into());
        }
    }

    let dest_id = if is_group {
        strip_group_prefix(to_id).trim()
    } else {
        to_id.trim()
    };
    let is_numeric_uid = |s: &str| {
        let t = s.trim();
        !t.is_empty() && t != "0" && t.chars().all(|c| c.is_ascii_digit())
    };
    let wire_sender_uid = ["uidFrom", "fromUid", "fromId", "senderId"]
        .iter()
        .find_map(|key| {
            msg.wire_ref
                .fields
                .get(*key)
                .and_then(|v| match v {
                    Value::String(s) => Some(s.trim().to_string()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .filter(|s| is_numeric_uid(s))
        });
    let owner_id_owned: String;
    let owner_id = if msg.is_outgoing {
        login_uin.trim()
    } else if !is_group {
        dest_id
    } else if let Some(uid) = msg
        .sender_id
        .as_deref()
        .map(str::trim)
        .filter(|uid| is_numeric_uid(uid))
    {
        uid
    } else if let Some(uid) = wire_sender_uid {
        owner_id_owned = uid;
        owner_id_owned.as_str()
    } else if is_numeric_uid(&msg.sender) {
        msg.sender.trim()
    } else if let Some(uid) = msg
        .sender_id
        .as_deref()
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
    {
        uid
    } else {
        msg.sender.trim()
    };
    let wire_cli_id = ["cliMsgId", "clientId", "client_message_id"]
        .iter()
        .find_map(|key| {
            msg.wire_ref.fields.get(*key).and_then(|v| match v {
                Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
        });
    let cli_id = if !msg.client_message_id.trim().is_empty() {
        msg.client_message_id.trim().to_string()
    } else if let Some(cid) = wire_cli_id {
        cid
    } else if msg.ts > 0 {
        msg.ts.to_string()
    } else {
        req_cli_msg_id.to_string()
    };

    let msgs_arr = json!([{
        "cliMsgId": cli_id,
        "globalMsgId": msg.id,
        "ownerId": owner_id,
        "destId": dest_id
    }]);

    let only_me = target.only_me_flag();
    if is_group {
        let body = obj(&[
            ("grid", json!(dest_id)),
            ("cliMsgId", json!(req_cli_msg_id)),
            ("msgs", msgs_arr),
            ("onlyMe", json!(only_me)),
        ]);
        Ok((registry::group::DELETE_MSG, body))
    } else {
        let body = obj(&[
            ("toid", json!(dest_id)),
            ("cliMsgId", json!(req_cli_msg_id)),
            ("msgs", msgs_arr),
            ("onlyMe", json!(only_me)),
            ("imei", json!(imei)),
        ]);
        Ok((registry::message::DELETE, body))
    }
}

pub async fn delete_message(
    s: &Session,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
    target: MessageDeleteTarget,
) -> Result<ActionAck> {
    let login = require_login(s)?;
    let now = now_ms();
    let (cmd, body) =
        build_delete_message_payload(&login.uin, &s.imei, to_id, is_group, msg, target, now)?;
    let dec = s.api_post(cmd, Some(&body)).await?;
    let mut ack = ActionAck::from_wire(&dec);
    if ack.is_ok() {
        if let Some(status) = crate::protocol::wire::unwrap_data(&dec)
            .get("status")
            .and_then(Value::as_i64)
            .filter(|code| *code != 0)
        {
            ack.error_code = Some(status);
            if ack.error_message.is_none() {
                ack.error_message = Some(format!("delete_message status {status}"));
            }
        }
    }
    Ok(ack)
}

pub async fn delete_message_for_me(
    s: &Session,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
) -> Result<ActionAck> {
    delete_message(s, to_id, is_group, msg, MessageDeleteTarget::ForMe).await
}

pub async fn recall_message(
    s: &Session,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
) -> Result<ActionAck> {
    require_login(s)?;
    let now = now_ms();
    let cli_id = if msg.ts > 0 {
        msg.ts.to_string()
    } else {
        now.to_string()
    };

    if is_group {
        let clean_grid = strip_group_prefix(to_id);
        let body = obj(&[
            ("msgId", json!(msg.id)),
            ("grid", json!(clean_grid)),
            ("clientId", json!(now)),
            ("visibility", json!(0)),
            ("cliMsgIdUndo", json!(cli_id)),
            ("imei", json!(s.imei)),
        ]);
        let dec = s.api_post(registry::group::UNDO_MSG, Some(&body)).await?;
        Ok(ActionAck::from_wire(&dec))
    } else {
        let body = obj(&[
            ("msgId", json!(msg.id)),
            ("toid", json!(to_id)),
            ("clientId", json!(now)),
            ("cliMsgIdUndo", json!(cli_id)),
        ]);
        let dec = s.api_post(registry::message::UNDO, Some(&body)).await?;
        Ok(ActionAck::from_wire(&dec))
    }
}
