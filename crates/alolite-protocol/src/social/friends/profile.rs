//! User profile detail parsing, enrichment, and self-profile updates.

use anyhow::Result;
use serde_json::{json, Value};

use super::list::get_user_online_status;
use super::types::UserProfileDetail;
use crate::registry;
use crate::session::Session;
use crate::wire::{obj, require_login, val_i64, ActionAck};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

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
    let raw_data = crate::wire::unwrap_data(dec);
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
    let env = crate::wire::ErrorEnvelopeWireData::parse(&dec);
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
        crate::business::profile::get_biz_account(s, clean_uid),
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
            alolite_common::logger::log_tag(
                "social",
                alolite_common::logger::LogLevel::Warn,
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
        if let Ok(biz_profile) = crate::business::profile::get_biz_account(s, self_uin).await {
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
