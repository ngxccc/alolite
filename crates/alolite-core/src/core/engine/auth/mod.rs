//! Startup session loading, guarded auth RPC helpers, and snapshot persistence.

use std::sync::Arc;

use super::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_protocol::auth::login;
use alolite_protocol::session::Session;
use alolite_protocol::wire::WireData;

mod accounts;
mod login_flow;

pub(in crate::core::engine) struct AuthRpcGuard {
    epoch: u64,
    jar: Arc<reqwest::cookie::Jar>,
    zpw_sek: Option<String>,
}

impl AuthRpcGuard {
    pub(super) fn matches(&self, engine: &CoreEngine, s: &Session) -> bool {
        engine.store.current_epoch() == self.epoch
            && Arc::ptr_eq(&s.jar, &self.jar)
            && s.zpw_sek == self.zpw_sek
    }
}

impl CoreEngine {
    /// Migrates any plaintext SQLite history databases to SQLCipher via `StoreHandle`.
    pub async fn migrate_all_history_dbs(&self) -> anyhow::Result<usize> {
        self.store.migrate_all_history_dbs().await
    }

    /// Loads `device.json` and `session.json` once on `spawn_blocking` (`INV-3`).
    pub async fn load_startup_session(&self) {
        self.startup_session_loaded
            .get_or_init(|| async {
                if let Err(e) = self.store.migrate_all_history_dbs().await {
                    alolite_common::logger::log_tag(
                        "store",
                        alolite_common::logger::LogLevel::Warn,
                        &format!("failed to migrate plaintext history DBs to SQLCipher: {e}"),
                    );
                }

                let s_snap = {
                    let s = self.lock_session();
                    if s.has_live_credentials() || s.login.is_some() {
                        return;
                    }
                    s.clone()
                };
                let paths = self.paths.clone();
                let loaded = tokio::task::spawn_blocking(move || {
                    let mut s = s_snap;
                    s.load_or_init_device_identity(paths.device_file());
                    let mut load_err: Option<String> = None;
                    if let Err(e) = s.load_from_file(paths.session_file()) {
                        if paths.session_file().exists() {
                            alolite_common::logger::log_tag(
                                "auth",
                                alolite_common::logger::LogLevel::Warn,
                                &format!("nạp session.json thất bại: {e}"),
                            );
                            load_err = Some(format!("Không thể nạp phiên đã lưu: {e}"));
                        }
                    }
                    (s, load_err)
                })
                .await;
                if let Ok((s_loaded, load_err)) = loaded {
                    if let Some(msg) = load_err {
                        self.emit(CoreEvent::StatusUpdate(msg));
                    }
                    let loaded_uin = s_loaded
                        .login
                        .as_ref()
                        .map(|l| l.uin.clone())
                        .unwrap_or_default();
                    let applied = {
                        let mut s = self.lock_session();
                        if !s.has_live_credentials() && s.login.is_none() {
                            *s = s_loaded;
                            true
                        } else {
                            false
                        }
                    };
                    if applied && !loaded_uin.is_empty() {
                        self.store.switch_account(&loaded_uin);
                        self.switch_account_settings(&loaded_uin);
                    }
                }
            })
            .await;
    }

    pub(super) fn reset_runtime_sync_state(&self) {
        use std::sync::atomic::Ordering;
        self.sync_state.disarm_auto_phone_sync();
        self.sync_state.cloud_cancel.store(true, Ordering::Relaxed);
        self.sync_state.phone_cancel.store(true, Ordering::Relaxed);
        self.sync_state.set_latest_mobile_temp_key("");
        self.sync_state.clear_sync_keys();
        self.poll_failures.store(0, Ordering::Relaxed);
        self.poll_paused_until.store(0, Ordering::Relaxed);
        self.set_known_threads(Vec::new());
        self.clear_contact_aliases();
        self.clear_conversation_labels();
        self.clear_server_auto_reply_rules();
        self.clear_biz_account_cache();
        self.clear_quick_messages_cache();
        self.clear_autoreply_seen();
    }

