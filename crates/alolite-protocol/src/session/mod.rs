//! HTTP session transport: cookie jar, `ParamCipher` encoding, and multi-host failover.

use std::sync::Arc;
use std::sync::Mutex as StdMutex;

use crate::messaging::attachments::FileDoneRegistry;
use alolite_common::data_dir::AppPaths;
use anyhow::Result;
use reqwest::cookie::Jar;
use reqwest::Client;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub mod account_settings;
pub mod cookies;
pub mod domains;
pub mod failover;
pub mod persistence;
pub mod privacy;
pub mod server_info;
pub mod signing;
pub mod status;
pub mod transport;

#[cfg(test)]
mod tests;

pub use account_settings::{AccountPrivacyPatch, AccountPrivacySettings, TwoFactorUpdateOutcome};
pub use domains::Domains;
pub use persistence::{detect_device_name, official_imei, DeviceIdentity, LoginInfo, SavedSession};
pub(crate) use privacy::push_urlencoded;
pub use privacy::{redact_secret, redact_url, truncate, urlencode, PrivacyPolicy};
pub use status::{SessionError, SessionStatus, AUTH_ERROR_CODES};
pub(crate) use transport::build_http_client;

pub const ZPW_VER: &str = "695";
/// `zpw_type` / `type` of the official Linux desktop client (`re-notes/specs/auth-and-session.md` §2).
pub const ZPW_TYPE: &str = "23";
pub const ZALO_UA: &str = "ZaloPC-linux-23v695";
pub const CONFIG_DOMAIN: &str = "zaloapp.com";

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Session {
    #[zeroize(skip)]
    pub paths: AppPaths,
    #[zeroize(skip)]
    pub http: Client,
    #[zeroize(skip)]
    pub jar: Arc<Jar>,
    #[zeroize(skip)]
    pub domains: Domains,
    #[zeroize(skip)]
    pub imei: String,
    #[zeroize(skip)]
    pub computer_name: String,
    pub secret_key: Option<Vec<u8>>,
    /// Same key as a string, for `maybe_decrypt`.
    pub session_key: Option<String>,
    pub zpw_sek: Option<String>,
    /// Most recent `zpw_sek` the server delivered through `Set-Cookie`, kept out of `Debug`
    /// formatting. Shared across clones so a response handler can hand it to the state owner.
    #[zeroize(skip)]
    pub(crate) server_zpw_sek: Arc<StdMutex<Option<Zeroizing<String>>>>,
    pub login: Option<LoginInfo>,
    /// Raw `data.dkey` from `getLoginInfo`, preserved separately from `uin` for `.zl.zip` decryption.
    pub backup_dkey: Option<String>,
    #[zeroize(skip)]
    pub dump: bool,
    /// Skip URL redaction in dumps (needed to reproduce signature failures).
    #[zeroize(skip)]
    pub dump_raw: bool,
    /// Local date slug (`YYYY-MM-DD`) fixed at session creation so HTTP dumps group by day.
    #[zeroize(skip)]
    pub(crate) dump_session_date: String,
    /// Local time slug (`HHMMSS`) fixed at session creation so HTTP dumps group by run.
    #[zeroize(skip)]
    pub(crate) dump_session_time: String,
    /// `Some(epoch)` once the server has refused these credentials (#21).
    #[zeroize(skip)]
    pub expired_at: Option<i64>,
    /// 33-byte compressed companion identity public key when linked as a Trusted Companion Device.
    pub companion_ik: Option<Vec<u8>>,
    /// 32-byte companion identity private key when linked as a Trusted Companion Device.
    pub companion_priv: Option<Vec<u8>>,
    pub companion_master_id: Option<String>,
    #[zeroize(skip)]
    pub companion_link_id: Option<u64>,
    #[zeroize(skip)]
    pub qr_format_trust_device: bool,
    /// Previously authenticated UIDs on this device, sent as `logged_uids` during re-login.
    #[zeroize(skip)]
    pub known_uids: Vec<String>,
    #[zeroize(skip)]
    pub file_done: FileDoneRegistry,
    #[zeroize(skip)]
    pub(crate) ws_outbound: Arc<StdMutex<Option<tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>,
    #[zeroize(skip)]
    pub privacy: Arc<PrivacyPolicy>,
}

impl Session {
    pub fn new(paths: AppPaths, dump: bool, dump_raw: bool) -> Result<Self> {
        let jar = Arc::new(Jar::default());
        let http = build_http_client(&jar)?;
        let (dump_session_date, dump_session_time) =
            alolite_common::logger::format_local_date_and_time_slugs(
                alolite_common::clock::unix_now(),
            );
        Ok(Self {
            paths,
            http,
            jar,
            domains: Domains::default(),
            imei: official_imei(),
            computer_name: detect_device_name(),
            secret_key: None,
            session_key: None,
            zpw_sek: None,
            server_zpw_sek: Arc::new(StdMutex::new(None)),
            login: None,
            backup_dkey: None,
            dump,
            dump_raw,
            dump_session_date,
            dump_session_time,
            expired_at: None,
            companion_ik: None,
            companion_priv: None,
            companion_master_id: None,
            companion_link_id: None,
            qr_format_trust_device: false,
            known_uids: Vec::new(),
            file_done: FileDoneRegistry::default(),
            ws_outbound: Arc::new(StdMutex::new(None)),
            privacy: Arc::new(PrivacyPolicy::default()),
        })
    }

    #[must_use]
    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn set_paths(&mut self, paths: AppPaths) {
        self.paths = paths;
    }

    /// Per-session HTTP dump directory: `<data_dir>/logs/dump/<YYYY-MM-DD>/<HHMMSS>-pid<N>`.
    #[must_use]
    pub fn dump_session_dir(&self) -> std::path::PathBuf {
        self.paths.dump_session_dir(
            &self.dump_session_date,
            &self.dump_session_time,
            std::process::id(),
        )
    }

    /// Returns raw `data.dkey` when available, falling back to `login.uin` for `.zl.zip` decryption.
    #[must_use]
    pub fn backup_dkey(&self) -> Option<&str> {
        self.backup_dkey
            .as_deref()
            .filter(|v| !v.is_empty())
            .or_else(|| {
                self.login
                    .as_ref()
                    .map(|l| l.uin.as_str())
                    .filter(|v| !v.is_empty())
            })
    }
}
