use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::groups::{get_groups, resolve_thread_names};
use crate::clock::{message_time, unix_now};
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::messaging::threads::{merge_thread_into, Thread};
use crate::protocol::registry::{self, CommandSpec};
use crate::protocol::session::Session;
use crate::protocol::wire::{
    is_group_flag, obj, require_login, unwrap_data, val_i64, ActionAck, WireData,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
pub enum FriendshipStatus {
    #[default]
    Unknown,
    Friend,
    OutgoingPending,
    IncomingPending,
    Stranger,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PhoneLookupResult {
    pub user_id: String,
    pub display_name: String,
    pub zalo_name: String,
    pub phone: String,
    pub avatar: String,
    pub status: String,
    #[serde(default)]
    pub friendship: FriendshipStatus,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct UserProfileDetail {
    pub user_id: String,
    pub display_name: String,
    pub zalo_name: String,
    pub avatar: String,
    pub full_avatar: String,
    pub feed_photos: Vec<String>,
    pub cover: String,
    pub gender: i64,
    pub sdob: String,
    pub status: String,
    pub biz_pkg_id: i32,
    pub biz_desc: String,
    pub biz_cate: String,
    pub biz_addr: String,
    pub biz_website: String,
    pub biz_email: String,
    pub is_online: bool,
    pub last_online_label: String,
    pub phone_number: String,
    pub is_friend: bool,
    pub is_blocked: bool,
}

/// One incoming friend request from `/api/friend/requested/list` (cmd `12203`).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct IncomingFriendRequest {
    pub user_id: String,
    pub display_name: String,
    pub zalo_name: String,
    pub avatar: String,
    pub message: String,
    pub created_at: i64,
    #[serde(default)]
    pub recomm_type: i64,
}

/// Ordered alias lookup over optional wire fields, mirroring [`crate::protocol::wire::pick_str`] semantics.
fn pick_alias(fields: &[&Option<Value>]) -> Option<String> {
    fields
        .iter()
        .find_map(|field| crate::protocol::wire::field_str(field.as_ref()))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FriendWireData {
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "friendId")]
    pub friend_id: Option<Value>,
    #[serde(rename = "globalId")]
    pub global_id: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name_camel: Option<Value>,
    #[serde(rename = "zaloName")]
    pub zalo_name: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name_snake: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "profile_displayName")]
    pub profile_display_name: Option<Value>,
    #[serde(rename = "profile")]
    pub profile: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
    #[serde(rename = "profile_avatar")]
    pub profile_avatar: Option<Value>,
    #[serde(rename = "phoneNumber")]
    pub phone_number_camel: Option<Value>,
    #[serde(rename = "phone_number")]
    pub phone_number_snake: Option<Value>,
    #[serde(rename = "phone")]
    pub phone: Option<Value>,
    #[serde(rename = "lastActionTime")]
    pub last_action_time: Option<Value>,
}

impl FriendWireData {
    pub fn id(&self) -> Option<String> {
        pick_alias(&[
            &self.user_id,
            &self.uid,
            &self.id,
            &self.friend_id,
            &self.global_id,
        ])
    }

