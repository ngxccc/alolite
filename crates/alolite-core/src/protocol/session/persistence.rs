use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};

use anyhow::Result;
use reqwest::cookie::Jar;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::domains::{default_lp_chat, default_lp_control, default_ws, Domains};
use super::{build_http_client, Session, ZALO_UA};
use crate::protocol::messaging::attachments::FileDoneRegistry;

#[derive(Clone, Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct LoginInfo {
    #[zeroize(skip)]
    pub uin: String,
    /// `zpw_enk` — base64 AES-256 key for parameter encryption.
    pub zpw_enk: String,
    /// `zpw_sek` — session authentication cookie token.
    pub zpw_sek: String,
    #[zeroize(skip)]
    pub display_name: String,
    #[zeroize(skip)]
    pub send2me_id: String,
    #[serde(default)]
    #[zeroize(skip)]
    pub avatar: String,
}

impl std::fmt::Debug for LoginInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginInfo")
            .field("uin", &self.uin)
            .field("zpw_enk", &"[REDACTED]")
            .field("zpw_sek", &"[REDACTED]")
            .field("display_name", &self.display_name)
            .field("send2me_id", &self.send2me_id)
            .field("avatar", &self.avatar)
            .finish()
    }
}

/// Retained across logouts so Zalo recognizes subsequent logins on the same computer (`re-notes/specs/auth-and-session.md` §2).
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceIdentity {
    pub imei: String,
    pub computer_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_uids: Vec<String>,
}

impl std::fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceIdentity")
            .field("imei", &"[REDACTED]")
            .field("computer_name", &self.computer_name)
            .field("known_uids", &self.known_uids)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct SavedSession {
    #[zeroize(skip)]
    pub imei: String,
    #[zeroize(skip)]
    pub computer_name: String,
    pub secret_key_b64: Option<String>,
    pub session_key: Option<String>,
    pub zpw_sek: Option<String>,
    pub login: Option<LoginInfo>,
    #[zeroize(skip)]
    pub domains: Domains,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub expired_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion_ik: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion_priv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion_master_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub companion_link_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[zeroize(skip)]
    pub known_uids: Vec<String>,
}

impl std::fmt::Debug for SavedSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedSession")
            .field("imei", &"[REDACTED]")
            .field("computer_name", &self.computer_name)
            .field(
                "secret_key_b64",
                &self.secret_key_b64.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "session_key",
                &self.session_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field("zpw_sek", &self.zpw_sek.as_ref().map(|_| "[REDACTED]"))
            .field("login", &self.login)
            .field("domains", &self.domains)
            .field("expired_at", &self.expired_at)
            .field(
                "companion_ik",
                &self.companion_ik.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "companion_priv",
                &self.companion_priv.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "companion_master_id",
                &self.companion_master_id.as_ref().map(|_| "[REDACTED]"),
            )
            .field("companion_link_id", &self.companion_link_id)
            .field("known_uids", &self.known_uids)
            .finish()
    }
}

pub fn detect_device_name() -> String {
    if let Ok(name) = std::env::var("ZALO_DEVICE_NAME") {
        if !name.trim().is_empty() {
            return name.trim().to_string();
        }
    }
    let host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("HOST"))
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|h| !h.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|h| !h.is_empty())
        });
    host.unwrap_or_else(|| "alolite".to_string())
}

/// Standard `<uuid4>-<md5(ua)>` (69 chars) device identifier.
pub fn official_imei() -> String {
    let hex = crate::param_cipher::random_hex(32);
    let variant = ['8', '9', 'a', 'b'][(hex.as_bytes()[16] as usize) % 4];
    let uuid = format!(
        "{}-{}-4{}-{}{}-{}",
        hex.get(0..8).unwrap_or_default(),
        hex.get(8..12).unwrap_or_default(),
        hex.get(13..16).unwrap_or_default(),
        variant,
        hex.get(17..20).unwrap_or_default(),
        hex.get(20..32).unwrap_or_default()
    );
    format!("{uuid}-{}", crate::crypto::md5_hex(ZALO_UA))
}

impl Session {
    pub fn record_known_uid(&mut self, uin: &str) {
        let trimmed = uin.trim();
        if !trimmed.is_empty() && !self.known_uids.iter().any(|u| u == trimmed) {
            self.known_uids.push(trimmed.to_string());
        }
    }

    pub fn logged_uids_csv(&self) -> String {
        let mut list = self.known_uids.clone();
        if let Some(cur) = self
            .login
            .as_ref()
            .map(|l| l.uin.trim())
            .filter(|u| !u.is_empty())
        {
            if !list.iter().any(|u| u == cur) {
                list.push(cur.to_string());
            }
        }
        list.join(",")
    }

