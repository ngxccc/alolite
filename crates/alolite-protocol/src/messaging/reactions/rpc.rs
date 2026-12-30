//! Reaction send and react_seen HTTP RPCs.

use super::icons::reaction_code_and_type;
use super::types::ReactSeenOutcome;

pub fn classify_react_seen_ack(ack: &crate::wire::ActionAck) -> ReactSeenOutcome {
    if ack.is_ok() {
        return ReactSeenOutcome::Ack;
    }
    match ack.err_code().unwrap_or(-1) {
        112 => ReactSeenOutcome::Retryable(112),
        code => ReactSeenOutcome::TerminalStop(code),
    }
}

pub fn build_react_seen_payload(
    to_id: &str,
    is_group: bool,
    reaction_ids: &[String],
    imei: &str,
) -> serde_json::Value {
    let ids: Vec<&str> = reaction_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let seen_info = if is_group {
        let clean_grid = crate::wire::strip_group_prefix(to_id);
        serde_json::json!({
            "groupId": clean_grid,
            "msgIds": ids
        })
    } else {
        serde_json::json!({
            "uid": to_id.trim(),
            "msgIds": ids
        })
    };
    serde_json::json!({
        "seenInfos": [seen_info],
        "imei": imei
    })
}

/// Sends `POST /api/message/react_seen` (`12448`) or `/api/group/react_seen` (`12449`).
/// Retries once after 3000 ms on error code `112`; terminates immediately on `-69` or other errors.
pub async fn send_react_seen(
    s: &crate::session::Session,
    to_id: &str,
    is_group: bool,
    reaction_ids: &[String],
) -> anyhow::Result<ReactSeenOutcome> {
    crate::wire::require_login(s)?;
    if to_id.trim().is_empty() || reaction_ids.iter().all(|id| id.trim().is_empty()) {
        return Ok(ReactSeenOutcome::Ack);
    }
    let spec = if is_group {
        crate::registry::social::GROUP_REACT_SEEN
    } else {
        crate::registry::social::MSG_REACT_SEEN
    };
    let body = build_react_seen_payload(to_id, is_group, reaction_ids, &s.imei);
    let dec = s.api_post(spec, Some(&body)).await?;
    let outcome = classify_react_seen_ack(&crate::wire::ActionAck::from_wire(&dec));
    if matches!(outcome, ReactSeenOutcome::Retryable(112)) {
        tokio::time::sleep(std::time::Duration::from_millis(3000)).await;
        let retry_dec = s.api_post(spec, Some(&body)).await?;
        return Ok(classify_react_seen_ack(&crate::wire::ActionAck::from_wire(
            &retry_dec,
        )));
    }
    Ok(outcome)
}

pub(crate) fn resolve_target_msg_type(msg: &super::super::threads::ChatMessage) -> i64 {
    if let Some(t) = crate::wire::val_i64(msg.wire_ref.original_type.as_ref()) {
        if t > 0 {
            return t;
        }
    }
    if msg.sticker_id.is_some() {
        4
    } else if msg.link_url.is_some() {
        1805
    } else {
        1
    }
}

pub async fn send_reaction(
    s: &crate::session::Session,
    to_id: &str,
    is_group: bool,
    msg: &super::super::threads::ChatMessage,
    reaction: &str,
) -> anyhow::Result<crate::wire::ActionAck> {
    crate::wire::require_login(s)?;
    let now = alolite_common::clock::now_ms();
    let (r_icon, r_type) = reaction_code_and_type(reaction);
    let is_local_id = msg.id.is_empty()
        || msg.id.starts_with("out_")
        || msg.id.starts_with("local_")
        || msg.id.starts_with('.');
    let g_msg_id_val = if is_local_id {
        serde_json::json!("")
    } else {
        serde_json::json!(msg.id)
    };
    let c_msg_id = if !msg.client_message_id.is_empty() {
        msg.client_message_id
            .parse::<u64>()
            .unwrap_or(if msg.ts > 0 { msg.ts as u64 } else { now })
    } else if msg.ts > 0 {
        msg.ts as u64
    } else {
        msg.id.parse::<u64>().unwrap_or(now)
    };

    let inner_msg = serde_json::json!({
        "rMsg": [{
            "gMsgID": g_msg_id_val,
            "cMsgID": c_msg_id,
            "msgType": resolve_target_msg_type(msg)
        }],
        "rIcon": r_icon.as_ref(),
        "rType": r_type,
        "source": 6
    })
    .to_string();

    let react_list = serde_json::json!([{
        "message": inner_msg,
        "clientId": now
    }]);

    let (spec, body) = if is_group {
        let clean_grid = crate::wire::strip_group_prefix(to_id);
        (
            crate::registry::social::GROUP_REACTION,
            crate::wire::obj(&[
                ("react_list", react_list),
                ("grid", serde_json::json!(clean_grid)),
                ("imei", serde_json::json!(s.imei)),
            ]),
        )
    } else {
        (
            crate::registry::social::MSG_REACTION,
            crate::wire::obj(&[
                ("react_list", react_list),
                ("toid", serde_json::json!(to_id)),
            ]),
        )
    };

    let dec = s.api_post(spec, Some(&body)).await?;
    let ack = crate::wire::ActionAck::from_wire(&dec);
    if !ack.is_ok() {
        anyhow::bail!(
            "Zalo reaction rejected by server (code {:?}): {}",
            ack.err_code(),
            ack.error_message.as_deref().unwrap_or("unknown error")
        );
    }
    Ok(ack)
}
