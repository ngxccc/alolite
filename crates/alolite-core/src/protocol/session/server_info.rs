//! Server configuration application, credential expiration tracking, and profile synchronization.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::domains;
use super::status::SessionStatus;
use super::Session;
use crate::protocol::wire::WireData;

/// Response envelope of `/api/social/profile/me-v2` (cmd `11139`) when probing session validity.
///
/// # Wire Response Example
/// ```json
/// { "error_code": 0, "error_message": "Successful", "data": { "profile": { "userId": "1234567890" } } }
/// ```
///
/// # Core Transformation
/// `error_code` is mapped to [`SessionStatus`] via `SessionStatus::from_error_code`; a missing
/// `error_code` means the endpoint was unreachable.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionProbeWireData {
    #[serde(rename = "error_code")]
    pub error_code: Option<Value>,
}

impl SessionProbeWireData {
    /// Numeric error code, ignoring non-numeric forms (mirrors `Value::as_i64`).
    pub fn error_code(&self) -> Option<i64> {
        self.error_code.as_ref().and_then(Value::as_i64)
    }
}

/// The `profile` object of `/api/social/profile/me-v2` (cmd `11139`).
///
/// # Wire Response Example
/// ```json
/// { "userId": "1234567890", "displayName": "Ngọc Trần", "avatar": "https://s120-ava-talk.zadn.vn/a.jpg" }
/// ```
///
/// # Core Transformation
/// Supplies the authenticated user's numeric id and display name used to refresh [`super::LoginInfo`].
/// Key priority mirrors the shipped client: `userId` > `uid`, `displayName` > `zaloName`, `avatar` > `avt`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileMeWireData {
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name: Option<Value>,
    #[serde(rename = "zaloName")]
    pub zalo_name: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
}

impl ProfileMeWireData {
    /// Numeric `userId` (`userId` then `uid`), accepting string or numeric wire forms.
    pub fn uid(&self) -> Option<String> {
        [&self.user_id, &self.uid]
            .into_iter()
            .find_map(|v| match v.as_ref()? {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
    }

    /// Display name (`displayName` then `zaloName`); empty string when absent.
    pub fn display_name(&self) -> String {
        [&self.display_name, &self.zalo_name]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    }

    /// Avatar URL (`avatar` then `avt`); empty string when absent.
    pub fn avatar(&self) -> String {
        [&self.avatar_url, &self.avt]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    }
}

/// `setttings` object carrying the auth and trusted-device configuration (note upstream typo `setttings`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerAuthenSettingsWireData {
    #[serde(rename = "authen")]
    pub authen: Option<ServerAuthenWireData>,
}

/// `authen` block inside `setttings`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerAuthenWireData {
    #[serde(rename = "trusted_device")]
    pub trusted_device: Option<ServerTrustedDeviceWireData>,
}

/// `trusted_device` block carrying QR format settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerTrustedDeviceWireData {
    #[serde(rename = "qr_format_trust_device")]
    pub qr_format_trust_device: Option<Value>,
}

/// Payload of `getServerInfo` / `getLoginInfo` carrying the endpoint table and auth settings.
///
/// # Wire Response Example
/// ```json
/// {
///   "zpw_chts_new": ["https://p4-msg-chat.zaloapp.com"],
///   "zpw_ctrs_new": ["https://p4-ctl-chat.zaloapp.com"],
///   "zpw_ws": ["wss://ws1-msg.chat.zalo.me"],
///   "zpw_service_map_v3": { "chat": ["https://tt-chat3-wpa.api.zaloapp.com"] },
///   "setttings": { "authen": { "trusted_device": { "qr_format_trust_device": 1 } } }
/// }
/// ```
///
/// # Core Transformation
/// Re-applies the long-polling, WebSocket, and service-map endpoints onto [`super::Domains`], and
/// toggles [`Session::qr_format_trust_device`]. Fields stay `Value` so a single malformed entry
/// cannot drop the rest of the table.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerInfoWireData {
    #[serde(rename = "zpw_chts_new")]
    pub zpw_chts_new: Option<Value>,
    #[serde(rename = "zpw_ctrs_new")]
    pub zpw_ctrs_new: Option<Value>,
    #[serde(rename = "zpw_ws")]
    pub zpw_ws: Option<Value>,
    #[serde(rename = "zpw_service_map_v3")]
    pub zpw_service_map_v3: Option<Value>,
    #[serde(rename = "zpw_service_map_new")]
    pub zpw_service_map_new: Option<Value>,
    #[serde(rename = "setttings")]
    pub settings: Option<ServerAuthenSettingsWireData>,
}

