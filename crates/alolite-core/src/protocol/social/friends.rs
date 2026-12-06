use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::groups::{get_groups, resolve_thread_names};
use crate::clock::{message_time, unix_now};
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
        .map_err(|e| e.context("không tải được danh sách bạn bè"))?;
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
        .map_err(|e| e.context("không tải được danh sách lời mời kết bạn"))?;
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
        anyhow::bail!("Số điện thoại không hợp lệ (cần ít nhất 9 chữ số)");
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
            anyhow::bail!(
                "Số điện thoại chưa đăng ký Zalo hoặc người dùng đã chặn tìm kiếm qua SĐT (mã 216)"
            );
        }
        let err_msg = match env.message() {
            "" => "Không tìm thấy tài khoản",
            msg => msg,
        };
        anyhow::bail!("{err_msg} (mã {code})");
    }

    let wire = PhoneProfileWireData::from_value(dec.get("data").unwrap_or(&dec));
    let Some(uid) = wire.uid() else {
        anyhow::bail!("Không tìm thấy tài khoản Zalo ứng với số điện thoại này");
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
