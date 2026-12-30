//! Friend requests, recommendations, phone lookup, and block/remove/report RPCs.

use anyhow::Result;
use serde_json::{json, Value};

use super::list::check_friendship_status;
use super::types::{
    FriendshipStatus, IncomingFriendRequest, PhoneLookupResult, PhoneProfileWireData,
};
use crate::registry::{self, CommandSpec};
use crate::session::Session;
use crate::wire::{obj, require_login, ActionAck, WireData};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

async fn post_friend_api(s: &Session, spec: CommandSpec, body: &Value) -> Result<Value> {
    s.api_post(spec, Some(body)).await
}

pub async fn send_friend_request(s: &Session, to_id: &str, msg: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[
        ("toid", json!(to_id)),
        ("msg", json!(msg)),
        ("reqsrc", json!(30)),
        ("imei", json!(s.imei)),
        ("language", json!("vi")),
    ]);
    let dec = post_friend_api(s, registry::social::FRIEND_SEND_REQ, &body).await?;
    crate::wire::ensure_ok_code(&dec, "sendreq error")?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn accept_friend_request(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid)), ("language", json!("vi"))]);
    let dec = post_friend_api(s, registry::social::FRIEND_ACCEPT, &body).await?;
    crate::wire::ensure_ok_code(&dec, "accept error")?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn undo_friend_request(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid)), ("imei", json!(s.imei))]);
    let dec = post_friend_api(s, registry::social::FRIEND_UNDO, &body).await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn reject_friend_request(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid)), ("imei", json!(s.imei))]);
    let dec = post_friend_api(s, registry::social::FRIEND_REJECT, &body).await?;
    Ok(ActionAck::from_wire(&dec))
}

fn parse_incoming_friend_request(v: &Value) -> Option<IncomingFriendRequest> {
    let info = v.get("dataInfo").unwrap_or(v);
    let recomm_type = info.get("recommType").and_then(Value::as_i64).unwrap_or(0);
    if recomm_type != 1 && recomm_type != 2 {
        return None;
    }
    let user_id = crate::wire::pick_str(info, &["userId", "uid", "fromUid", "id"])?;
    if user_id.is_empty() {
        return None;
    }
    let zalo_name = crate::wire::pick_str(info, &["zaloName", "displayName", "dName", "name"])
        .unwrap_or_default();
    let display_name = crate::wire::pick_str(info, &["displayName", "dName", "zaloName", "name"])
        .unwrap_or_else(|| {
            if zalo_name.is_empty() {
                user_id.clone()
            } else {
                zalo_name.clone()
            }
        });
    let avatar = crate::wire::pick_str(info, &["avatar", "avt"]).unwrap_or_default();
    let message = info
        .get("recommInfo")
        .or_else(|| info.get("fReqInfo"))
        .and_then(|sub| crate::wire::pick_str(sub, &["message", "msg"]))
        .or_else(|| crate::wire::pick_str(info, &["message", "msg"]))
        .unwrap_or_default();
    let created_at = info
        .get("fReqInfo")
        .and_then(|sub| sub.get("time").and_then(Value::as_i64))
        .or_else(|| {
            ["recommTime", "time", "createdTime", "ts"]
                .iter()
                .find_map(|k| info.get(*k).and_then(Value::as_i64))
        })
        .unwrap_or(0);

    Some(IncomingFriendRequest {
        user_id,
        display_name,
        zalo_name,
        avatar,
        message,
        created_at,
        recomm_type,
    })
}

/// Dismiss a friend recommendation (`/api/friend/recommendsv2/remove`, cmd `11438`).
///
/// # Errors
/// Returns an error if unauthenticated or the HTTP request fails.
pub async fn dismiss_friend_recommendation(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid)), ("imei", json!(s.imei))]);
    let dec = post_friend_api(s, registry::social::FRIEND_RECOMMENDS_V2_REMOVE, &body).await?;
    Ok(ActionAck::from_wire(&dec))
}

fn parse_outgoing_friend_request(v: &Value) -> Option<IncomingFriendRequest> {
    let user_id = crate::wire::pick_str(v, &["userId", "uid", "id"])?;
    if user_id.is_empty() {
        return None;
    }
    let zalo_name =
        crate::wire::pick_str(v, &["zaloName", "displayName", "dName", "name"]).unwrap_or_default();
    let display_name = crate::wire::pick_str(v, &["displayName", "dName", "zaloName", "name"])
        .unwrap_or_else(|| {
            if zalo_name.is_empty() {
                user_id.clone()
            } else {
                zalo_name.clone()
            }
        });
    let avatar = crate::wire::pick_str(v, &["avatar", "avt"]).unwrap_or_default();
    let freq_info = v.get("fReqInfo");
    let message = freq_info
        .and_then(|sub| crate::wire::pick_str(sub, &["message", "msg"]))
        .unwrap_or_default();
    let created_at = freq_info
        .and_then(|sub| sub.get("time").and_then(Value::as_i64))
        .unwrap_or(0);

    Some(IncomingFriendRequest {
        user_id,
        display_name,
        zalo_name,
        avatar,
        message,
        created_at,
        recomm_type: 3,
    })
}

