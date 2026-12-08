mod mutations;
mod rtf;
#[cfg(test)]
mod tests;

pub use mutations::{
    build_delete_message_payload, delete_message, delete_message_for_me, recall_message,
    MessageDeleteTarget,
};
pub(crate) use rtf::format_incoming_zalo_rtf;
pub use rtf::{
    extract_zalo_rtf_text_properties, extract_zalo_rtf_text_properties_with_mentions,
    RtfParamsWireData, RtfStyleWireData,
};

use anyhow::Result;
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::messaging::model::{serialize_mention_info, OutgoingMention};
use crate::protocol::messaging::stickers::send_sticker_with_client_id;
use crate::protocol::messaging::threads::ChatMessage;
use crate::protocol::registry;
use crate::protocol::session::{Session, SessionError};
use crate::protocol::wire::{
    error_text, next_client_message_id, obj, require_login, strip_group_prefix, ActionAck,
    SendMessageReceipt,
};

pub(super) fn check_session_error(resp: &Value) -> Result<()> {
    let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(())
}

pub async fn send_message(s: &Session, to_id: &str, text: &str) -> Result<SendMessageReceipt> {
    send_message_with_client_id(s, to_id, text, next_client_message_id()).await
}

/// Send a 1-1 text message preserving caller-supplied `clientId` (`INV-4`).
pub async fn send_message_with_client_id(
    s: &Session,
    to_id: &str,
    text: &str,
    now: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    let (clean_text, text_props_opt) = extract_zalo_rtf_text_properties(text);
    let mut body = obj(&[
        ("toid", json!(to_id)),
        ("message", json!(clean_text)),
        ("clientId", json!(now)),
        ("imei", json!(s.imei)),
    ]);
    if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
        map.insert("textProperties".into(), json!(tp));
    }
    let resp = s.api_post(registry::message::SMS, Some(&body)).await?;
    check_session_error(&resp)?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

/// Send a group text message preserving caller-supplied `clientId` (`INV-4`).
pub async fn send_group_message_with_client_id(
    s: &Session,
    grid: &str,
    text: &str,
    now: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    let clean_grid = strip_group_prefix(grid);
    let (clean_text, text_props_opt) = extract_zalo_rtf_text_properties(text);
    let mut body = obj(&[
        ("grid", json!(clean_grid)),
        ("message", json!(clean_text)),
        ("clientId", json!(now)),
        ("imei", json!(s.imei)),
        ("visibility", json!(0)),
    ]);
    if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
        map.insert("textProperties".into(), json!(tp));
    }
    let resp = s.api_post(registry::group::SEND_MSG, Some(&body)).await?;
    check_session_error(&resp)?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

/// Route group text with mentions to `/api/group/mention` (`11198`), or plain `SEND_MSG` when empty.
pub async fn send_group_message_with_mentions(
    s: &Session,
    grid: &str,
    text: &str,
    mentions: &[OutgoingMention],
    now: u64,
) -> Result<SendMessageReceipt> {
    let (clean_text, text_props_opt, remapped_mentions) =
        extract_zalo_rtf_text_properties_with_mentions(text, mentions);
    let Some(mention_info) = serialize_mention_info(&remapped_mentions) else {
        return send_group_message_with_client_id(s, grid, text, now).await;
    };
    require_login(s)?;
    let clean_grid = strip_group_prefix(grid);
    let mut body = obj(&[
        ("grid", json!(clean_grid)),
        ("message", json!(clean_text)),
        ("clientId", json!(now)),
        ("mentionInfo", json!(mention_info)),
        ("language", json!("vi")),
        ("visibility", json!(0)),
        ("imei", json!(s.imei)),
    ]);
    if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
        map.insert("textProperties".into(), json!(tp));
    }
    let resp = s.api_post(registry::group::MENTION, Some(&body)).await?;
    check_session_error(&resp)?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

/// Send a quote/reply message preserving `clientId`, falling back to plain text on quote failure.
pub async fn send_quote_message_with_client_id(
    s: &Session,
    to_id: &str,
    text: &str,
    quoted: &ChatMessage,
    is_group: bool,
    now: u64,
) -> Result<SendMessageReceipt> {
    send_quote_message_with_mentions(s, to_id, text, quoted, is_group, &[], now).await
}