    pub fn save_device_identity(&self, path: impl AsRef<Path>) -> Result<()> {
        let mut known = self.known_uids.clone();
        if let Some(cur) = self
            .login
            .as_ref()
            .map(|l| l.uin.trim())
            .filter(|u| !u.is_empty())
        {
            if !known.iter().any(|u| u == cur) {
                known.push(cur.to_string());
            }
        }
        let ident = DeviceIdentity {
            imei: self.imei.clone(),
            computer_name: self.computer_name.clone(),
            known_uids: known,
        };
        let text = serde_json::to_string_pretty(&ident)?;
        crate::data_dir::write_private_atomic(path.as_ref(), text.as_bytes())?;
        Ok(())
    }

    /// Preserves stable `imei` and `known_uids` across restarts so logouts do not mint a new device IMEI.
    pub fn load_or_init_device_identity(&mut self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(ident) = serde_json::from_str::<DeviceIdentity>(&text) {
                if ident.imei.len() == 69 {
                    self.imei = ident.imei;
                }
                for uid in ident.known_uids {
                    self.record_known_uid(&uid);
                }
                return;
            }
        }
        if let Err(err) = self.save_device_identity(path) {
            crate::logger::log_error("session", &format!("save_device_identity: {err}"));
        }
    }

    fn reset_account_state_inner(&mut self, rebuild_http: bool) {
        self.login.zeroize();
        self.zpw_sek.zeroize();
        self.secret_key.zeroize();
        self.session_key.zeroize();
        self.expired_at = None;
        self.companion_ik.zeroize();
        self.companion_priv.zeroize();
        self.companion_master_id.zeroize();
        self.companion_link_id = None;
        {
            let mut slot = self
                .server_zpw_sek
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            slot.zeroize();
        }
        self.server_zpw_sek = Arc::new(StdMutex::new(None));
        self.ws_outbound = Arc::new(StdMutex::new(None));
        self.file_done = FileDoneRegistry::default();
        self.jar = Arc::new(Jar::default());
        if rebuild_http {
            if let Ok(c) = build_http_client(&self.jar) {
                self.http = c;
            }
        }
    }

    fn reset_account_state(&mut self) -> Result<()> {
        self.reset_account_state_inner(false);
        self.http = build_http_client(&self.jar)?;
        Ok(())
    }

    /// Clears credentials and cookies while retaining stable device identity (`imei`, `known_uids`).
    pub fn logout(&mut self) {
        if let Some(uin) = self.login.as_ref().map(|l| l.uin.clone()) {
            self.record_known_uid(&uin);
        }
        self.reset_account_state_inner(true);
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<()> {
        use base64::Engine;
        let saved = SavedSession {
            imei: self.imei.clone(),
            computer_name: self.computer_name.clone(),
            secret_key_b64: self
                .secret_key
                .as_ref()
                .map(|k| base64::engine::general_purpose::STANDARD.encode(k)),
            session_key: self.session_key.clone(),
            zpw_sek: self.zpw_sek.clone(),
            login: self.login.clone(),
            domains: self.domains.clone(),
            expired_at: self.expired_at,
            companion_ik: self
                .companion_ik
                .as_ref()
                .map(|k| base64::engine::general_purpose::STANDARD.encode(k)),
            companion_priv: self
                .companion_priv
                .as_ref()
                .map(|k| base64::engine::general_purpose::STANDARD.encode(k)),
            companion_master_id: self.companion_master_id.clone(),
            companion_link_id: self.companion_link_id,
            known_uids: {
                let mut ku = self.known_uids.clone();
                if let Some(cur) = self
                    .login
                    .as_ref()
                    .map(|l| l.uin.trim())
                    .filter(|u| !u.is_empty())
                {
                    if !ku.iter().any(|u| u == cur) {
                        ku.push(cur.to_string());
                    }
                }
                ku
            },
        };
        let text = Zeroizing::new(serde_json::to_string_pretty(&saved)?);
        crate::data_dir::write_private_atomic(path.as_ref(), text.as_bytes())?;
        Ok(())
    }

    pub fn load_from_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        use base64::Engine;
        let text = Zeroizing::new(std::fs::read_to_string(path.as_ref())?);
        let mut saved: SavedSession = serde_json::from_str(&text)?;
        self.reset_account_state()?;

        self.imei = if saved.imei.len() == 69 {
            std::mem::take(&mut saved.imei)
        } else {
            official_imei()
        };
        self.computer_name = std::mem::take(&mut saved.computer_name);
        self.domains = std::mem::take(&mut saved.domains);
        if self.domains.chat.contains("-msg-chat.") && self.domains.lp_chat.is_empty() {
            self.domains.lp_chat = self.domains.chat.clone();
        }
        if self.domains.conversation.contains("-ctl-chat.") && self.domains.lp_control.is_empty() {
            self.domains.lp_control = self.domains.conversation.clone();
        }
        self.domains.heal_from_verified();
        if self.domains.lp_chat.is_empty() {
            self.domains.lp_chat = default_lp_chat();
        }
        if self.domains.lp_control.is_empty() {
            self.domains.lp_control = default_lp_control();
        }
        if self.domains.ws.is_empty() {
            self.domains.ws = default_ws();
        }
        self.session_key = saved.session_key.take();
        self.expired_at = saved.expired_at;
        let sek = saved
            .zpw_sek
            .take()
            .filter(|s| !s.is_empty())
            .or_else(|| saved.login.as_ref().map(|l| l.zpw_sek.clone()))
            .filter(|s| !s.is_empty());

        if let Some(mut b64) = saved.secret_key_b64.take() {
            if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                self.secret_key = Some(raw);
            }
            b64.zeroize();
        }

        for uid in std::mem::take(&mut saved.known_uids) {
            self.record_known_uid(&uid);
        }
        if let Some(li) = &saved.login {
            self.record_known_uid(&li.uin);
        }
        self.login = saved.login.take();

        if let Some(s) = sek {
            self.set_zpw_sek(s);
        } else {
            self.reset_account_state_inner(false);
            anyhow::bail!("session.json thiếu mã xác thực zpw_sek");
        }
        self.companion_ik = saved.companion_ik.take().and_then(|mut b64| {
            let decoded = base64::engine::general_purpose::STANDARD.decode(&b64).ok();
            b64.zeroize();
            decoded
        });
        self.companion_priv = saved.companion_priv.take().and_then(|mut b64| {
            let decoded = base64::engine::general_purpose::STANDARD.decode(&b64).ok();
            b64.zeroize();
            decoded
        });
        self.companion_master_id = saved.companion_master_id.take();
        self.companion_link_id = saved.companion_link_id;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_device_name_resolves_non_empty_hostname() {
        let dev = detect_device_name();
        assert!(!dev.is_empty());
        assert_ne!(dev, "DESKTOP");
    }

    #[test]
    fn session_atomic_save_preserves_saved_format_and_restores_fixture() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "alolite-session-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("session.json");
        let mut source = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        source.computer_name = "fixture-device".into();
        source.secret_key = Some(vec![7; 32]);
        source.session_key = Some("fixture-session-key".into());
        source.zpw_sek = Some("fixture-auth-token".into());
        source.save_to_file(path.to_str().unwrap()).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let saved: SavedSession = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved.computer_name, "fixture-device");
        assert_eq!(saved.session_key.as_deref(), Some("fixture-session-key"));
        let mut restored = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        restored.load_from_file(path.to_str().unwrap()).unwrap();
        assert_eq!(restored.computer_name, source.computer_name);
        assert_eq!(restored.secret_key, source.secret_key);
        assert_eq!(restored.session_key, source.session_key);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn loading_a_legacy_session_heals_every_verified_domain() {
        let fixture = serde_json::json!({
            "imei": "",
            "computer_name": "DESKTOP-TEST",
            "secret_key_b64": null,
            "session_key": null,
            "zpw_sek": "fixture-sek",
            "login": null,
            "domains": {
                "auth": crate::endpoints::AUTH,
                "wpa_chat": crate::endpoints::WPA_CHAT,
                "chat": "https://p4-msg-chat.zaloapp.com",
                "conversation": "https://p4-ctl-chat.zaloapp.com",
                "lp_chat": "https://p9-msg-chat.zaloapp.com",
                "lp_control": "https://p9-ctl-chat.zaloapp.com",
                "friend": "https://tt-friend-wpa.zaloapp.com",
                "convers_api": "https://tt-convers-wpa.zaloapp.com",
                "profile": "https://tt-profile-wpa.zaloapp.com",
                "group": "https://tt-group-wpa.zaloapp.com",
                "file": "https://tt-files-wpa.zaloapp.com",
                "cloud_msg": "https://tt-group-cm.api.zaloapp.com",
                "voice_call": "https://voicecall-wpa.zaloapp.com",
                "sticker": "https://tt-sticker-wpa.zaloapp.com",
                "ws": ["wss://ws9-msg.chat.zalo.me"],
            },
        });
        let path = std::env::temp_dir().join(format!("alolite-legacy-{}.json", std::process::id()));
        std::fs::write(&path, fixture.to_string()).unwrap();

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let loaded = s.load_from_file(path.to_str().unwrap());
        drop(std::fs::remove_file(&path));
        loaded.unwrap();

        for (key, actual) in [
            ("friend", &s.domains.friend),
            ("profile", &s.domains.profile),
            ("group", &s.domains.group),
            ("file", &s.domains.file),
            ("voice_call", &s.domains.voice_call),
            ("sticker", &s.domains.sticker),
            ("chat", &s.domains.chat),
            ("conversation", &s.domains.conversation),
            ("conversation", &s.domains.convers_api),
        ] {
            assert_eq!(
                actual.as_str(),
                crate::endpoints::service(key).unwrap(),
                "endpoint {key} was not healed on load"
            );
        }
        assert_eq!(s.domains.lp_chat, "https://p9-msg-chat.zaloapp.com");
        assert_eq!(s.domains.lp_control, "https://p9-ctl-chat.zaloapp.com");
        assert_eq!(s.domains.cloud_msg, "https://tt-group-cm.api.zaloapp.com");
        assert_eq!(s.domains.ws, vec!["wss://ws9-msg.chat.zalo.me"]);
        assert_eq!(s.zpw_sek.as_deref(), Some("fixture-sek"));
    }

    #[test]
    fn device_identity_and_logged_uids_survive_logout_and_restart() {
        let root = std::env::temp_dir().join(format!(
            "alolite_dev_id_test_{}",
            crate::param_cipher::random_hex(8)
        ));
        std::fs::create_dir_all(&root).unwrap();
        let dev_file = root.join("device.json");
        let dev_str = dev_file.to_str().unwrap();

        let mut s1 = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s1.load_or_init_device_identity(dev_str);
        let stable_imei = s1.imei.clone();
        s1.login = Some(LoginInfo {
            uin: "46784157848677799".into(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
            display_name: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        s1.logout();
        assert_eq!(s1.imei, stable_imei);
        assert_eq!(s1.logged_uids_csv(), "46784157848677799");
        s1.save_device_identity(dev_str).unwrap();

        let mut s2 = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        assert_ne!(s2.imei, stable_imei);
        s2.load_or_init_device_identity(dev_str);
        assert_eq!(s2.imei, stable_imei);
        assert_eq!(s2.logged_uids_csv(), "46784157848677799");

        drop(std::fs::remove_dir_all(&root));
    }

    #[test]
    fn load_from_file_resets_cookie_jar_keys_and_shared_handles_across_accounts() {
        use reqwest::cookie::CookieStore;

        let dir = tempfile::tempdir().unwrap();
        let paths = crate::common::data_dir::AppPaths::new(dir.path());

        let mut s = Session::new(paths.clone(), false, false).unwrap();
        s.login = Some(LoginInfo {
            uin: "111".into(),
            display_name: "Acc A".into(),
            zpw_sek: "sek_a".into(),
            zpw_enk: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        s.secret_key = Some(vec![1u8; 32]);
        s.set_zpw_sek("sek_a".into());
        let chat_url = reqwest::Url::parse("https://tt-chat-wpa.zaloapp.com").unwrap();
        s.jar.add_cookie_str("zpsid=acc_a_sid; Path=/", &chat_url);
        let old_snap = s.clone();

        let mut acc_b_no_key = Session::new(paths.clone(), false, false).unwrap();
        acc_b_no_key.login = Some(LoginInfo {
            uin: "222".into(),
            display_name: "Acc B".into(),
            zpw_sek: "sek_b_nokey".into(),
            zpw_enk: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        acc_b_no_key.zpw_sek = Some("sek_b_nokey".into());
        let path_b_nokey = dir.path().join("acc_b_nokey.json");
        acc_b_no_key.save_to_file(&path_b_nokey).unwrap();

        s.load_from_file(&path_b_nokey).unwrap();
        assert_eq!(s.secret_key, None);
        let hdr = s
            .jar
            .cookies(&chat_url)
            .and_then(|v| v.to_str().ok().map(str::to_string))
            .unwrap_or_default();
        assert!(hdr.contains("zpw_sek=sek_b_nokey"));
        assert!(!hdr.contains("acc_a_sid"));
        assert!(!hdr.contains("sek_a"));

        old_snap.stash_server_zpw_sek("leaked_from_a".into());
        assert_eq!(s.take_server_zpw_sek(), None);

        let mut acc_b = Session::new(paths, false, false).unwrap();
        acc_b.login = Some(LoginInfo {
            uin: "222".into(),
            display_name: "Acc B".into(),
            zpw_sek: "sek_b".into(),
            zpw_enk: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        acc_b.secret_key = Some(vec![2u8; 32]);
        acc_b.zpw_sek = Some("sek_b".into());
        let path_b = dir.path().join("acc_b.json");
        acc_b.save_to_file(&path_b).unwrap();

        s.load_from_file(&path_b).unwrap();
        assert_eq!(s.secret_key, Some(vec![2u8; 32]));
        let hdr2 = s
            .jar
            .cookies(&chat_url)
            .and_then(|v| v.to_str().ok().map(str::to_string))
            .unwrap_or_default();
        assert!(hdr2.contains("zpw_sek=sek_b"));
        assert!(!hdr2.contains("acc_a_sid"));
        assert!(!hdr2.contains("sek_b_nokey"));
    }
}