impl ServerInfoWireData {
    /// WebSocket shard list from `zpw_ws`, stripped of trailing slashes and filtered to ws/wss URLs.
    pub fn ws_endpoints(&self) -> Vec<String> {
        self.zpw_ws
            .as_ref()
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.trim_end_matches('/').to_string())
                    .filter(|s| s.starts_with("wss://") || s.starts_with("ws://"))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The service map, preferring `zpw_service_map_v3` over `zpw_service_map_new`.
    pub fn service_map(&self) -> Option<&Value> {
        self.zpw_service_map_v3
            .as_ref()
            .or(self.zpw_service_map_new.as_ref())
    }

    /// `setttings.authen.trusted_device.qr_format_trust_device` (note the upstream typo `setttings`).
    pub fn trusted_device_qr_format(&self) -> Option<i64> {
        let st = self.settings.as_ref()?;
        let auth = st.authen.as_ref()?;
        let td = auth.trusted_device.as_ref()?;
        td.qr_format_trust_device.as_ref().and_then(Value::as_i64)
    }
}

/// Response envelope of `GET /api/login/getServerInfo`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerInfoResponseWireData {
    #[serde(rename = "error_code")]
    pub error_code: Option<Value>,
    #[serde(rename = "error_message")]
    pub error_message: Option<Value>,
    #[serde(rename = "data")]
    pub data: Option<ServerInfoWireData>,
}

impl ServerInfoResponseWireData {
    /// Numeric error code (`0` for success).
    pub fn code(&self) -> i64 {
        self.error_code
            .as_ref()
            .and_then(Value::as_i64)
            .unwrap_or(0)
    }

    /// Server error message.
    pub fn message(&self) -> &str {
        crate::protocol::wire::opt_text(self.error_message.as_ref())
    }
}

impl Session {
    /// The stored session is already known to be refused by the server (#21).
    pub fn is_expired_marked(&self) -> bool {
        self.expired_at.is_some()
    }

    /// True only when every credential needed by authenticated endpoints is present.
    ///
    /// `logout()` clears `zpw_sek`/`secret_key` while callers may still hold a [`Session`]
    /// snapshot that keeps `login`, so pollers must gate on this instead of `login.is_some()`.
    pub fn has_live_credentials(&self) -> bool {
        self.login.is_some() && self.zpw_sek.is_some() && self.secret_key.is_some()
    }

    /// Record that the server refused these credentials.
    pub fn mark_expired(&mut self) {
        self.expired_at = Some(crate::clock::unix_now());
    }

    /// A fresh login succeeded: the marker must not leak into the new session.
    pub fn clear_expired(&mut self) {
        self.expired_at = None;
    }

    /// Ask the server whether the stored session still works (#21).
    pub async fn session_status(&self) -> SessionStatus {
        if self.login.is_none() || self.zpw_sek.is_none() {
            return SessionStatus::Expired;
        }
        let has_usable_key = self
            .secret_key
            .as_deref()
            .is_some_and(|k| matches!(k.len(), 16 | 32));
        let resp = if has_usable_key {
            let body = serde_json::json!({
                "avatar_size": 160,
                "imei": self.imei,
            });
            self.api_get_with_query(
                crate::protocol::registry::social::PROFILE_ME_V2,
                Some(&body),
                "os=8",
            )
            .await
        } else {
            self.api_get(crate::protocol::registry::social::PROFILE_ME_V2, None)
                .await
        };
        let dec = match resp {
            Ok(r) => r,
            Err(e) => return SessionStatus::from_error(&e),
        };
        let probe: SessionProbeWireData = serde_json::from_value(dec.clone()).unwrap_or_default();
        match probe.error_code() {
            Some(code) => SessionStatus::from_error_code(code),
            None => SessionStatus::Unreachable,
        }
    }

    /// Fetch the authenticated user's own numeric `userId` and `displayName` from `/api/social/profile/me-v2`.
    pub async fn sync_profile_me(&mut self) -> Option<(String, String)> {
        if self.login.is_none() || self.zpw_sek.is_none() {
            return None;
        }
        let body = serde_json::json!({
            "avatar_size": 160,
            "imei": self.imei,
        });
        let dec = self
            .api_get_with_query(
                crate::protocol::registry::social::PROFILE_ME_V2,
                Some(&body),
                "os=8",
            )
            .await
            .ok()?;
        let profile_value = dec
            .get("data")
            .and_then(|d| d.get("profile"))
            .or_else(|| dec.get("profile"))?;
        let profile: ProfileMeWireData =
            serde_json::from_value(profile_value.clone()).unwrap_or_default();
        let uid = profile.uid()?;
        let name = profile.display_name();
        let avatar = profile.avatar();
        if let Some(li) = &mut self.login {
            li.uin = uid.clone();
            if !name.is_empty() {
                li.display_name = name.clone();
            }
            if !avatar.is_empty() {
                li.avatar = avatar;
            }
        }
        Some((uid, name))
    }

