use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::status::{SessionError, SessionStatus};
use super::Session;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::registry;
use crate::protocol::wire::{self, ErrorEnvelopeWireData, WireData};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct AccountPrivacySettings {
    pub show_online_status: Option<bool>,
    pub show_seen_status: Option<bool>,
    /// `0` = hidden, `1` = full date (DMY), `2` = day and month only.
    pub show_birthday: Option<u8>,
    pub allow_stranger_message: Option<bool>,
    /// `2` (or `0`) = friends only, `3` (or `1`) = friends and contacted strangers, `4` = everyone.
    pub allow_stranger_call: Option<u8>,
    pub allow_search_by_phone: Option<bool>,
    pub friend_src_qr: Option<bool>,
    pub friend_src_group: Option<bool>,
    pub friend_src_card: Option<bool>,
    pub archived_chat_status: Option<bool>,
    pub display_on_recommend_friend: Option<bool>,
    pub show_stranger_msg_directly: Option<bool>,
    pub quick_message_status: Option<bool>,
    pub two_factor_enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct AccountPrivacyPatch {
    pub show_online_status: Option<bool>,
    pub show_seen_status: Option<bool>,
    pub show_birthday: Option<u8>,
    pub allow_stranger_message: Option<bool>,
    pub allow_stranger_call: Option<u8>,
    pub allow_search_by_phone: Option<bool>,
    pub friend_src_qr: Option<bool>,
    pub friend_src_group: Option<bool>,
    pub friend_src_card: Option<bool>,
    pub archived_chat_status: Option<bool>,
    pub display_on_recommend_friend: Option<bool>,
    pub show_stranger_msg_directly: Option<bool>,
    pub quick_message_status: Option<bool>,
}

impl AccountPrivacyPatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.show_online_status.is_none()
            && self.show_seen_status.is_none()
            && self.show_birthday.is_none()
            && self.allow_stranger_message.is_none()
            && self.allow_stranger_call.is_none()
            && self.allow_search_by_phone.is_none()
            && self.friend_src_qr.is_none()
            && self.friend_src_group.is_none()
            && self.friend_src_card.is_none()
            && self.archived_chat_status.is_none()
            && self.display_on_recommend_friend.is_none()
            && self.show_stranger_msg_directly.is_none()
            && self.quick_message_status.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TwoFactorUpdateOutcome {
    Completed {
        enabled: bool,
    },
    OtpRequired {
        target_enabled: bool,
        message: Option<String>,
        masked_target: Option<String>,
        expires_in_sec: Option<u32>,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct AccountSettingsContainerWireData {
    #[serde(rename = "privacy_settings")]
    privacy_settings: Option<Value>,
    #[serde(rename = "setting")]
    setting: Option<Value>,
    #[serde(rename = "settings")]
    settings: Option<Value>,
    #[serde(rename = "setting_2fa")]
    setting_2fa: Option<Value>,
    #[serde(rename = "setting2FA")]
    setting_2fa_camel: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PrivacyFieldsWireData {
    #[serde(rename = "show_online_status", alias = "showOnlineStatus")]
    show_online_status: Option<Value>,
    #[serde(
        rename = "display_seen_status",
        alias = "show_seen_status",
        alias = "showSeenStatus"
    )]
    display_seen_status: Option<Value>,
    #[serde(
        rename = "view_birthday",
        alias = "show_birthday",
        alias = "showBirthday"
    )]
    view_birthday: Option<Value>,
    #[serde(
        rename = "receive_message",
        alias = "receive_message_stranger",
        alias = "allow_message_stranger",
        alias = "receiveMessageStranger"
    )]
    receive_message_stranger: Option<Value>,
    #[serde(
        rename = "receive_call_stranger",
        alias = "allow_call_stranger",
        alias = "accept_stranger_call",
        alias = "receiveCallStranger"
    )]
    receive_call_stranger: Option<Value>,
    #[serde(
        rename = "add_friend_via_phone",
        alias = "search_by_phone",
        alias = "allow_search_by_phone"
    )]
    add_friend_via_phone: Option<Value>,
    #[serde(rename = "add_friend_via_qr", alias = "friend_src_qr")]
    add_friend_via_qr: Option<Value>,
    #[serde(rename = "add_friend_via_group", alias = "friend_src_group")]
    add_friend_via_group: Option<Value>,
    #[serde(
        rename = "add_friend_via_contact",
        alias = "add_friend_via_card",
        alias = "friend_src_card"
    )]
    add_friend_via_contact: Option<Value>,
    #[serde(rename = "archivedChatStatus", alias = "archived_chat_status")]
    archived_chat_status: Option<Value>,
    #[serde(rename = "display_on_recommend_friend")]
    display_on_recommend_friend: Option<Value>,
    #[serde(rename = "setting_show_stranger_msg_directly")]
    setting_show_stranger_msg_directly: Option<Value>,
    #[serde(rename = "quick_message_status")]
    quick_message_status: Option<Value>,
    #[serde(
        rename = "setting_2FA_status",
        alias = "setting_2fa_status",
        alias = "enable_2fa",
        alias = "enable2FA",
        alias = "two_factor_enabled",
        alias = "is_enable_2fa",
        alias = "status_2fa",
        alias = "enableTwoFactor"
    )]
    enable_2fa: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct TwoFactorResponseWireData {
    #[serde(
        rename = "require_otp",
        alias = "requireOTP",
        alias = "need_otp",
        alias = "needOTP",
        alias = "is_require_otp",
        alias = "submitOTP"
    )]
    require_otp: Option<Value>,
    #[serde(rename = "completed", alias = "done", alias = "updated")]
    completed: Option<Value>,
    #[serde(
        rename = "enable_2fa",
        alias = "enable2FA",
        alias = "is_enable_2fa",
        alias = "status_2fa"
    )]
    enable_2fa: Option<Value>,
    #[serde(rename = "message", alias = "msg", alias = "desc")]
    message: Option<Value>,
    #[serde(
        rename = "masked_phone",
        alias = "phone",
        alias = "target",
        alias = "phone_number"
    )]
    masked_target: Option<Value>,
    #[serde(
        rename = "expired_time",
        alias = "timeout",
        alias = "expires_in",
        alias = "ttl"
    )]
    expires_in: Option<Value>,
    #[serde(rename = "otp_length", alias = "otpLength", alias = "verify_type")]
    otp_hint: Option<Value>,
    #[serde(rename = "token")]
    token: Option<Value>,
}