/// Send a quote/reply message with optional group `mentionInfo`, preserving mentions on fallback.
pub async fn send_quote_message_with_mentions(
    s: &Session,
    to_id: &str,
    text: &str,
    quoted: &ChatMessage,
    is_group: bool,
    mentions: &[OutgoingMention],
    now: u64,
) -> Result<SendMessageReceipt> {
    let login = require_login(s)?;
    let my_uid = login.uin.as_str();
    let qmsg_owner = if quoted.is_outgoing {
        my_uid
    } else if !quoted.sender.is_empty() && quoted.sender.chars().all(|c| c.is_ascii_digit()) {
        quoted.sender.as_str()
    } else if !is_group {
        to_id
    } else {
        "0"
    };

    let qmsg_id_num = quoted
        .id
        .trim()
        .parse::<u64>()
        .ok()
        .or_else(|| {
            quoted
                .wire_ref
                .server_id
                .as_ref()
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
        })
        .unwrap_or_else(|| now.saturating_sub(1000));
    let qmsg_ts = if quoted.ts > 0 {
        quoted.ts as u64
    } else {
        now.saturating_sub(1000)
    };
    let qmsg_cli_id = quoted
        .client_message_id
        .trim()
        .parse::<u64>()
        .ok()
        .or_else(|| {
            quoted
                .wire_ref
                .client_id
                .as_ref()
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
        })
        .unwrap_or(qmsg_ts);

    let quote_res: Result<Value> = async {
        if quoted.id.starts_with("out_") || quoted.id.starts_with("local_") || quoted.id.is_empty()
        {
            anyhow::bail!("local quote id");
        }
        let (clean_text, text_props_opt, remapped_mentions) =
            extract_zalo_rtf_text_properties_with_mentions(text, mentions);
        if is_group {
            let clean_grid = strip_group_prefix(to_id);
            let mut body = obj(&[
                ("grid", json!(clean_grid)),
                ("message", json!(clean_text)),
                ("clientId", json!(now)),
                ("language", json!("vi")),
                ("qmsgOwner", json!(qmsg_owner)),
                ("qmsgId", json!(qmsg_id_num)),
                ("qmsgCliId", json!(qmsg_cli_id)),
                ("qmsgType", json!(1)),
                ("qmsg", json!(quoted.text)),
                ("qmsgTs", json!(qmsg_ts)),
                ("visibility", json!(0)),
                ("ttl", json!(0)),
                ("imei", json!(s.imei)),
                ("zsource", json!(101)),
            ]);
            if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
                map.insert("textProperties".into(), json!(tp));
            }
            if let (Some(mention_info), Some(map)) = (
                serialize_mention_info(&remapped_mentions),
                body.as_object_mut(),
            ) {
                map.insert("mentionInfo".into(), json!(mention_info));
            }
            let resp = s.api_post(registry::group::QUOTE, Some(&body)).await?;
            if crate::protocol::wire::ErrorEnvelopeWireData::parse(&resp).code() != 0 {
                anyhow::bail!("quote error");
            }
            Ok(resp)
        } else {
            let mut body = obj(&[
                ("toid", json!(to_id)),
                ("message", json!(clean_text)),
                ("clientId", json!(now)),
                ("qmsgOwner", json!(qmsg_owner)),
                ("qmsgId", json!(qmsg_id_num)),
                ("qmsgCliId", json!(qmsg_cli_id)),
                ("qmsgType", json!(1)),
                ("qmsgTs", json!(qmsg_ts)),
                ("qmsg", json!(quoted.text)),
                ("imei", json!(s.imei)),
                ("ttl", json!(0)),
                ("zsource", json!(101)),
            ]);
            if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
                map.insert("textProperties".into(), json!(tp));
            }
            let resp = s.api_post(registry::message::QUOTE, Some(&body)).await?;
            if crate::protocol::wire::ErrorEnvelopeWireData::parse(&resp).code() != 0 {
                anyhow::bail!("quote error");
            }
            Ok(resp)
        }
    }
    .await;

    match quote_res {
        Ok(r) => Ok(SendMessageReceipt::from_wire(&r)),
        Err(_) => {
            if is_group {
                send_group_message_with_mentions(s, to_id, text, mentions, now).await
            } else {
                send_message_with_client_id(s, to_id, text, now).await
            }
        }
    }
}