    pub fn display_name(&self) -> Option<String> {
        pick_alias(&[
            &self.display_name_camel,
            &self.zalo_name,
            &self.display_name_snake,
            &self.name,
        ])
        .or_else(|| {
            self.profile_display_name
                .as_ref()
                .or_else(|| self.profile.as_ref().and_then(|p| p.get("displayName")))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
    }

    pub fn avatar(&self) -> Option<String> {
        pick_alias(&[&self.avatar_url, &self.avt, &self.profile_avatar])
    }

    pub fn phone(&self) -> Option<String> {
        pick_alias(&[
            &self.phone_number_camel,
            &self.phone_number_snake,
            &self.phone,
        ])
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneProfileWireData {
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "globalId")]
    pub global_id: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name_snake: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name_camel: Option<Value>,
    #[serde(rename = "zalo_name")]
    pub zalo_name_snake: Option<Value>,
    #[serde(rename = "zaloName")]
    pub zalo_name_camel: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
    #[serde(rename = "status")]
    pub status: Option<Value>,
}

impl PhoneProfileWireData {
    pub fn uid(&self) -> Option<String> {
        pick_alias(&[&self.uid, &self.user_id, &self.id, &self.global_id])
    }

    pub fn display_name(&self) -> Option<String> {
        pick_alias(&[
            &self.display_name_snake,
            &self.display_name_camel,
            &self.zalo_name_snake,
            &self.zalo_name_camel,
        ])
    }

    pub fn zalo_name(&self) -> Option<String> {
        pick_alias(&[
            &self.zalo_name_snake,
            &self.zalo_name_camel,
            &self.display_name_snake,
            &self.display_name_camel,
        ])
    }

    pub fn avatar(&self) -> String {
        pick_alias(&[&self.avatar_url, &self.avt]).unwrap_or_default()
    }

    pub fn status(&self) -> String {
        pick_alias(&[&self.status]).unwrap_or_default()
    }
}

pub(crate) fn parse_thread(v: &Value) -> Option<Thread> {
    let wire = FriendWireData::from_value(v);
    let id = wire.id()?;
    let name = wire.display_name().unwrap_or_else(|| id.clone());
    let avatar = wire.avatar();
    let phone = wire.phone();
    let is_group = is_group_flag(v);
    let time = val_i64(wire.last_action_time.as_ref())
        .map(message_time)
        .unwrap_or_default();

    Some(Thread {
        id,
        name,
        time,
        avatar,
        phone,
        is_group,
        ..Default::default()
    })
}

pub async fn get_friends(s: &Session) -> Result<Vec<Thread>> {
    get_friends_with(s, |_| {}).await
}

/// Runs `preload` on parsed friends before merging groups so callers can hydrate SQLite outside `protocol/`.
pub async fn get_friends_with<F>(s: &Session, preload: F) -> Result<Vec<Thread>>
where
    F: FnOnce(&mut Vec<Thread>),
{
    require_login(s)?;
    let body = obj(&[
        ("incInvalid", json!(1)),
        ("page", json!(1)),
        ("count", json!(20000)),
        ("avatar_size", json!(160)),
        ("actiontime", json!(0)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s
        .api_get_with_plain_fallback(
            registry::social::GET_FRIENDS,
            Some(&body),
            "friends::get_friends::encoded_params",
        )
        .await
        .map_err(|e| e.context("failed to load friend list"))?;
    let data_root = resp.get("data").unwrap_or(&resp);
    let mut threads: Vec<Thread> = match data_root {
        Value::Array(items) => items.iter().filter_map(parse_thread).collect(),
        Value::Object(o) if o.contains_key("friends") => o["friends"]
            .as_array()
            .map(|a| a.iter().filter_map(parse_thread).collect())
            .unwrap_or_default(),
        Value::Object(o) if o.get("data").and_then(Value::as_array).is_some() => o["data"]
            .as_array()
            .map(|a| a.iter().filter_map(parse_thread).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };

    if let Some(li) = &s.login {
        if !li.send2me_id.is_empty() && !threads.iter().any(|t| t.id == li.send2me_id) {
            threads.insert(
                0,
                Thread {
                    id: li.send2me_id.clone(),
                    name: "Cloud của tôi (Lưu trữ)".into(),
                    ..Default::default()
                },
            );
        }
    }

    preload(&mut threads);

    if let Ok(mut groups) = get_groups(s).await {
        for g in groups.drain(..) {
            if let Some(existing) = threads.iter_mut().find(|t| t.id == g.id) {
                merge_thread_into(existing, g, true);
            } else {
                threads.push(g);
            }
        }
    }

    resolve_thread_names(s, &mut threads).await;

    Ok(threads)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FriendReqStatusWireData {
    #[serde(alias = "is_friend")]
    pub is_friend: Option<Value>,
    #[serde(alias = "is_requesting")]
    pub is_requesting: Option<Value>,
    #[serde(alias = "is_requested")]
    pub is_requested: Option<Value>,
}

impl FriendReqStatusWireData {
    pub fn to_status(&self) -> FriendshipStatus {
        let flag = |v: Option<&Value>| {
            v.and_then(|val| {
                val.as_i64()
                    .or_else(|| val.as_bool().map(|b| if b { 1 } else { 0 }))
            })
            .unwrap_or(0)
        };
        if flag(self.is_friend.as_ref()) == 1 {
            FriendshipStatus::Friend
        } else if flag(self.is_requesting.as_ref()) == 1 {
            FriendshipStatus::IncomingPending
        } else if flag(self.is_requested.as_ref()) == 1 {
            FriendshipStatus::OutgoingPending
        } else {
            FriendshipStatus::Stranger
        }
    }
}

pub fn parse_friendship_status_response(resp: &Value) -> FriendshipStatus {
    let d = unwrap_data(resp);
    let wire: FriendReqStatusWireData = serde_json::from_value(d.clone()).unwrap_or_default();
    wire.to_status()
}

pub async fn check_friendship_status(s: &Session, fid: &str) -> Result<FriendshipStatus> {
    let resp = get_friend_request_status(s, fid).await?;
    Ok(parse_friendship_status_response(&resp))
}

pub async fn get_friend_request_status(s: &Session, fid: &str) -> Result<Value> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid)), ("imei", json!(s.imei))]);
    s.api_get(registry::social::FRIEND_REQ_STATUS, Some(&body))
        .await
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserProfilePrivacySettings {
    /// Kept as `Option<Value>` because Zalo returns both boolean (`true`/`false`) and numeric (`1`/`0`).
    #[serde(rename = "show_online_status", alias = "showOnlineStatus")]
    pub show_online_status: Option<Value>,
}

impl UserProfilePrivacySettings {
    /// Fails closed (`false`) when the key is missing or unparseable inside a present `settings` object.
    pub fn show_online_status_enabled(&self) -> bool {
        let Some(raw) = self.show_online_status.as_ref() else {
            return false;
        };
        match raw {
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_i64().is_some_and(|v| v != 0),
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => true,
                "false" | "0" => false,
                _ => false,
            },
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastOnlineWireData {
    #[serde(rename = "lastOnline")]
    pub last_online: Option<Value>,
    pub settings: Option<UserProfilePrivacySettings>,
}

impl LastOnlineWireData {
    pub fn last_online_ms(&self) -> i64 {
        val_i64(self.last_online.as_ref()).unwrap_or(0)
    }

    /// Defaults to `true` when `settings` is omitted; fails closed when `settings` is present and disables visibility.
    pub fn is_visible(&self) -> bool {
        self.settings
            .as_ref()
            .map(UserProfilePrivacySettings::show_online_status_enabled)
            .unwrap_or(true)
    }
}

/// Formats `(is_online, relative_label)` from a `LastOnlineWireData` snapshot; returns `(false, "")` when hidden or absent.
#[must_use]
pub fn format_last_online_status(wire_data: &LastOnlineWireData, now_sec: i64) -> (bool, String) {
    if !wire_data.is_visible() {
        return (false, String::new());
    }
    let last_onl_raw = wire_data.last_online_ms();
    if last_onl_raw <= 0 {
        return (false, String::new());
    }
    let last_sec = if last_onl_raw > 10_000_000_000 {
        last_onl_raw / 1000
    } else {
        last_onl_raw
    };
    let diff_sec = (now_sec - last_sec).max(0);
    if diff_sec <= 300 {
        return (true, "Vừa mới truy cập".into());
    }
    let mins = diff_sec / 60;
    if mins < 60 {
        return (false, format!("Truy cập {mins} phút trước"));
    }
    let hours = diff_sec / 3600;
    if hours < 24 {
        return (false, format!("Truy cập {hours} giờ trước"));
    }
    let days = (diff_sec / 86400).min(7);
    (false, format!("Truy cập {days} ngày trước"))
}

/// Returns `(is_online, relative_label)`; `is_online` is `true` only within 5 minutes when `show_online_status` allows it.
pub async fn get_user_online_status(s: &Session, uid: &str) -> Result<(bool, String)> {
    if s.login.is_none() || uid.trim().is_empty() {
        return Ok((false, String::new()));
    }
    let body = obj(&[
        ("uid", json!(uid.trim())),
        ("conv_type", json!(1)),
        ("imei", json!(s.imei)),
    ]);
    let mut dec = s
        .api_get(registry::social::PROFILE_LAST_ONLINE, Some(&body))
        .await?;
    if crate::protocol::wire::ErrorEnvelopeWireData::parse(&dec).code() != 0 {
        return Ok((false, String::new()));
    }
    if let Some(d_str) = dec.get("data").and_then(Value::as_str) {
        if let Ok(parsed) = serde_json::from_str::<Value>(d_str.trim()) {
            dec["data"] = parsed;
        }
    }
    let d = unwrap_data(&dec);
    let wire_data: LastOnlineWireData = serde_json::from_value(d.clone()).unwrap_or_default();
    Ok(format_last_online_status(&wire_data, unix_now()))
}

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
    crate::protocol::wire::ensure_ok_code(&dec, "sendreq error")?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn accept_friend_request(s: &Session, fid: &str) -> Result<ActionAck> {
    require_login(s)?;
    let body = obj(&[("fid", json!(fid)), ("language", json!("vi"))]);
    let dec = post_friend_api(s, registry::social::FRIEND_ACCEPT, &body).await?;
    crate::protocol::wire::ensure_ok_code(&dec, "accept error")?;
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
    let user_id = crate::protocol::wire::pick_str(info, &["userId", "uid", "fromUid", "id"])?;
    if user_id.is_empty() {
        return None;
    }
    let zalo_name =
        crate::protocol::wire::pick_str(info, &["zaloName", "displayName", "dName", "name"])
            .unwrap_or_default();
    let display_name =
        crate::protocol::wire::pick_str(info, &["displayName", "dName", "zaloName", "name"])
            .unwrap_or_else(|| {
                if zalo_name.is_empty() {
                    user_id.clone()
                } else {
                    zalo_name.clone()
                }
            });
    let avatar = crate::protocol::wire::pick_str(info, &["avatar", "avt"]).unwrap_or_default();
    let message = info
        .get("recommInfo")
        .or_else(|| info.get("fReqInfo"))
        .and_then(|sub| crate::protocol::wire::pick_str(sub, &["message", "msg"]))
        .or_else(|| crate::protocol::wire::pick_str(info, &["message", "msg"]))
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
    let user_id = crate::protocol::wire::pick_str(v, &["userId", "uid", "id"])?;
    if user_id.is_empty() {
        return None;
    }
    let zalo_name =
        crate::protocol::wire::pick_str(v, &["zaloName", "displayName", "dName", "name"])
            .unwrap_or_default();
    let display_name =
        crate::protocol::wire::pick_str(v, &["displayName", "dName", "zaloName", "name"])
            .unwrap_or_else(|| {
                if zalo_name.is_empty() {
                    user_id.clone()
                } else {
                    zalo_name.clone()
                }
            });
    let avatar = crate::protocol::wire::pick_str(v, &["avatar", "avt"]).unwrap_or_default();
    let freq_info = v.get("fReqInfo");
    let message = freq_info
        .and_then(|sub| crate::protocol::wire::pick_str(sub, &["message", "msg"]))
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
    let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(&dec);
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

pub fn parse_user_profile_detail(uid: &str, dec: &Value) -> Result<UserProfileDetail> {
    let data = dec.get("data").unwrap_or(dec);
    let profile = data
        .get("changed_profiles")
        .and_then(Value::as_object)
        .and_then(|map| map.get(uid).or_else(|| map.values().next()))
        .unwrap_or(data);
    let pick_str = |keys: &[&str]| -> String {
        keys.iter()
            .find_map(|k| profile.get(*k).and_then(Value::as_str))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_default()
    };
    let user_id = {
        let found = pick_str(&["userId", "uid", "id"]);
        if found.is_empty() {
            uid.to_string()
        } else {
            found
        }
    };
    let display_name = pick_str(&["displayName", "display_name", "zaloName", "zalo_name"]);
    let zalo_name = {
        let z = pick_str(&["zaloName", "zalo_name"]);
        if z.is_empty() {
            display_name.clone()
        } else {
            z
        }
    };
    let avatar = pick_str(&["avatar", "avt"]);
    let cover = pick_str(&["cover", "bgavatar"]);
    let gender = val_i64(profile.get("gender")).unwrap_or(-1);
    let sdob = pick_str(&["sdob"]);
    let status = pick_str(&["status"]);
    let phone_number = pick_str(&["phoneNumber", "phone_number", "phone"]);
    let is_friend = val_i64(profile.get("isFr")).unwrap_or(0) == 1;
    let is_blocked = val_i64(profile.get("isBlocked")).unwrap_or(0) == 1
        || profile
            .get("isBlocked")
            .and_then(Value::as_bool)
            .unwrap_or(false);

    Ok(UserProfileDetail {
        user_id,
        display_name,
        zalo_name,
        avatar,
        full_avatar: String::new(),
        feed_photos: Vec::new(),
        cover,
        gender,
        sdob,
        status,
        biz_pkg_id: 0,
        biz_desc: String::new(),
        biz_cate: String::new(),
        biz_addr: String::new(),
        biz_website: String::new(),
        biz_email: String::new(),
        is_online: false,
        last_online_label: String::new(),
        phone_number,
        is_friend,
        is_blocked,
    })
}

pub fn extract_full_avatar_url(dec: &Value) -> Option<String> {
    let data = dec.get("data").unwrap_or(dec);
    ["full_avatar", "bk_full_avatar"]
        .iter()
        .find_map(|k| {
            data.get(*k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(str::to_string)
}

pub fn extract_profile_extra_photos(dec: &Value) -> Vec<String> {
    let raw_data = crate::protocol::wire::unwrap_data(dec);
    let parsed;
    let data = if let Some(s) = raw_data.as_str() {
        parsed = serde_json::from_str::<Value>(s).unwrap_or(Value::Null);
        &parsed
    } else {
        raw_data
    };
    let Some(items) = data.get("photos").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            item.as_str().or_else(|| {
                item.get("url")
                    .or_else(|| item.get("oriUrl"))
                    .or_else(|| item.get("thumb"))
                    .and_then(Value::as_str)
            })
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub async fn get_user_profile(s: &Session, uid: &str) -> Result<UserProfileDetail> {
    require_login(s)?;
    let clean_uid = uid.trim();
    if clean_uid.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidUserId,
            "missing user id",
        )
        .into());
    }
    let versioned = if clean_uid.contains('_') {
        clean_uid.to_string()
    } else {
        format!("{clean_uid}_0")
    };
    let body = obj(&[
        ("phonebook_version", json!(0)),
        ("friend_pversion_map", json!([versioned])),
        ("avatar_size", json!(240)),
        ("language", json!("vi")),
        ("show_online_status", json!(1)),
        ("imei", json!(s.imei)),
    ]);
    let dec = s
        .api_post(registry::social::GET_PROFILES_V2, Some(&body))
        .await?;
    let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(&dec);
    let code = env.code();
    if code != 0 {
        let server_msg = env.message().trim();
        if server_msg.is_empty() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::Protocol,
                CoreErrorReason::UserProfileServerError,
                format!("failed to load user profile (code={code})"),
            )
            .with_param("code", code)
            .into());
        }
        return Err(
            TypedCoreError::new(CoreErrorCode::Protocol, format!("{server_msg} ({code})")).into(),
        );
    }
    let mut detail = parse_user_profile_detail(clean_uid, &dec)?;
    let avatar_body = obj(&[("fid", json!(clean_uid)), ("imei", json!(s.imei))]);
    let extra_body = obj(&[("profile_id", json!(clean_uid)), ("imei", json!(s.imei))]);
    let self_uin = s.login.as_ref().map(|l| l.uin.as_str());
    let fetch_extra = clean_uid != "0" && self_uin != Some(clean_uid);
    let (biz_res, avatar_res, extra_res, online_res) = tokio::join!(
        crate::protocol::business::profile::get_biz_account(s, clean_uid),
        s.api_get(registry::social::PROFILE_FULL_AVATAR, Some(&avatar_body)),
        async {
            if fetch_extra {
                Some(
                    s.api_get(registry::social::PROFILE_EXTRA, Some(&extra_body))
                        .await,
                )
            } else {
                None
            }
        },
        async {
            if fetch_extra {
                Some(get_user_online_status(s, clean_uid).await)
            } else {
                None
            }
        }
    );
    match biz_res {
        Ok(biz_profile) => {
            detail.biz_pkg_id = biz_profile.pkg_id;
            if let Some(biz) = biz_profile.biz {
                detail.biz_desc = biz
                    .description
                    .map(|d| d.trim().to_string())
                    .filter(|d| !d.is_empty())
                    .unwrap_or_default();
                detail.biz_cate = biz.category.label_vi().to_string();
                detail.biz_addr = biz.address.trim().to_string();
                detail.biz_website = biz.website.trim().to_string();
                detail.biz_email = biz.email.trim().to_string();
            }
        }
        Err(err) => {
            crate::logger::log_tag(
                "social",
                crate::logger::LogLevel::Warn,
                &format!("get_biz_account failed for {clean_uid}: {err}"),
            );
        }
    }
    if let Ok(ava_dec) = avatar_res {
        if let Some(full_ava) = extract_full_avatar_url(&ava_dec) {
            detail.full_avatar = full_ava;
        }
    }
    if let Some(Ok(extra_dec)) = extra_res {
        detail.feed_photos = extract_profile_extra_photos(&extra_dec);
    }
    if let Some(Ok((is_online, label))) = online_res {
        detail.is_online = is_online;
        detail.last_online_label = label;
    }
    Ok(detail)
}

fn parse_dob_part(part: &str) -> Result<u32> {
    part.parse().map_err(|err| {
        TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProfileDob,
            format!("invalid date of birth component: {err}"),
        )
        .into()
    })
}

pub fn normalize_profile_dob(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('•') {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProfileDob,
            "date of birth must not be empty",
        )
        .into());
    }
    if let Some((d, rest)) = trimmed.split_once('/') {
        if let Some((m, y)) = rest.split_once('/') {
            let day = parse_dob_part(d)?;
            let month = parse_dob_part(m)?;
            let year = parse_dob_part(y)?;
            if (1..=31).contains(&day) && (1..=12).contains(&month) && (1900..=2100).contains(&year)
            {
                return Ok(format!("{year:04}-{month:02}-{day:02}"));
            }
        }
    }
    let parts: Vec<&str> = trimmed.split('-').collect();
    if parts.len() == 3 {
        let year = parse_dob_part(parts[0])?;
        let month = parse_dob_part(parts[1])?;
        let day = parse_dob_part(parts[2])?;
        if (1..=31).contains(&day) && (1..=12).contains(&month) && (1900..=2100).contains(&year) {
            return Ok(format!("{year:04}-{month:02}-{day:02}"));
        }
    }
    Err(TypedCoreError::with_reason(
        CoreErrorCode::InvalidInput,
        CoreErrorReason::InvalidProfileDob,
        "invalid date of birth format (expected YYYY-MM-DD or DD/MM/YYYY)",
    )
    .into())
}

pub async fn update_my_profile(
    s: &Session,
    name: &str,
    gender: i64,
    dob: &str,
    status: Option<&str>,
) -> Result<ActionAck> {
    require_login(s)?;
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ProfileNameEmpty,
            "display name must not be empty",
        )
        .into());
    }
    if gender != 0 && gender != 1 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProfileGender,
            "invalid profile gender",
        )
        .into());
    }
    let iso_dob = normalize_profile_dob(dob)?;
    let profile_json = serde_json::to_string(&json!({
        "name": clean_name,
        "dob": iso_dob,
        "gender": gender,
    }))?;
    let mut pairs = vec![("profile", json!(profile_json)), ("language", json!("vi"))];
    if let Some(self_uin) = s.login.as_ref().map(|l| l.uin.as_str()) {
        if let Ok(biz_profile) =
            crate::protocol::business::profile::get_biz_account(s, self_uin).await
        {
            if let Some(biz) = biz_profile.biz {
                let biz_json = serde_json::to_string(&json!({
                    "desc": biz.description,
                    "cate": biz.category.wire_code(),
                    "addr": biz.address,
                    "website": biz.website,
                    "email": biz.email,
                }))?;
                pairs.push(("biz", json!(biz_json)));
            }
        }
    }
    let body = obj(&pairs);
    let dec = s
        .api_post(registry::social::PROFILE_UPDATE, Some(&body))
        .await?;
    let ack = ActionAck::from_wire(&dec);
    if ack.error_code.unwrap_or(0) != 0 {
        return Ok(ack);
    }
    if let Some(bio) = status {
        let status_body = obj(&[("status", json!(bio.trim()))]);
        let bio_dec = s
            .api_post(registry::social::PROFILE_STATUS, Some(&status_body))
            .await?;
        let bio_ack = ActionAck::from_wire(&bio_dec);
        if bio_ack.error_code.unwrap_or(0) != 0 {
            return Ok(bio_ack);
        }
    }
    Ok(ack)
}

