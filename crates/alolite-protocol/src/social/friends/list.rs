//! Friend list, friendship status, and last-online presence helpers and RPCs.

use anyhow::Result;
use serde_json::{json, Value};

use super::super::groups::{get_groups, resolve_thread_names};
use super::types::{
    FriendReqStatusWireData, FriendWireData, FriendshipStatus, LastOnlineWireData,
    PhoneProfileWireData, UserProfilePrivacySettings,
};
use crate::messaging::threads::{merge_thread_into, Thread};
use crate::registry;
use crate::session::Session;
use crate::wire::{is_group_flag, obj, require_login, unwrap_data, val_i64, WireData};
use alolite_common::clock::{message_time, unix_now};

/// Ordered alias lookup over optional wire fields, mirroring [`crate::wire::pick_str`] semantics.
fn pick_alias(fields: &[&Option<Value>]) -> Option<String> {
    fields
        .iter()
        .find_map(|field| crate::wire::field_str(field.as_ref()))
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
    if crate::wire::ErrorEnvelopeWireData::parse(&dec).code() != 0 {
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