/// Fetch pending incoming friend requests & recommendations (`/api/friend/recommendsv2/list`, cmd `11437`),
/// plus outgoing friend requests (`/api/friend/requested/list`, cmd `12203`).
///
/// # Errors
/// Returns an error if unauthenticated or the endpoint fails.
pub async fn get_incoming_friend_requests(s: &Session) -> Result<Vec<IncomingFriendRequest>> {
    require_login(s)?;
    let body = obj(&[
        ("page", json!(1)),
        ("count", json!(50)),
        ("avatar_size", json!(160)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s
        .api_get_with_plain_fallback(
            registry::social::FRIEND_RECOMMENDS_V2_LIST,
            Some(&body),
            "friends::get_incoming_friend_requests::encoded_params",
        )
        .await
        .map_err(|e| e.context("failed to load incoming friend requests"))?;
    let data_root = resp.get("data").unwrap_or(&resp);
    let mut requests: Vec<IncomingFriendRequest> = match data_root {
        Value::Array(arr) => arr
            .iter()
            .filter_map(parse_incoming_friend_request)
            .collect(),
        Value::Object(o) => {
            if let Some(arr) = ["data", "requests", "items", "recommItems"]
                .iter()
                .find_map(|k| o.get(*k).and_then(Value::as_array))
            {
                arr.iter()
                    .filter_map(parse_incoming_friend_request)
                    .collect()
            } else {
                o.values()
                    .filter_map(parse_incoming_friend_request)
                    .collect()
            }
        }
        _ => Vec::new(),
    };

    if let Ok(out_resp) = s
        .api_get_with_plain_fallback(
            registry::social::FRIEND_REQUESTED_LIST,
            Some(&body),
            "friends::get_outgoing_friend_requests::encoded_params",
        )
        .await
    {
        let out_root = out_resp.get("data").unwrap_or(&out_resp);
        if let Value::Object(o) = out_root {
            requests.extend(o.values().filter_map(parse_outgoing_friend_request));
        }
    }

    Ok(requests)
}

/// Normalize a Vietnamese or international phone string for `/api/friend/profile/get`.
pub fn normalize_phone_for_lookup(raw: &str) -> String {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if let Some(rest) = digits.strip_prefix('0') {
        format!("84{rest}")
    } else {
        digits
    }
}

pub async fn find_user_by_phone(s: &Session, raw_phone: &str) -> Result<PhoneLookupResult> {
    require_login(s)?;
    let normalized = normalize_phone_for_lookup(raw_phone);
    if normalized.len() < 8 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidPhoneNumber,
            "invalid phone number (requires at least 9 digits)",
        )
        .into());
    }
    let body = obj(&[
        ("phone", json!(normalized)),
        ("avatar_size", json!(240)),
        ("language", json!("vi")),
        ("imei", json!(s.imei)),
        ("reqSrc", json!(40)),
    ]);
    let dec = s
        .api_get(registry::social::FRIEND_PROFILE_GET, Some(&body))
        .await?;
    let env = crate::wire::ErrorEnvelopeWireData::parse(&dec);
    let code = env.code();
    if code != 0 {
        if code == 216 {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::NotFound,
                CoreErrorReason::PhoneLookupBlockedOrUnregistered,
                "phone number not registered or search blocked (code=216)",
            )
            .into());
        }
        let server_msg = env.message().trim();
        if server_msg.is_empty() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::Protocol,
                CoreErrorReason::PhoneLookupServerError,
                format!("phone lookup failed (code={code})"),
            )
            .with_param("code", code)
            .into());
        }
        return Err(
            TypedCoreError::new(CoreErrorCode::Protocol, format!("{server_msg} ({code})")).into(),
        );
    }

    let wire = PhoneProfileWireData::from_value(dec.get("data").unwrap_or(&dec));
    let Some(uid) = wire.uid() else {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::NotFound,
            CoreErrorReason::PhoneLookupNotFound,
            "no Zalo account found for phone number",
        )
        .into());
    };
    let display_name = wire
        .display_name()
        .unwrap_or_else(|| raw_phone.trim().to_string());
    let zalo_name = wire.zalo_name().unwrap_or_else(|| display_name.clone());
    let avatar = wire.avatar();
    let status = wire.status();

    let friendship = check_friendship_status(s, &uid)
        .await
        .unwrap_or(FriendshipStatus::Unknown);

    Ok(PhoneLookupResult {
        user_id: uid,
        display_name,
        zalo_name,
        phone: raw_phone.trim().to_string(),
        avatar,
        status,
        friendship,
    })
}

pub async fn block_user(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid.trim())), ("imei", json!(s.imei))]);
    let dec = s
        .api_post(registry::social::FRIEND_BLOCK, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn unblock_user(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid.trim())), ("imei", json!(s.imei))]);
    let dec = s
        .api_post(registry::social::FRIEND_UNBLOCK, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn remove_friend(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid.trim())), ("imei", json!(s.imei))]);
    let dec = s
        .api_post(registry::social::FRIEND_REMOVE, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn report_user(
    s: &Session,
    fid: &str,
    reason: i64,
    content: Option<&str>,
) -> Result<ActionAck> {
    require_login(s)?;
    let mut pairs = vec![
        ("idTo", json!(fid.trim())),
        ("objId", json!("person.profile")),
        ("reason", json!(reason.to_string())),
    ];
    if reason == 0 {
        if let Some(text) = content.map(str::trim).filter(|t| !t.is_empty()) {
            pairs.push(("content", json!(text)));
        }
    }
    let body = obj(&pairs);
    let dec = s
        .api_post(registry::social::REPORT_USER_ABUSE, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}