pub fn extract_biz_account_desc(dec: &Value) -> Option<String> {
    let data = dec.get("data").unwrap_or(dec);
    data.get("biz")
        .and_then(|b| b.get("desc"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_user_profile_detail_extracts_changed_profiles_fields() {
        let payload = json!({
            "error_code": 0,
            "data": {
                "changed_profiles": {
                    "123456": {
                        "userId": "123456",
                        "displayName": "Trần Ánh",
                        "zaloName": "Trần Ánh",
                        "avatar": "https://s120.avatar.zdn.vn/a.jpg",
                        "cover": "https://cover.zdn.vn/c.jpg",
                        "gender": 1,
                        "sdob": "05/12/2010",
                        "status": "Hello",
                        "phoneNumber": "0901234567",
                        "isFr": 1,
                        "isBlocked": 0
                    }
                }
            }
        });
        let detail = parse_user_profile_detail("123456", &payload).unwrap();
        assert_eq!(detail.display_name, "Trần Ánh");
        assert_eq!(detail.cover, "https://cover.zdn.vn/c.jpg");
        assert_eq!(detail.gender, 1);
        assert_eq!(detail.sdob, "05/12/2010");
        assert!(detail.is_friend);
        assert!(!detail.is_blocked);

        let biz_payload = json!({
            "error_code": 0,
            "data": {
                "biz": { "desc": "SG-VT 0964.362.980" },
                "pkgId": 1
            }
        });
        assert_eq!(
            extract_biz_account_desc(&biz_payload).as_deref(),
            Some("SG-VT 0964.362.980")
        );
    }

    #[test]
    fn parse_friendship_status_response_maps_all_states() {
        for (flags, expected) in [
            ((1, 0, 0), FriendshipStatus::Friend),
            ((0, 0, 1), FriendshipStatus::IncomingPending),
            ((0, 1, 0), FriendshipStatus::OutgoingPending),
            ((0, 0, 0), FriendshipStatus::Stranger),
        ] {
            let r = json!({
                "error_code": 0,
                "data": { "is_friend": flags.0, "is_requested": flags.1, "is_requesting": flags.2 }
            });
            assert_eq!(parse_friendship_status_response(&r), expected);
        }
    }

    #[test]
    fn parse_thread_handles_boolean_is_group_and_string_time() {
        let val = json!({
            "userId": "grp_test",
            "displayName": "Nhom Chem Gio",
            "isGroup": true,
            "lastActionTime": "1729505000000"
        });
        let thread = parse_thread(&val).unwrap();
        assert!(thread.is_group);
        assert_eq!(thread.name, "Nhom Chem Gio");
        assert!(!thread.time.is_empty());
    }

    #[tokio::test]
    async fn friend_endpoints_fail_over_on_404_and_decrypt() {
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
        let status_inner = serde_json::json!({
            "error_code": 0,
            "data": { "is_friend": 1, "is_requesting": 0, "is_requested": 0 }
        });
        let status_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, &status_inner.to_string()).unwrap()
        })
        .to_string();
        let ack_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{}}"#).unwrap()
        })
        .to_string();

        let (bad_friend, bad_fh) = spawn(vec![(404, "missing".into())]);
        let (good_friend, good_fh) = spawn(vec![(200, status_enc), (200, ack_enc)]);

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.friend = bad_friend;
        s.domains
            .service_map_candidates
            .insert("friend".into(), vec![good_friend]);

        let st = check_friendship_status(&s, "u-1").await.unwrap();
        assert_eq!(st, FriendshipStatus::Friend);
        let ack = send_friend_request(&s, "u-1", "hi").await.unwrap();
        assert!(ack.is_ok());

        let _ = bad_fh.join().unwrap();
        let paths = good_fh.join().unwrap();
        assert_eq!(paths.len(), 2);
        assert!(paths[0].starts_with("/api/friend/reqstatus?"));
        assert!(paths[1].starts_with("/api/friend/sendreq?"));
    }

    #[test]
    fn format_last_online_hides_status_when_peer_disables_show_online_status() {
        let now = 1_731_215_500i64;
        for disabled_val in [json!(false), json!(0), json!("0"), json!("false")] {
            let wire: LastOnlineWireData = serde_json::from_value(json!({
                "lastOnline": (now - 10) * 1000,
                "settings": { "show_online_status": disabled_val }
            }))
            .unwrap();
            assert_eq!(
                format_last_online_status(&wire, now),
                (false, String::new())
            );
        }

        // Empty settings object must fail closed.
        let empty_settings: LastOnlineWireData = serde_json::from_value(json!({
            "lastOnline": (now - 10) * 1000,
            "settings": {}
        }))
        .unwrap();
        assert_eq!(
            format_last_online_status(&empty_settings, now),
            (false, String::new())
        );
    }

    #[test]
    fn format_last_online_returns_online_and_relative_labels_when_visible() {
        let now = 1_731_215_500i64;
        for enabled_val in [json!(true), json!(1), json!("1"), json!("true")] {
            let wire: LastOnlineWireData = serde_json::from_value(json!({
                "lastOnline": (now - 60) * 1000,
                "settings": { "show_online_status": enabled_val }
            }))
            .unwrap();
            assert_eq!(
                format_last_online_status(&wire, now),
                (true, "Vừa mới truy cập".to_string())
            );
        }

        let mins_ago: LastOnlineWireData = serde_json::from_value(json!({
            "lastOnline": (now - 15 * 60) * 1000,
            "settings": { "show_online_status": true }
        }))
        .unwrap();
        assert_eq!(
            format_last_online_status(&mins_ago, now),
            (false, "Truy cập 15 phút trước".to_string())
        );

        let missing_ts: LastOnlineWireData = serde_json::from_value(json!({
            "lastOnline": 0,
            "settings": { "show_online_status": true }
        }))
        .unwrap();
        assert_eq!(
            format_last_online_status(&missing_ts, now),
            (false, String::new())
        );
    }

    #[test]
    fn extract_full_avatar_url_reads_primary_and_backup_fields() {
        let primary = json!({
            "data": {
                "full_avatar": " https://f10-zpg-r.zdn.vn/full.jpg ",
                "bk_full_avatar": "https://f10-zpg-r.zdn.vn/bk.jpg"
            }
        });
        assert_eq!(
            extract_full_avatar_url(&primary).as_deref(),
            Some("https://f10-zpg-r.zdn.vn/full.jpg")
        );

        let fallback = json!({
            "data": {
                "full_avatar": "  ",
                "bk_full_avatar": "https://f10-zpg-r.zdn.vn/bk.jpg"
            }
        });
        assert_eq!(
            extract_full_avatar_url(&fallback).as_deref(),
            Some("https://f10-zpg-r.zdn.vn/bk.jpg")
        );
    }

    #[test]
    fn extract_profile_extra_photos_handles_strings_and_double_encoded_data() {
        let wrapped = json!({
            "error_code": 0,
            "data": "{\"photos\":[\"https://f10-zpg-r.zdn.vn/a.jpg\",\" \",\"https://f10-zpg-r.zdn.vn/b.jpg\"],\"groupIds\":[\"123\"]}"
        });
        assert_eq!(
            extract_profile_extra_photos(&wrapped),
            vec![
                "https://f10-zpg-r.zdn.vn/a.jpg".to_string(),
                "https://f10-zpg-r.zdn.vn/b.jpg".to_string(),
            ]
        );
    }

    #[test]
    fn normalize_profile_dob_accepts_dd_mm_yyyy_and_iso() {
        assert_eq!(normalize_profile_dob("05/12/2000").unwrap(), "2000-12-05");
        assert_eq!(normalize_profile_dob("2000-12-05").unwrap(), "2000-12-05");
        assert!(normalize_profile_dob("••/••/••••").is_err());
        assert!(normalize_profile_dob("99/99/2000").is_err());
    }
}