fn wire_bool(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_i64().map(|v| v != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn wire_u8(value: Option<&Value>, max: u8) -> Option<u8> {
    let n = wire::val_i64(value)?;
    if n < 0 || n > i64::from(max) {
        return None;
    }
    u8::try_from(n).ok()
}

fn wire_u32(value: Option<&Value>) -> Option<u32> {
    let n = wire::val_u64(value)?;
    u32::try_from(n).ok()
}

fn merge_privacy_fields(target: &mut AccountPrivacySettings, wire: &PrivacyFieldsWireData) {
    if let Some(v) = wire_bool(wire.show_online_status.as_ref()) {
        target.show_online_status = Some(v);
    }
    if let Some(v) = wire_bool(wire.display_seen_status.as_ref()) {
        target.show_seen_status = Some(v);
    }
    if let Some(v) = wire_u8(wire.view_birthday.as_ref(), 2) {
        target.show_birthday = Some(v);
    }
    if let Some(v) = wire_bool(wire.receive_message_stranger.as_ref()) {
        target.allow_stranger_message = Some(v);
    }
    if let Some(v) = wire_u8(wire.receive_call_stranger.as_ref(), 4) {
        target.allow_stranger_call = Some(v);
    }
    if let Some(v) = wire_bool(wire.add_friend_via_phone.as_ref()) {
        target.allow_search_by_phone = Some(v);
    }
    if let Some(v) = wire_bool(wire.add_friend_via_qr.as_ref()) {
        target.friend_src_qr = Some(v);
    }
    if let Some(v) = wire_bool(wire.add_friend_via_group.as_ref()) {
        target.friend_src_group = Some(v);
    }
    if let Some(v) = wire_bool(wire.add_friend_via_contact.as_ref()) {
        target.friend_src_card = Some(v);
    }
    if let Some(v) = wire_bool(wire.archived_chat_status.as_ref()) {
        target.archived_chat_status = Some(v);
    }
    if let Some(v) = wire_bool(wire.display_on_recommend_friend.as_ref()) {
        target.display_on_recommend_friend = Some(v);
    }
    if let Some(v) = wire_bool(wire.setting_show_stranger_msg_directly.as_ref()) {
        target.show_stranger_msg_directly = Some(v);
    }
    if let Some(v) = wire_bool(wire.quick_message_status.as_ref()) {
        target.quick_message_status = Some(v);
    }
    if let Some(v) = wire_bool(wire.enable_2fa.as_ref()) {
        target.two_factor_enabled = Some(v);
    }
}

fn check_envelope(resp: &Value, scope: &str) -> Result<()> {
    let env = ErrorEnvelopeWireData::from_value(resp);
    let code = env.code();
    if code == 0 {
        return Ok(());
    }
    let msg = wire::error_text(env.message());
    if matches!(SessionStatus::from_error_code(code), SessionStatus::Expired) {
        return Err(SessionError::new(code, msg).into());
    }
    bail!("{scope} failed (code={code}): {msg}");
}

pub fn parse_account_settings_response(resp: &Value) -> Result<AccountPrivacySettings> {
    check_envelope(resp, "setting/me")?;
    let data = wire::unwrap_data(resp);
    let mut parsed = AccountPrivacySettings::default();

    // Parse top-level fields first, then overlay nested `setting`/`privacy_settings` maps.
    merge_privacy_fields(&mut parsed, &PrivacyFieldsWireData::from_value(data));

    let container = AccountSettingsContainerWireData::from_value(data);
    for nested in [
        container.setting.as_ref(),
        container.settings.as_ref(),
        container.privacy_settings.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if nested.is_object() {
            merge_privacy_fields(&mut parsed, &PrivacyFieldsWireData::from_value(nested));
        }
    }

    for two_fa in [
        container.setting_2fa.as_ref(),
        container.setting_2fa_camel.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(flag) = wire_bool(Some(two_fa)) {
            parsed.two_factor_enabled = Some(flag);
        } else if two_fa.is_object() {
            let wire_2fa = PrivacyFieldsWireData::from_value(two_fa);
            if let Some(flag) = wire_bool(wire_2fa.enable_2fa.as_ref())
                .or_else(|| wire_bool(two_fa.get("status")))
                .or_else(|| wire_bool(two_fa.get("enable")))
            {
                parsed.two_factor_enabled = Some(flag);
            }
        }
    }

    Ok(parsed)
}

pub fn build_setting_update_params(patch: &AccountPrivacyPatch) -> Result<Value> {
    if patch.is_empty() {
        bail!("setting/update requires at least one field");
    }
    let mut map = Map::new();
    let flag = |b: bool| Value::from(i64::from(b));

    if let Some(v) = patch.show_online_status {
        map.insert("show_online_status".into(), flag(v));
    }
    if let Some(v) = patch.show_seen_status {
        map.insert("display_seen_status".into(), flag(v));
    }
    if let Some(v) = patch.show_birthday {
        if v > 2 {
            bail!("invalid view_birthday value: {v}");
        }
        map.insert("view_birthday".into(), Value::from(v));
    }
    if let Some(v) = patch.allow_stranger_message {
        map.insert("receive_message".into(), flag(v));
    }
    if let Some(v) = patch.allow_stranger_call {
        if v > 4 {
            bail!("invalid accept_stranger_call value: {v}");
        }
        map.insert("accept_stranger_call".into(), Value::from(v));
    }
    if let Some(v) = patch.allow_search_by_phone {
        map.insert("add_friend_via_phone".into(), flag(v));
    }
    if let Some(v) = patch.friend_src_qr {
        map.insert("add_friend_via_qr".into(), flag(v));
    }
    if let Some(v) = patch.friend_src_group {
        map.insert("add_friend_via_group".into(), flag(v));
    }
    if let Some(v) = patch.friend_src_card {
        map.insert("add_friend_via_contact".into(), flag(v));
    }
    if let Some(v) = patch.archived_chat_status {
        map.insert("archivedChatStatus".into(), flag(v));
    }
    if let Some(v) = patch.display_on_recommend_friend {
        map.insert("display_on_recommend_friend".into(), flag(v));
    }
    if let Some(v) = patch.show_stranger_msg_directly {
        map.insert("setting_show_stranger_msg_directly".into(), flag(v));
    }
    if let Some(v) = patch.quick_message_status {
        map.insert("quick_message_status".into(), flag(v));
    }

    Ok(Value::Object(map))
}

pub fn build_two_factor_update_params(enabled: bool, otp: Option<&str>) -> Result<Value> {
    // Wire spec (`12066`): `updateType = 1` enables 2FA, `updateType = 2` disables 2FA.
    let update_type: i64 = if enabled { 1 } else { 2 };
    match otp {
        None => Ok(wire::obj(&[
            ("updateType", Value::from(update_type)),
            ("submitOTP", Value::from(0)),
        ])),
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(TypedCoreError::with_reason(
                    CoreErrorCode::InvalidInput,
                    CoreErrorReason::InvalidOtpCode,
                    "OTP code must not be empty",
                )
                .into());
            }
            Ok(wire::obj(&[
                ("updateType", Value::from(update_type)),
                ("submitOTP", Value::from(1)),
                ("otp", Value::from(trimmed)),
            ]))
        }
    }
}