    /// Re-apply the endpoint table from a decoded [`ServerInfoWireData`].
    pub fn apply_server_info_wire(&mut self, info: &ServerInfoWireData) {
        if let Some(host) = info.zpw_chts_new.as_ref().and_then(domains::first_url) {
            self.domains.lp_chat = host;
        }
        if let Some(host) = info.zpw_ctrs_new.as_ref().and_then(domains::first_url) {
            self.domains.lp_control = host;
        }
        let ws_list = info.ws_endpoints();
        if !ws_list.is_empty() {
            self.domains.ws = ws_list;
        }
        if let Some(map) = info.service_map() {
            self.domains.apply_service_map(map);
        }
        if let Some(flag) = info.trusted_device_qr_format() {
            self.qr_format_trust_device = flag == 1;
        }
    }

    /// Re-apply the endpoint table from a `getServerInfo` / `getLoginInfo` payload.
    pub fn apply_server_info(&mut self, data: &Value) {
        let info = ServerInfoWireData::from_value(data);
        self.apply_server_info_wire(&info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_me_wire_data_parses_avatar_and_falls_back_to_avt() {
        let primary = serde_json::json!({
            "userId": "1000001",
            "displayName": "Ngoc",
            "avatar": "https://s160-26-ava-talk.zadn.vn/sample.jpg",
            "avt": "https://s160-26-ava-talk.zadn.vn/fallback.jpg"
        });
        let p1: ProfileMeWireData = serde_json::from_value(primary).unwrap();
        assert_eq!(p1.uid().as_deref(), Some("1000001"));
        assert_eq!(p1.display_name(), "Ngoc");
        assert_eq!(p1.avatar(), "https://s160-26-ava-talk.zadn.vn/sample.jpg");

        let fallback = serde_json::json!({
            "uid": 1000002,
            "zaloName": "Zalo User",
            "avt": "https://s160-26-ava-talk.zadn.vn/fallback.jpg"
        });
        let p2: ProfileMeWireData = serde_json::from_value(fallback).unwrap();
        assert_eq!(p2.uid().as_deref(), Some("1000002"));
        assert_eq!(p2.display_name(), "Zalo User");
        assert_eq!(p2.avatar(), "https://s160-26-ava-talk.zadn.vn/fallback.jpg");
    }

    #[tokio::test]
    async fn session_status_and_sync_profile_me_fail_over_and_send_os8() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let spawn_seq = |responses: Vec<(u16, String)>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let h = std::thread::spawn(move || {
                let mut targets = Vec::new();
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
                    targets.push(target);
                    let reason = if status == 404 { "Not Found" } else { "OK" };
                    write!(
                        stream,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
                targets
            });
            (host, h)
        };

        let key = b"1234567890123456".to_vec();
        let inner = serde_json::json!({
            "error_code": 0,
            "data": { "profile": { "userId": "777", "displayName": "Test User" } }
        });
        let enc_resp = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, &inner.to_string()).unwrap()
        })
        .to_string();

        let (bad_host, bad_h) = spawn_seq(vec![(404, "missing".into())]);
        let (good_host, good_h) = spawn_seq(vec![(200, enc_resp.clone()), (200, enc_resp)]);

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
            false,
        )
        .unwrap();
        s.login = Some(super::super::LoginInfo::default());
        s.set_zpw_sek("sek-test".into());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.profile = bad_host;
        s.domains
            .service_map_candidates
            .insert("profile".into(), vec![good_host]);

        assert_eq!(s.session_status().await, SessionStatus::Valid);
        let me = s.sync_profile_me().await.unwrap();
        assert_eq!(me, ("777".into(), "Test User".into()));

        let _ = bad_h.join().unwrap();
        let targets = good_h.join().unwrap();
        assert_eq!(targets.len(), 2);
        for t in targets {
            assert!(t.starts_with("/api/social/profile/me-v2?"));
            assert!(t.contains("&os=8"));
        }
    }
}