    pub(in crate::core::engine) fn capture_auth_rpc_probe(&self) -> (Session, AuthRpcGuard) {
        let s = self.lock_session();
        let guard = AuthRpcGuard {
            epoch: self.store.current_epoch(),
            jar: Arc::clone(&s.jar),
            zpw_sek: s.zpw_sek.clone(),
        };
        (s.clone(), guard)
    }

    pub(in crate::core::engine) fn apply_server_info_guarded(
        &self,
        guard: &AuthRpcGuard,
        data: &alolite_protocol::session::server_info::ServerInfoWireData,
    ) -> bool {
        let mut s = self.lock_session();
        if !guard.matches(self, &s) {
            return false;
        }
        s.apply_server_info_wire(data);
        true
    }

    pub(in crate::core::engine) fn apply_login_password_guarded(
        &self,
        guard: &AuthRpcGuard,
        config: Option<&login::LoginConfigWireData>,
    ) -> bool {
        let mut s = self.lock_session();
        if !guard.matches(self, &s) {
            return false;
        }
        login::apply_login_password_config(&mut s, config);
        true
    }

    pub(in crate::core::engine) fn apply_login_info_guarded(
        &self,
        guard: &AuthRpcGuard,
        info: &serde_json::Value,
    ) -> bool {
        let mut s = self.lock_session();
        // `getLoginInfo` hydrates `secret_key` (`zpw_enk`) after `qr::confirm` or password
        // login, so require a live cookie token rather than `has_live_credentials()`.
        if !guard.matches(self, &s)
            || s.is_expired_marked()
            || s.zpw_sek.as_deref().is_none_or(str::is_empty)
        {
            return false;
        }
        login::apply_login_info_response(&mut s, info);
        true
    }

    pub(in crate::core::engine) fn apply_synced_profile_guarded(
        &self,
        guard: &AuthRpcGuard,
        profile_res: Option<(String, String)>,
        synced_avatar: Option<&str>,
        fallback_avatar_url: Option<&str>,
    ) -> Option<Session> {
        let mut s = self.lock_session();
        if !guard.matches(self, &s) || !s.has_live_credentials() {
            return None;
        }
        if let Some((uid, name)) = profile_res {
            let _ = super::threads::apply_synced_profile(&mut s, &uid, &name, synced_avatar);
        }
        if let (Some(li), Some(url)) = (&mut s.login, fallback_avatar_url) {
            if li.avatar.is_empty() && url.starts_with("https://") {
                li.avatar = url.to_string();
            }
        }
        Some(s.clone())
    }

    // Fetches server info outside the session lock and applies it if the session is unchanged.
    pub(in crate::core::engine) async fn fetch_and_apply_server_info_unlocked(&self) {
        let (s_probe, guard) = self.capture_auth_rpc_probe();
        match login::get_server_info(&s_probe).await {
            Ok(resp) => {
                let env =
                    alolite_protocol::session::server_info::ServerInfoResponseWireData::from_value(
                        &resp,
                    );
                if let Some(d) = &env.data {
                    let _ = self.apply_server_info_guarded(&guard, d);
                }
            }
            Err(err) => {
                alolite_common::logger::log_error("auth", &format!("fetch server info: {err}"));
            }
        }
    }

    pub(super) async fn fetch_and_apply_login_info_unlocked(&self, context: &'static str) -> bool {
        let (s_probe, guard) = self.capture_auth_rpc_probe();
        match login::get_login_info(&s_probe).await {
            Ok(info) => self.apply_login_info_guarded(&guard, &info),
            Err(err) => {
                alolite_common::logger::log_error("auth", &format!("{context}: {err}"));
                let s = self.lock_session();
                guard.matches(self, &s) && s.has_live_credentials()
            }
        }
    }