pub fn parse_two_factor_update_response(
    resp: &Value,
    target_enabled: bool,
    submitted_otp: bool,
) -> Result<TwoFactorUpdateOutcome> {
    check_envelope(resp, "update/setting/2FA")?;
    if submitted_otp {
        return Ok(TwoFactorUpdateOutcome::Completed {
            enabled: target_enabled,
        });
    }

    let data = wire::unwrap_data(resp);
    let wire_2fa = TwoFactorResponseWireData::from_value(data);
    let explicit_require_otp = wire_bool(wire_2fa.require_otp.as_ref());
    let explicit_completed = wire_bool(wire_2fa.completed.as_ref()) == Some(true)
        || wire_bool(wire_2fa.enable_2fa.as_ref()) == Some(target_enabled);

    if explicit_require_otp == Some(false) || (explicit_require_otp.is_none() && explicit_completed)
    {
        return Ok(TwoFactorUpdateOutcome::Completed {
            enabled: target_enabled,
        });
    }

    let has_otp_signal = explicit_require_otp == Some(true)
        || wire_2fa.masked_target.is_some()
        || wire_2fa.expires_in.is_some()
        || wire_2fa.otp_hint.is_some()
        || wire_2fa.token.is_some()
        || data.as_object().is_some_and(Map::is_empty)
        || data.is_null();

    if has_otp_signal {
        return Ok(TwoFactorUpdateOutcome::OtpRequired {
            target_enabled,
            message: wire::opt_str(wire_2fa.message.as_ref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            masked_target: wire::field_str(wire_2fa.masked_target.as_ref()),
            expires_in_sec: wire_u32(wire_2fa.expires_in.as_ref()),
        });
    }

    Ok(TwoFactorUpdateOutcome::Completed {
        enabled: target_enabled,
    })
}

impl Session {
    /// Fetches account privacy and 2FA preferences via `/api/setting/me` (`12113`).
    pub async fn fetch_account_settings(&self) -> Result<AccountPrivacySettings> {
        let _ = wire::require_login(self)?;
        let resp = self.api_get(registry::auth::SETTING_ME, None).await?;
        parse_account_settings_response(&resp)
    }

    /// Updates one or more account privacy settings via `/api/setting/update` (`12033`).
    pub async fn update_account_settings(&self, patch: &AccountPrivacyPatch) -> Result<()> {
        let _ = wire::require_login(self)?;
        let params = build_setting_update_params(patch)?;
        let resp = self
            .api_get(registry::auth::SETTING_UPDATE, Some(&params))
            .await?;
        check_envelope(&resp, "setting/update")
    }

    /// Requests (`otp = None`, `submitOTP = 0`) or confirms (`otp = Some(_)`, `submitOTP = 1`)
    /// a 2FA state change via `/api/update/setting/2FA` (`12066`).
    pub async fn update_two_factor_setting(
        &self,
        enabled: bool,
        otp: Option<&str>,
    ) -> Result<TwoFactorUpdateOutcome> {
        let _ = wire::require_login(self)?;
        let params = build_two_factor_update_params(enabled, otp)?;
        let resp = self
            .api_get(registry::auth::UPDATE_2FA, Some(&params))
            .await?;
        parse_two_factor_update_response(&resp, enabled, otp.is_some())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit test assertions")]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parse_account_settings_when_nested_privacy_map_and_2fa_present() {
        let resp = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": {
                "archivedChatStatus": 1,
                "setting_2fa": { "status": 1 },
                "privacy_settings": {
                    "show_online_status": 1,
                    "display_seen_status": "0",
                    "view_birthday": 2,
                    "receive_message_stranger": 0,
                    "receive_call_stranger": "1",
                    "add_friend_via_phone": true,
                    "add_friend_via_qr": 1,
                    "add_friend_via_group": 0,
                    "add_friend_via_contact": 1
                }
            }
        });

        let parsed = parse_account_settings_response(&resp).expect("valid setting/me payload");
        assert_eq!(parsed.show_online_status, Some(true));
        assert_eq!(parsed.show_seen_status, Some(false));
        assert_eq!(parsed.show_birthday, Some(2));
        assert_eq!(parsed.allow_stranger_message, Some(false));
        assert_eq!(parsed.allow_stranger_call, Some(1));
        assert_eq!(parsed.allow_search_by_phone, Some(true));
        assert_eq!(parsed.friend_src_qr, Some(true));
        assert_eq!(parsed.friend_src_group, Some(false));
        assert_eq!(parsed.friend_src_card, Some(true));
        assert_eq!(parsed.archived_chat_status, Some(true));
        assert_eq!(parsed.two_factor_enabled, Some(true));
    }

    #[test]
    fn parse_account_settings_when_live_setting_me_payload_received() {
        let resp = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": {
                "accept_stranger_call": 4,
                "add_friend_via_contact": 0,
                "add_friend_via_group": 0,
                "add_friend_via_phone": 1,
                "add_friend_via_qr": 1,
                "archived_chat_status": 0,
                "display_on_recommend_friend": 0,
                "display_seen_status": 0,
                "quick_message_status": 1,
                "receive_message": 1,
                "setting_2FA_status": 0,
                "setting_show_stranger_msg_directly": 1,
                "show_online_status": false,
                "view_birthday": 0
            }
        });

        let parsed = parse_account_settings_response(&resp).expect("live setting/me payload");
        assert_eq!(parsed.show_online_status, Some(false));
        assert_eq!(parsed.show_seen_status, Some(false));
        assert_eq!(parsed.show_birthday, Some(0));
        assert_eq!(parsed.allow_stranger_message, Some(true));
        assert_eq!(parsed.allow_stranger_call, Some(4));
        assert_eq!(parsed.allow_search_by_phone, Some(true));
        assert_eq!(parsed.friend_src_qr, Some(true));
        assert_eq!(parsed.friend_src_group, Some(false));
        assert_eq!(parsed.friend_src_card, Some(false));
        assert_eq!(parsed.archived_chat_status, Some(false));
        assert_eq!(parsed.display_on_recommend_friend, Some(false));
        assert_eq!(parsed.show_stranger_msg_directly, Some(true));
        assert_eq!(parsed.quick_message_status, Some(true));
        assert_eq!(parsed.two_factor_enabled, Some(false));
    }

    #[test]
    fn parse_account_settings_when_fields_missing_or_malformed() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "archivedChatStatus": "invalid",
                "view_birthday": 99,
                "enable2FA": 0
            }
        });

        let parsed = parse_account_settings_response(&resp).expect("malformed scalars degrade");
        assert_eq!(parsed.archived_chat_status, None);
        assert_eq!(parsed.show_birthday, None);
        assert_eq!(parsed.show_online_status, None);
        assert_eq!(parsed.two_factor_enabled, Some(false));
    }

    #[test]
    fn parse_account_settings_when_session_expired_returns_typed_error() {
        let resp = json!({
            "error_code": 600,
            "error_message": "session expired"
        });
        let err = parse_account_settings_response(&resp).expect_err("600 must fail");
        assert!(err.downcast_ref::<SessionError>().is_some());
    }

    #[test]
    fn build_setting_update_params_when_archived_chat_status_toggled() {
        let patch_on = AccountPrivacyPatch {
            archived_chat_status: Some(true),
            ..Default::default()
        };
        assert_eq!(
            build_setting_update_params(&patch_on).expect("valid patch"),
            json!({ "archivedChatStatus": 1 })
        );

        let patch_off = AccountPrivacyPatch {
            archived_chat_status: Some(false),
            ..Default::default()
        };
        assert_eq!(
            build_setting_update_params(&patch_off).expect("valid patch"),
            json!({ "archivedChatStatus": 0 })
        );
    }

    #[test]
    fn build_setting_update_params_when_multiple_privacy_fields_provided() {
        let patch = AccountPrivacyPatch {
            show_online_status: Some(false),
            show_seen_status: Some(true),
            show_birthday: Some(1),
            allow_stranger_message: Some(false),
            allow_stranger_call: Some(4),
            allow_search_by_phone: Some(true),
            friend_src_qr: Some(false),
            friend_src_group: Some(true),
            friend_src_card: Some(false),
            archived_chat_status: Some(true),
            display_on_recommend_friend: Some(false),
            show_stranger_msg_directly: Some(true),
            quick_message_status: Some(false),
        };
        assert_eq!(
            build_setting_update_params(&patch).expect("valid multi-key patch"),
            json!({
                "show_online_status": 0,
                "display_seen_status": 1,
                "view_birthday": 1,
                "receive_message": 0,
                "accept_stranger_call": 4,
                "add_friend_via_phone": 1,
                "add_friend_via_qr": 0,
                "add_friend_via_group": 1,
                "add_friend_via_contact": 0,
                "archivedChatStatus": 1,
                "display_on_recommend_friend": 0,
                "setting_show_stranger_msg_directly": 1,
                "quick_message_status": 0
            })
        );
    }

    #[test]
    fn build_setting_update_params_when_empty_or_out_of_range_fails() {
        assert!(build_setting_update_params(&AccountPrivacyPatch::default()).is_err());
        assert!(build_setting_update_params(&AccountPrivacyPatch {
            show_birthday: Some(5),
            ..Default::default()
        })
        .is_err());
        assert!(build_setting_update_params(&AccountPrivacyPatch {
            allow_stranger_call: Some(5),
            ..Default::default()
        })
        .is_err());
    }

    #[test]
    fn build_two_factor_update_params_for_request_and_otp_submit() {
        assert_eq!(
            build_two_factor_update_params(true, None).expect("enable step 1"),
            json!({ "updateType": 1, "submitOTP": 0 })
        );
        assert_eq!(
            build_two_factor_update_params(false, None).expect("disable step 1"),
            json!({ "updateType": 2, "submitOTP": 0 })
        );
        assert_eq!(
            build_two_factor_update_params(true, Some(" 123456 ")).expect("enable step 2"),
            json!({ "updateType": 1, "submitOTP": 1, "otp": "123456" })
        );
        assert!(build_two_factor_update_params(false, Some("   ")).is_err());
    }

    #[test]
    fn parse_two_factor_response_when_otp_required() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "require_otp": 1,
                "masked_phone": "***1234",
                "expired_time": 120,
                "message": "OTP sent"
            }
        });
        let outcome =
            parse_two_factor_update_response(&resp, true, false).expect("otp challenge parsed");
        assert_eq!(
            outcome,
            TwoFactorUpdateOutcome::OtpRequired {
                target_enabled: true,
                message: Some("OTP sent".into()),
                masked_target: Some("***1234".into()),
                expires_in_sec: Some(120),
            }
        );
    }

    #[test]
    fn parse_two_factor_response_when_empty_data_on_step_one_requests_otp() {
        let resp = json!({
            "error_code": 0,
            "data": {}
        });
        let outcome =
            parse_two_factor_update_response(&resp, false, false).expect("empty step 1 needs otp");
        assert_eq!(
            outcome,
            TwoFactorUpdateOutcome::OtpRequired {
                target_enabled: false,
                message: None,
                masked_target: None,
                expires_in_sec: None,
            }
        );
    }

    #[test]
    fn parse_two_factor_response_when_completed_immediately_or_after_otp() {
        let immediate = json!({
            "error_code": 0,
            "data": { "require_otp": 0, "enable_2fa": 1 }
        });
        assert_eq!(
            parse_two_factor_update_response(&immediate, true, false)
                .expect("immediate completion"),
            TwoFactorUpdateOutcome::Completed { enabled: true }
        );

        let after_otp = json!({
            "error_code": 0,
            "data": {}
        });
        assert_eq!(
            parse_two_factor_update_response(&after_otp, false, true).expect("otp completion"),
            TwoFactorUpdateOutcome::Completed { enabled: false }
        );
    }

    #[test]
    fn parse_two_factor_response_when_invalid_otp_returns_error() {
        let resp = json!({
            "error_code": 12066,
            "error_message": "Invalid OTP"
        });
        let err =
            parse_two_factor_update_response(&resp, true, true).expect_err("non-zero must fail");
        assert!(err.to_string().contains("Invalid OTP"));
    }
}
