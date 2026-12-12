use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};

use anyhow::{Context, Result};
use reqwest::cookie::Jar;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use alolite_common::keyring_store::{EncryptedBlob, MasterKeyStore};

use super::domains::{default_lp_chat, default_lp_control, default_ws, Domains};
use super::{build_http_client, Session, ZALO_UA};
use crate::messaging::attachments::FileDoneRegistry;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[zeroize(skip)]
    pub encrypted_secrets: Option<EncryptedBlob>,
}

impl fmt::Debug for SavedSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
            .field("login_uin", &self.login.as_ref().map(|l| l.uin.as_str()))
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
            .field("known_uids_len", &self.known_uids.len())
            .field(
                "encrypted_secrets",
                &self.encrypted_secrets.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

fn decode_secret_b64(encoded: Option<String>) -> Option<Vec<u8>> {
    use base64::Engine;
    encoded.and_then(|mut b64| {
        let decoded = base64::engine::general_purpose::STANDARD.decode(&b64).ok();
        b64.zeroize();
        decoded
    })
}

#[derive(Clone, Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct SessionSecretsPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret_key_b64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zpw_sek: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zpw_enk: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    companion_ik: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    companion_priv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    companion_master_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup_dkey: Option<String>,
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
        alolite_common::data_dir::write_private_atomic(path.as_ref(), text.as_bytes())?;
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
            alolite_common::logger::log_error("session", &format!("save_device_identity: {err}"));
        }
    }

    fn reset_account_state_inner(&mut self, rebuild_http: bool) {
        self.login.zeroize();
        self.backup_dkey.zeroize();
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
        self.save_to_file_with_keyring(path, &MasterKeyStore::default())
    }

    pub fn save_to_file_with_keyring(
        &self,
        path: impl AsRef<Path>,
        key_store: &MasterKeyStore,
    ) -> Result<()> {
        use base64::Engine;
        let secrets = SessionSecretsPayload {
            secret_key_b64: self
                .secret_key
                .as_ref()
                .map(|k| base64::engine::general_purpose::STANDARD.encode(k)),
            session_key: self.session_key.clone(),
            zpw_sek: self.zpw_sek.clone().filter(|s| !s.is_empty()).or_else(|| {
                self.login
                    .as_ref()
                    .map(|l| l.zpw_sek.clone())
                    .filter(|s| !s.is_empty())
            }),
            zpw_enk: self
                .login
                .as_ref()
                .map(|l| l.zpw_enk.clone())
                .filter(|v| !v.is_empty()),
            companion_ik: self
                .companion_ik
                .as_ref()
                .map(|k| base64::engine::general_purpose::STANDARD.encode(k)),
            companion_priv: self
                .companion_priv
                .as_ref()
                .map(|k| base64::engine::general_purpose::STANDARD.encode(k)),
            companion_master_id: self.companion_master_id.clone(),
            backup_dkey: self.backup_dkey.clone().filter(|v| !v.is_empty()),
        };
        let secrets_json = Zeroizing::new(serde_json::to_vec(&secrets)?);
        let encrypted_secrets = key_store
            .seal_bytes(&secrets_json)
            .context("failed to encrypt session secrets before saving session.json")?;

        // Keep only non-secret account metadata in `login` so `account_manager` can list
        // saved accounts without writing plaintext `zpw_enk`/`zpw_sek` to `session.json`.
        let sanitized_login = self.login.as_ref().map(|li| LoginInfo {
            uin: li.uin.clone(),
            zpw_enk: String::new(),
            zpw_sek: String::new(),
            display_name: li.display_name.clone(),
            send2me_id: li.send2me_id.clone(),
            avatar: li.avatar.clone(),
        });

        let saved = SavedSession {
            imei: self.imei.clone(),
            computer_name: self.computer_name.clone(),
            secret_key_b64: None,
            session_key: None,
            zpw_sek: None,
            login: sanitized_login,
            domains: self.domains.clone(),
            expired_at: self.expired_at,
            companion_ik: None,
            companion_priv: None,
            companion_master_id: None,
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
            encrypted_secrets: Some(encrypted_secrets),
        };
        let text = Zeroizing::new(serde_json::to_string_pretty(&saved)?);
        alolite_common::data_dir::write_private_atomic(path.as_ref(), text.as_bytes())?;
        Ok(())
    }

    pub fn load_from_file(&mut self, path: impl AsRef<Path>) -> Result<()> {
        self.load_from_file_with_keyring(path, &MasterKeyStore::default())
    }

    pub fn load_from_file_with_keyring(
        &mut self,
        path: impl AsRef<Path>,
        key_store: &MasterKeyStore,
    ) -> Result<()> {
        let text = Zeroizing::new(std::fs::read_to_string(path.as_ref())?);
        let mut saved: SavedSession = serde_json::from_str(&text)?;

        // Decrypt and validate required credentials before mutating `self` so failures stay atomic.
        let is_legacy_plaintext = saved.encrypted_secrets.is_none();
        let mut secrets = if let Some(blob) = saved.encrypted_secrets.take() {
            let plain = key_store
                .open_bytes(&blob)
                .context("failed to decrypt session secrets from session.json")?;
            serde_json::from_slice::<SessionSecretsPayload>(&plain)
                .context("failed to parse decrypted session secrets payload")?
        } else {
            SessionSecretsPayload {
                secret_key_b64: saved.secret_key_b64.take(),
                session_key: saved.session_key.take(),
                zpw_sek: saved.zpw_sek.take(),
                zpw_enk: saved
                    .login
                    .as_ref()
                    .map(|l| l.zpw_enk.clone())
                    .filter(|v| !v.is_empty()),
                companion_ik: saved.companion_ik.take(),
                companion_priv: saved.companion_priv.take(),
                companion_master_id: saved.companion_master_id.take(),
                backup_dkey: None,
            }
        };

        let sek = secrets
            .zpw_sek
            .take()
            .filter(|s| !s.is_empty())
            .or_else(|| saved.login.as_ref().map(|l| l.zpw_sek.clone()))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                TypedCoreError::with_reason(
                    CoreErrorCode::NotLoggedIn,
                    CoreErrorReason::SessionMissingCredentials,
                    "session.json missing zpw_sek credential",
                )
            })?;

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
        self.session_key = secrets.session_key.take();
        self.expired_at = saved.expired_at;
        self.secret_key = decode_secret_b64(secrets.secret_key_b64.take());

        for uid in std::mem::take(&mut saved.known_uids) {
            self.record_known_uid(&uid);
        }
        if let Some(li) = &saved.login {
            self.record_known_uid(&li.uin);
        }
        self.login = saved.login.take();
        if let (Some(li), Some(enk)) = (&mut self.login, secrets.zpw_enk.take()) {
            if li.zpw_enk.is_empty() {
                li.zpw_enk = enk;
            }
        }
        self.set_zpw_sek(sek);

        self.companion_ik = decode_secret_b64(secrets.companion_ik.take());
        self.companion_priv = decode_secret_b64(secrets.companion_priv.take());
        self.companion_master_id = secrets.companion_master_id.take();
        self.backup_dkey = secrets.backup_dkey.take().filter(|v| !v.is_empty());
        self.companion_link_id = saved.companion_link_id;

        if is_legacy_plaintext {
            if let Err(err) = self.save_to_file_with_keyring(path.as_ref(), key_store) {
                alolite_common::logger::log_tag(
                    "auth",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("không thể tự động mã hóa session.json cũ: {err}"),
                );
            }
        }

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
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        source.computer_name = "fixture-device".into();
        source.login = Some(LoginInfo {
            uin: "10001".into(),
            zpw_enk: "fixture-enk-key".into(),
            zpw_sek: "fixture-auth-token".into(),
            display_name: "Fixture User".into(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        source.secret_key = Some(vec![7; 32]);
        source.session_key = Some("fixture-session-key".into());
        source.zpw_sek = Some("fixture-auth-token".into());
        source.companion_ik = Some(vec![9; 32]);
        source.companion_priv = Some(vec![11; 32]);
        source.companion_master_id = Some("fixture-master-id".into());

        let key_store = MasterKeyStore::with_backend(Arc::new(
            alolite_common::keyring_store::InMemoryKeyringBackend::default(),
        ));
        source
            .save_to_file_with_keyring(path.to_str().unwrap(), &key_store)
            .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let saved: SavedSession = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved.computer_name, "fixture-device");
        let raw_json = std::str::from_utf8(&bytes).unwrap();
        assert!(!raw_json.contains("fixture-session-key"));
        assert!(!raw_json.contains("fixture-auth-token"));
        assert!(!raw_json.contains("fixture-enk-key"));
        assert!(!raw_json.contains("fixture-master-id"));
        assert_eq!(saved.session_key, None);
        assert_eq!(saved.zpw_sek, None);
        assert_eq!(saved.secret_key_b64, None);
        assert_eq!(saved.companion_ik, None);
        assert_eq!(saved.companion_priv, None);
        assert_eq!(saved.companion_master_id, None);
        assert!(saved.encrypted_secrets.is_some());

        let mut restored = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        restored
            .load_from_file_with_keyring(path.to_str().unwrap(), &key_store)
            .unwrap();
        assert_eq!(restored.computer_name, source.computer_name);
        assert_eq!(restored.secret_key, source.secret_key);
        assert_eq!(restored.session_key, source.session_key);
        assert_eq!(restored.zpw_sek, source.zpw_sek);
        assert_eq!(
            restored.login.as_ref().map(|l| l.zpw_enk.as_str()),
            Some("fixture-enk-key")
        );
        assert_eq!(
            restored.login.as_ref().map(|l| l.zpw_sek.as_str()),
            Some("fixture-auth-token")
        );
        assert_eq!(restored.companion_ik, source.companion_ik);
        assert_eq!(restored.companion_priv, source.companion_priv);
        assert_eq!(restored.companion_master_id, source.companion_master_id);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn save_to_file_with_keyring_preserves_login_zpw_sek_when_top_level_is_none() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "alolite-login-sek-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("session.json");
        let key_store = MasterKeyStore::with_backend(Arc::new(
            alolite_common::keyring_store::InMemoryKeyringBackend::default(),
        ));

        let mut source = Session::new(
            alolite_common::data_dir::AppPaths::new(root.clone()),
            false,
            false,
        )
        .unwrap();
        source.zpw_sek = None;
        source.login = Some(LoginInfo {
            uin: "420042".into(),
            zpw_enk: "enk-only-in-login".into(),
            zpw_sek: "sek-only-in-login".into(),
            display_name: "Fallback User".into(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        source.save_to_file_with_keyring(&path, &key_store).unwrap();

        let raw_json = std::fs::read_to_string(&path).unwrap();
        assert!(!raw_json.contains("sek-only-in-login"));
        assert!(!raw_json.contains("enk-only-in-login"));

        let mut restored = Session::new(
            alolite_common::data_dir::AppPaths::new(root.clone()),
            false,
            false,
        )
        .unwrap();
        restored
            .load_from_file_with_keyring(&path, &key_store)
            .unwrap();
        assert_eq!(restored.zpw_sek.as_deref(), Some("sek-only-in-login"));
        assert_eq!(
            restored.login.as_ref().map(|l| l.zpw_sek.as_str()),
            Some("sek-only-in-login")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn load_from_file_with_keyring_does_not_mutate_session_when_keyring_unavailable() {
        struct UnavailableBackend;
        impl alolite_common::keyring_store::MasterKeyBackend for UnavailableBackend {
            fn get_password(
                &self,
                _: &str,
                _: &str,
            ) -> Result<Option<Zeroizing<String>>, alolite_common::keyring_store::KeyringError>
            {
                Err(alolite_common::keyring_store::KeyringError::Unavailable(
                    "offline".into(),
                ))
            }
            fn set_password(
                &self,
                _: &str,
                _: &str,
                _: &str,
            ) -> Result<(), alolite_common::keyring_store::KeyringError> {
                Err(alolite_common::keyring_store::KeyringError::Unavailable(
                    "offline".into(),
                ))
            }
            fn delete_password(
                &self,
                _: &str,
                _: &str,
            ) -> Result<(), alolite_common::keyring_store::KeyringError> {
                Err(alolite_common::keyring_store::KeyringError::Unavailable(
                    "offline".into(),
                ))
            }
        }

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "alolite-atomic-load-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("session.json");
        let good_store = MasterKeyStore::with_backend(Arc::new(
            alolite_common::keyring_store::InMemoryKeyringBackend::default(),
        ));

        let mut source = Session::new(
            alolite_common::data_dir::AppPaths::new(root.clone()),
            false,
            false,
        )
        .unwrap();
        source.computer_name = "new-device".into();
        source.set_zpw_sek("new-sek".into());
        source
            .save_to_file_with_keyring(&path, &good_store)
            .unwrap();

        let mut existing = Session::new(
            alolite_common::data_dir::AppPaths::new(root.clone()),
            false,
            false,
        )
        .unwrap();
        existing.computer_name = "original-device".into();
        existing.set_zpw_sek("original-sek".into());

        let bad_store = MasterKeyStore::with_backend(Arc::new(UnavailableBackend));
        assert!(existing
            .load_from_file_with_keyring(&path, &bad_store)
            .is_err());
        assert_eq!(existing.computer_name, "original-device");
        assert_eq!(existing.zpw_sek.as_deref(), Some("original-sek"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn load_from_file_with_keyring_auto_upgrades_legacy_plaintext_session_to_encrypted() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "alolite-legacy-upgrade-test-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("session.json");
        let legacy = serde_json::json!({
            "imei": "",
            "computer_name": "LEGACY-BOX",
            "secret_key_b64": null,
            "session_key": "legacy-session-key",
            "zpw_sek": "legacy-sek-token",
            "login": {
                "uin": "777",
                "zpw_enk": "legacy-enk-token",
                "zpw_sek": "legacy-sek-token",
                "display_name": "Legacy User",
                "send2me_id": "",
                "avatar": ""
            },
            "domains": serde_json::to_value(Domains::default()).unwrap()
        });
        std::fs::write(&path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let key_store = MasterKeyStore::with_backend(Arc::new(
            alolite_common::keyring_store::InMemoryKeyringBackend::default(),
        ));
        let mut s = Session::new(
            alolite_common::data_dir::AppPaths::new(root.clone()),
            false,
            false,
        )
        .unwrap();
        s.load_from_file_with_keyring(&path, &key_store).unwrap();
        assert_eq!(s.zpw_sek.as_deref(), Some("legacy-sek-token"));
        assert_eq!(
            s.login.as_ref().map(|l| l.zpw_enk.as_str()),
            Some("legacy-enk-token")
        );

        let upgraded_raw = std::fs::read_to_string(&path).unwrap();
        assert!(!upgraded_raw.contains("legacy-sek-token"));
        assert!(!upgraded_raw.contains("legacy-enk-token"));
        assert!(!upgraded_raw.contains("legacy-session-key"));
        let upgraded: SavedSession = serde_json::from_str(&upgraded_raw).unwrap();
        assert!(upgraded.encrypted_secrets.is_some());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn saved_session_debug_redacts_all_secret_fields() {
        let saved = SavedSession {
            imei: "imei-123".into(),
            computer_name: "dev-box".into(),
            secret_key_b64: Some("super-secret-key".into()),
            session_key: Some("super-session-key".into()),
            zpw_sek: Some("super-sek".into()),
            login: Some(LoginInfo {
                uin: "999".into(),
                zpw_enk: "super-enk".into(),
                zpw_sek: "super-login-sek".into(),
                display_name: "User".into(),
                send2me_id: String::new(),
                avatar: String::new(),
            }),
            domains: Domains::default(),
            expired_at: None,
            companion_ik: Some("super-ik".into()),
            companion_priv: Some("super-priv".into()),
            companion_master_id: Some("super-master".into()),
            companion_link_id: None,
            known_uids: vec![],
            encrypted_secrets: None,
        };
        let dbg = format!("{saved:?}");
        for secret in [
            "super-secret-key",
            "super-session-key",
            "super-sek",
            "super-enk",
            "super-login-sek",
            "super-ik",
            "super-priv",
            "super-master",
        ] {
            assert!(!dbg.contains(secret), "Debug output leaked {secret}: {dbg}");
        }
        assert!(dbg.contains("[REDACTED]"));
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
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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
        let paths = alolite_common::data_dir::AppPaths::new(dir.path());
        let key_store = MasterKeyStore::with_backend(Arc::new(
            alolite_common::keyring_store::InMemoryKeyringBackend::default(),
        ));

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
        acc_b_no_key
            .save_to_file_with_keyring(&path_b_nokey, &key_store)
            .unwrap();

        s.load_from_file_with_keyring(&path_b_nokey, &key_store)
            .unwrap();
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
        acc_b
            .save_to_file_with_keyring(&path_b, &key_store)
            .unwrap();

        s.load_from_file_with_keyring(&path_b, &key_store).unwrap();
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