    pub(super) async fn sync_profile_me_unlocked(
        &self,
        context: &'static str,
        fallback_avatar_url: Option<&str>,
    ) -> Option<Session> {
        let (mut s_probe, guard) = self.capture_auth_rpc_probe();
        let profile_res = s_probe.sync_profile_me().await;
        let synced_avatar = s_probe
            .login
            .as_ref()
            .map(|l| l.avatar.clone())
            .filter(|a| !a.is_empty());
        if profile_res.is_none() {
            alolite_common::logger::log_error(
                "auth",
                &format!("{context}: returned empty profile"),
            );
        }
        self.apply_synced_profile_guarded(
            &guard,
            profile_res,
            synced_avatar.as_deref(),
            fallback_avatar_url,
        )
    }

    pub(in crate::core::engine) async fn persist_device_identity_snapshot(
        &self,
        snapshot: Session,
        context: &'static str,
    ) {
        let path = self.paths.device_file();
        match tokio::task::spawn_blocking(move || snapshot.save_device_identity(path)).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => alolite_common::logger::log_error("auth", &format!("{context}: {err}")),
            Err(err) => {
                alolite_common::logger::log_error("auth", &format!("{context} (join): {err}"))
            }
        }
    }

    pub(in crate::core::engine) async fn save_account_snapshot_async(
        &self,
        uin: String,
        tag: &'static str,
    ) {
        let paths = self.paths.clone();
        match tokio::task::spawn_blocking(move || {
            alolite_services::account_manager::save_current_account_snapshot(&paths, &uin)
        })
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                alolite_common::logger::log_error(
                    tag,
                    &format!("save_current_account_snapshot: {err}"),
                );
            }
            Err(err) => {
                alolite_common::logger::log_error(
                    tag,
                    &format!("save_current_account_snapshot (join): {err}"),
                );
            }
        }
    }

    /// Persists a cloned `Session` snapshot on `spawn_blocking` (`INV-3`) so OS Keyring IPC
    /// never blocks Tokio worker threads or holds `self.session.lock()`.
    pub(in crate::core::engine) async fn persist_session_snapshot(
        &self,
        snapshot: Session,
        context: &'static str,
        notify_user: bool,
    ) -> bool {
        let path = self.paths.session_file();
        let res = tokio::task::spawn_blocking(move || snapshot.save_to_file(path)).await;
        match res {
            Ok(Ok(())) => true,
            Ok(Err(err)) => {
                alolite_common::logger::log_error("auth", &format!("{context}: {err}"));
                if notify_user {
                    self.emit(CoreEvent::StatusUpdate(format!(
                        "Không thể lưu phiên vào OS Keyring: {err}"
                    )));
                }
                false
            }
            Err(err) => {
                alolite_common::logger::log_error("auth", &format!("{context} (join): {err}"));
                if notify_user {
                    self.emit(CoreEvent::StatusUpdate(format!(
                        "Không thể lưu phiên vào OS Keyring: {err}"
                    )));
                }
                false
            }
        }
    }

    pub(in crate::core::engine) fn session_rpc_context(&self) -> (Session, String, u64) {
        let s = self.lock_session();
        let epoch = self.store.current_epoch();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        (s.clone(), uin, epoch)
    }

    pub(super) async fn abort_qr_task(&self) {
        let mut guard = self.current_qr_task.lock().await;
        if let Some(task) = guard.take() {
            task.abort();
        }
    }

    pub(in crate::core::engine) fn emit_login_failed_if_pending(
        &self,
        entry_guard: &AuthRpcGuard,
        message: &str,
    ) {
        let pending = {
            let s = self.lock_session();
            entry_guard.matches(self, &s)
                && !s.is_expired_marked()
                && s.zpw_sek.as_deref().is_some_and(|v| !v.is_empty())
        };
        if pending {
            self.emit(CoreEvent::LoginFailed(message.to_string()));
        }
    }
}