pub async fn forward_message(
    s: &Session,
    target_id: &str,
    target_is_group: bool,
    msg: &ChatMessage,
) -> Result<SendMessageReceipt> {
    forward_message_with_client_id(s, target_id, target_is_group, msg, next_client_message_id())
        .await
}

pub async fn forward_message_with_client_id(
    s: &Session,
    target_id: &str,
    target_is_group: bool,
    msg: &ChatMessage,
    now: u64,
) -> Result<SendMessageReceipt> {
    if msg.is_oa() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ForwardOaUnsupported,
            "forwarding Official Account (OA) messages is not supported",
        )
        .into());
    }
    if let Some(sid) = msg.sticker_id.filter(|&id| id > 0) {
        let cid = msg.sticker_cate_id.unwrap_or(0);
        let stype = msg.sticker_type.unwrap_or(7);
        return send_sticker_with_client_id(s, target_id, sid, cid, stype, target_is_group, now)
            .await;
    }
    if target_is_group {
        send_group_message_with_client_id(s, target_id, &msg.text, now).await
    } else {
        send_message_with_client_id(s, target_id, &msg.text, now).await
    }
}

pub async fn send_contact_card(
    s: &Session,
    conv_id: &str,
    is_group: bool,
    contact_id: &str,
    qr_code_url: Option<&str>,
    phone: Option<&str>,
) -> Result<(SendMessageReceipt, String)> {
    let clean_contact = contact_id.trim();
    let mut resolved_qr = qr_code_url
        .and_then(crate::protocol::messaging::cards::sanitize_http_url)
        .unwrap_or_default();
    if resolved_qr.is_empty() && !clean_contact.is_empty() {
        let qr_req = json!({ "fids": [clean_contact] });
        if let Ok(qr_resp) = s
            .api_post(
                crate::protocol::registry::social::FRIEND_MGET_QR,
                Some(&qr_req),
            )
            .await
        {
            if let Some(qr_map) = crate::protocol::wire::unwrap_data(&qr_resp).as_object() {
                if let Some(url) = qr_map
                    .get(clean_contact)
                    .and_then(|v| v.as_str())
                    .and_then(crate::protocol::messaging::cards::sanitize_http_url)
                {
                    resolved_qr = url;
                }
            }
        }
    }
    let client_id = crate::protocol::wire::next_client_message_id();
    let (spec, params) = crate::protocol::messaging::cards::build_send_contact_card_payload(
        conv_id,
        is_group,
        clean_contact,
        &resolved_qr,
        phone,
        &s.imei,
        client_id,
    )?;
    let resp = s.api_post(spec, Some(&params)).await?;
    Ok((SendMessageReceipt::from_wire(&resp), resolved_qr))
}

pub async fn send_bank_card(
    s: &Session,
    conv_id: &str,
    is_group: bool,
    card: &crate::protocol::messaging::cards::BankCardPayload,
) -> Result<SendMessageReceipt> {
    let msg_id = crate::protocol::wire::next_client_message_id();
    let params = crate::protocol::messaging::cards::build_send_bank_card_payload(
        conv_id, is_group, card, msg_id, msg_id,
    )?;
    let resp = s
        .api_post(crate::protocol::registry::transfer::CARD, Some(&params))
        .await?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

/// No-ops with `ActionAck::ok()` when Privacy Guard blocks typing indicators.
pub async fn send_typing_indicator(
    s: &Session,
    thread_id: &str,
    is_group: bool,
) -> Result<ActionAck> {
    require_login(s)?;
    if s.privacy.block_typing() {
        return Ok(ActionAck::ok());
    }
    let clean = strip_group_prefix(thread_id).trim_start_matches('u').trim();
    if clean.is_empty() {
        return Ok(ActionAck::ok());
    }
    let (spec, body) = if is_group {
        (
            registry::group::TYPING,
            json!({
                "grid": clean,
                "imei": s.imei,
            }),
        )
    } else {
        (
            registry::message::TYPING,
            json!({
                "toid": clean,
                "destType": 0,
                "imei": s.imei,
            }),
        )
    };
    let dec = s.api_post(spec, Some(&body)).await?;
    Ok(ActionAck::from_wire(&dec))
}
