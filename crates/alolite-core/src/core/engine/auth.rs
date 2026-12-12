use std::sync::Arc;
use std::time::Duration;

use super::lifecycle::{wait_cancelled, AtomicFlagGuard};
use super::sync_pipeline::{MessageSyncPipeline, SessionSyncTransport, SyncRefreshContext};
use super::CoreEngine;
use crate::core::events::{CoreEvent, CoreImageData};
use alolite_common::clock::unix_now;
use alolite_common::data_dir::AppPaths;
use alolite_protocol::auth::{login, qr};
use alolite_protocol::messaging::polling::PollState;
use alolite_protocol::session::{Session, SessionStatus};
use alolite_protocol::wire::WireData;
use alolite_services::account_manager::{
    delete_saved_account as svc_delete_saved_account,
    list_saved_accounts as svc_list_saved_accounts, save_current_account_snapshot,
    switch_to_account, AccountProfile,
};

const ACCOUNT_TEARDOWN_DRAIN_TIMEOUT: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TeardownKind {
    Logout,
    SwitchAccount,
    WipeLocalData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LegacyCleanupMode {
    ThreadsCacheOnly,
    LegacyDbAndCache,
    AllWithSession,
}

fn cleanup_legacy_artifacts_blocking(paths: &AppPaths, mode: LegacyCleanupMode) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of legacy account artifacts"
    )]
    {
        if mode == LegacyCleanupMode::AllWithSession {
            let _ = std::fs::remove_file(paths.session_file());
        }
        let _ = std::fs::remove_file(paths.threads_cache_file());
    }
    if matches!(
        mode,
        LegacyCleanupMode::LegacyDbAndCache | LegacyCleanupMode::AllWithSession
    ) {
        super::store_handle::remove_db_and_sidecars(&paths.legacy_history_db());
    }
}

fn cleanup_all_app_data_blocking(paths: &AppPaths) {
    cleanup_legacy_artifacts_blocking(paths, LegacyCleanupMode::AllWithSession);
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort factory reset cleanup preserving active IPC socket and owner lock"
    )]
    {
        for dir in paths.resettable_app_data_dirs() {
            let _ = std::fs::remove_dir_all(dir);
        }
        for file in paths.resettable_app_data_files() {
            let _ = std::fs::remove_file(file);
        }
    }
}

async fn fetch_avatar_data_url(s: &Session, url: &str) -> Option<String> {
    use base64::Engine;

    if url.starts_with("data:image/") {
        return Some(url.to_string());
    }
    if !alolite_common::is_http_url(url) {
        return None;
    }
    let resp = tokio::time::timeout(Duration::from_millis(2500), s.http.get(url).send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = if content_type.contains("image/png") {
        "image/png"
    } else if content_type.contains("image/webp") {
        "image/webp"
    } else if content_type.contains("image/gif") {
        "image/gif"
    } else {
        "image/jpeg"
    };
    let bytes = tokio::time::timeout(Duration::from_millis(2500), resp.bytes())
        .await
        .ok()?
        .ok()?;
    if bytes.is_empty() || bytes.len() > 512 * 1024 {
        return None;
    }
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

pub(super) struct AuthRpcGuard {
    epoch: u64,
    jar: Arc<reqwest::cookie::Jar>,
    zpw_sek: Option<String>,
}

impl AuthRpcGuard {
    fn matches(&self, engine: &CoreEngine, s: &Session) -> bool {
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

    fn reset_runtime_sync_state(&self) {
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

    pub(super) fn capture_auth_rpc_probe(&self) -> (Session, AuthRpcGuard) {
        let s = self.lock_session();
        let guard = AuthRpcGuard {
            epoch: self.store.current_epoch(),
            jar: Arc::clone(&s.jar),
            zpw_sek: s.zpw_sek.clone(),
        };
        (s.clone(), guard)
    }

    pub(super) fn apply_server_info_guarded(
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

    pub(super) fn apply_login_password_guarded(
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

    pub(super) fn apply_login_info_guarded(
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

    pub(super) fn apply_synced_profile_guarded(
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
    pub(super) async fn fetch_and_apply_server_info_unlocked(&self) {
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

    async fn fetch_and_apply_login_info_unlocked(&self, context: &'static str) -> bool {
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

    async fn sync_profile_me_unlocked(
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

    pub(super) async fn persist_device_identity_snapshot(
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

    pub(super) async fn save_account_snapshot_async(&self, uin: String, tag: &'static str) {
        let paths = self.paths.clone();
        match tokio::task::spawn_blocking(move || save_current_account_snapshot(&paths, &uin)).await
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
    pub(super) async fn persist_session_snapshot(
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

    pub(super) fn session_rpc_context(&self) -> (Session, String, u64) {
        let s = self.lock_session();
        let epoch = self.store.current_epoch();
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        (s.clone(), uin, epoch)
    }

    async fn abort_qr_task(&self) {
        let mut guard = self.current_qr_task.lock().await;
        if let Some(task) = guard.take() {
            task.abort();
        }
    }

    async fn cleanup_legacy_artifacts(&self, mode: LegacyCleanupMode) {
        let paths = self.paths.clone();
        if let Err(err) = tokio::task::spawn_blocking(move || {
            cleanup_legacy_artifacts_blocking(&paths, mode);
        })
        .await
        {
            alolite_common::logger::log_error(
                "auth",
                &format!("cleanup_legacy_artifacts join: {err}"),
            );
        }
    }

    async fn teardown_account_state(&self, kind: TeardownKind) -> u64 {
        if kind != TeardownKind::WipeLocalData {
            self.abort_qr_task().await;
            self.set_session_verified(false);
        }
        self.reset_runtime_sync_state();
        let next_epoch = match kind {
            TeardownKind::Logout | TeardownKind::SwitchAccount => {
                self.switch_account_settings("");
                self.store.switch_account("")
            }
            TeardownKind::WipeLocalData => self.store.bump_epoch(),
        };
        self.lifecycle
            .cancel_and_drain_account_tasks(ACCOUNT_TEARDOWN_DRAIN_TIMEOUT)
            .await;
        {
            let mut ps = self.poll_state.lock().await;
            *ps = PollState::default();
        }
        next_epoch
    }

    pub(super) async fn handle_expired_session_for_epoch(
        self: &Arc<Self>,
        expected_uin: &str,
        expected_epoch: u64,
        message: &str,
    ) -> bool {
        if expected_uin.is_empty() {
            return false;
        }
        let Some(expired_epoch) =
            self.store
                .try_switch_account_if_epoch(expected_uin, expected_epoch, "")
        else {
            return false;
        };

        // Clear in-memory credentials synchronously right after claiming the epoch so
        // concurrent snapshots see a logged-out session and a new login cannot be clobbered.
        let expired_snapshot = {
            let mut sl = self.lock_session();
            sl.mark_expired();
            let snap = sl.clone();
            sl.logout();
            snap
        };
        self.set_session_verified(false);
        self.reset_runtime_sync_state();

        self.abort_qr_task().await;
        self.lifecycle
            .cancel_and_drain_account_tasks(ACCOUNT_TEARDOWN_DRAIN_TIMEOUT)
            .await;
        if !self.store.matches_account_epoch("", expired_epoch) {
            return false;
        }
        {
            let mut ps = self.poll_state.lock().await;
            *ps = PollState::default();
        }
        self.cleanup_legacy_artifacts(LegacyCleanupMode::ThreadsCacheOnly)
            .await;
        if !self.store.matches_account_epoch("", expired_epoch) {
            return false;
        }
        let _ = self
            .persist_session_snapshot(expired_snapshot, "save expired session", false)
            .await;
        if !self.store.matches_account_epoch("", expired_epoch) {
            return false;
        }
        // Do not mint a new QR automatically: login is a user action, and the desktop
        // `LoginView` starts the flow on demand.
        self.emit(CoreEvent::SessionExpired(message.to_string()));
        true
    }

    pub(super) async fn handle_rpc_expiry_if_needed(
        self: &Arc<Self>,
        expected_uin: &str,
        expected_epoch: u64,
        err: &anyhow::Error,
        message: &str,
    ) -> bool {
        if SessionStatus::from_error(err) != SessionStatus::Expired {
            return false;
        }
        self.handle_expired_session_for_epoch(expected_uin, expected_epoch, message)
            .await
    }

    pub(super) fn emit_login_failed_if_pending(&self, entry_guard: &AuthRpcGuard, message: &str) {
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

    async fn finalize_authenticated_login(
        self: &Arc<Self>,
        info_ctx: &'static str,
        profile_ctx: &'static str,
        device_ctx: &'static str,
        session_ctx: &'static str,
        fallback_avatar_url: Option<&str>,
    ) -> bool {
        let (_probe, entry_guard) = self.capture_auth_rpc_probe();
        if !self.fetch_and_apply_login_info_unlocked(info_ctx).await {
            self.emit_login_failed_if_pending(
                &entry_guard,
                "Đăng nhập thất bại: Không lấy được thông tin phiên từ máy chủ Zalo.",
            );
            return false;
        }
        let Some(s_clone) = self
            .sync_profile_me_unlocked(profile_ctx, fallback_avatar_url)
            .await
        else {
            self.emit_login_failed_if_pending(
                &entry_guard,
                "Đăng nhập thất bại: Không nhận được khóa phiên từ máy chủ Zalo.",
            );
            return false;
        };
        self.persist_device_identity_snapshot(s_clone.clone(), device_ctx)
            .await;
        let _ = self
            .persist_session_snapshot(s_clone.clone(), session_ctx, true)
            .await;
        self.finish_authenticated_bootstrap(s_clone).await;
        true
    }

    pub async fn request_qr(self: &Arc<Self>) {
        self.abort_qr_task().await;
        let engine = Arc::clone(self);
        let handle = tokio::spawn(async move {
            engine.set_session_verified(false);
            {
                let mut s = engine.lock_session();
                // A valid session must survive a QR refresh; only clear leftover credentials
                // when there is nothing to preserve.
                if !s.has_live_credentials() || s.is_expired_marked() {
                    s.logout();
                }
            }
            {
                let mut ps = engine.poll_state.lock().await;
                *ps = PollState::default();
            }
            engine.fetch_and_apply_server_info_unlocked().await;
            engine.emit(CoreEvent::StatusUpdate("Đang xin mã QR mới…".into()));

            const MAX_QR_REJECT_RELOADS: u32 = 5;
            let mut reject_reloads = 0u32;

            loop {
                let (s_snap, qr_guard) = engine.capture_auth_rpc_probe();
                match qr::request_qr(&s_snap, "vi").await {
                    Ok(mut q) => {
                        let q_for_decode = q.clone();
                        let engine_for_qr = Arc::clone(&engine);
                        let emitted = tokio::task::spawn_blocking(move || {
                            let Ok((w, h, pixels)) = q_for_decode.rgba() else {
                                return false;
                            };
                            engine_for_qr.emit(CoreEvent::QrReady {
                                qr_login: q_for_decode,
                                qr_image: CoreImageData {
                                    width: w,
                                    height: h,
                                    rgba: pixels,
                                },
                            });
                            true
                        })
                        .await
                        .unwrap_or(false);
                        if !emitted {
                            engine.emit(CoreEvent::LoginFailed(
                                "Máy chủ Zalo không trả về dữ liệu mã QR".into(),
                            ));
                            break;
                        }

                        let scan_res = qr::wait_for_scan_with(&s_snap, &mut q, |next_q| {
                            let q_next = next_q.clone();
                            let engine_next = Arc::clone(&engine);
                            tokio::task::spawn_blocking(move || {
                                if let Ok((w, h, pixels)) = q_next.rgba() {
                                    engine_next.emit(CoreEvent::QrReady {
                                        qr_login: q_next,
                                        qr_image: CoreImageData {
                                            width: w,
                                            height: h,
                                            rgba: pixels,
                                        },
                                    });
                                }
                            });
                        })
                        .await;
                        let Ok(scanned) = scan_res else {
                            if let Err(e) = scan_res {
                                engine.emit(CoreEvent::QrExpired {
                                    message: format!("Mã QR đã hết hạn ({e})"),
                                    reason: crate::core::events::AuthFailureReason::Expired,
                                });
                            }
                            break;
                        };
                        let scanned_avatar_url = scanned.avatar.clone();
                        let scanned_avatar_display = match scanned_avatar_url.as_deref() {
                            Some(u) => fetch_avatar_data_url(&s_snap, u)
                                .await
                                .or_else(|| Some(u.to_string())),
                            None => None,
                        };
                        engine.emit(CoreEvent::QrScanned {
                            name: scanned.display_name,
                            avatar: scanned_avatar_display,
                        });

                        match qr::confirm(&s_snap, &q).await {
                            Ok(confirmed) => {
                                let Some(confirmed_snap) = ({
                                    let mut s = engine.lock_session();
                                    if !qr_guard.matches(&engine, &s) {
                                        None
                                    } else {
                                        confirmed.apply_to_session(&mut s, &q);
                                        Some(s.clone())
                                    }
                                }) else {
                                    break;
                                };
                                let _ = engine
                                    .persist_session_snapshot(
                                        confirmed_snap,
                                        "save confirmed session",
                                        true,
                                    )
                                    .await;

                                let _ = engine
                                    .finalize_authenticated_login(
                                        "fetch login info after QR",
                                        "sync profile after QR",
                                        "save device identity after QR",
                                        "save session after QR sync",
                                        scanned_avatar_url.as_deref(),
                                    )
                                    .await;
                                break;
                            }
                            Err(e) => {
                                if let Some(qr::QrConfirmError::Rejected(msg)) =
                                    e.downcast_ref::<qr::QrConfirmError>()
                                {
                                    if reject_reloads < MAX_QR_REJECT_RELOADS {
                                        reject_reloads += 1;
                                        engine.emit(CoreEvent::StatusUpdate(
                                            "Bạn đã từ chối đăng nhập — đang tạo mã QR mới…".into(),
                                        ));
                                        continue;
                                    }
                                    engine.emit(CoreEvent::QrExpired {
                                        message: if msg.is_empty() {
                                            "Bạn đã từ chối đăng nhập".into()
                                        } else {
                                            msg.clone()
                                        },
                                        reason: crate::core::events::AuthFailureReason::Rejected,
                                    });
                                } else {
                                    let raw = e.to_string();
                                    let reason =
                                        match crate::core::events::AuthFailureReason::classify(&raw)
                                        {
                                            crate::core::events::AuthFailureReason::Unknown => {
                                                crate::core::events::AuthFailureReason::Expired
                                            }
                                            classified => classified,
                                        };
                                    engine.emit(CoreEvent::QrExpired {
                                        message: format!("Xác nhận trên điện thoại thất bại: {e}"),
                                        reason,
                                    });
                                }
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        engine.emit(CoreEvent::LoginFailed(e.to_string()));
                        break;
                    }
                }
            }
        });
        let mut guard = self.current_qr_task.lock().await;
        *guard = Some(handle);
    }

    pub async fn login_password(
        self: &Arc<Self>,
        phone: String,
        pass: String,
        captcha_token: Option<String>,
        captcha_answer: Option<String>,
    ) {
        // Two overlapping logins invalidate each other server-side: the last token wins while
        // the first one keeps any state it already applied. Serialise them.
        let Some(_login_guard) = AtomicFlagGuard::try_acquire(&self.login_in_flight) else {
            alolite_common::logger::log_error(
                "core::login_password",
                "bỏ qua yêu cầu đăng nhập trùng khi lần trước chưa xong",
            );
            return;
        };
        self.login_password_inner(phone, pass, captcha_token, captcha_answer)
            .await;
    }

    async fn login_password_inner(
        self: &Arc<Self>,
        phone: String,
        pass: String,
        captcha_token: Option<String>,
        captcha_answer: Option<String>,
    ) {
        self.emit(CoreEvent::StatusUpdate("Đang xác thực tài khoản…".into()));
        let (s_probe, guard) = self.capture_auth_rpc_probe();
        match login::login_by_password_rpc(
            &s_probe,
            &phone,
            &pass,
            "VN",
            captcha_token.as_deref(),
            captcha_answer.as_deref(),
        )
        .await
        {
            Ok(login::LoginPasswordRpcOutcome::Success { config, .. }) => {
                if !self.apply_login_password_guarded(&guard, config.as_deref()) {
                    return;
                }
                let _ = self
                    .finalize_authenticated_login(
                        "fetch login info after password",
                        "sync profile after password",
                        "save device identity after password",
                        "save session after password",
                        None,
                    )
                    .await;
            }
            Ok(login::LoginPasswordRpcOutcome::CaptchaRequired(challenge)) => {
                self.emit(CoreEvent::CaptchaRequired(challenge));
            }
            Err(e) => {
                self.emit(CoreEvent::LoginFailed(e.to_string()));
            }
        }
    }

    pub async fn refresh_captcha(self: &Arc<Self>) {
        let s = self.session_snapshot();
        match login::get_login_captcha(&s).await {
            Ok(challenge) => {
                self.emit(CoreEvent::CaptchaRequired(challenge));
            }
            Err(e) => {
                self.emit(CoreEvent::LoginFailed(format!("Lỗi làm mới captcha: {e}")));
            }
        }
    }

    async fn finish_authenticated_bootstrap(self: &Arc<Self>, s: Session) {
        if !s.has_live_credentials() {
            self.emit(CoreEvent::LoginFailed(
                "Đăng nhập thất bại: Không nhận được thông tin phiên từ máy chủ Zalo.".into(),
            ));
            return;
        }
        if alolite_common::logger::log_enabled("auth", alolite_common::logger::LogLevel::Debug) {
            alolite_common::logger::log_tag(
                "auth",
                alolite_common::logger::LogLevel::Debug,
                &format!(
                    "zpw_sek={} ký tự, secret_key={} byte, uin={}",
                    s.zpw_sek.as_ref().map_or(0, |v| v.len()),
                    s.secret_key.as_ref().map_or(0, |v| v.len()),
                    s.login.as_ref().map_or("", |l| l.uin.as_str())
                ),
            );
        }
        // Verify before touching the API. A token the edge refuses would otherwise fire the
        // whole bootstrap request set (friends, groups, last-msgs, mobile sync) into `600`.
        if s.session_status().await == SessionStatus::Expired {
            self.set_session_verified(false);
            self.emit(CoreEvent::LoginFailed(
                "Phiên vừa tạo bị máy chủ Zalo từ chối (zpw_sek không hợp lệ). Vui lòng thử lại hoặc đăng nhập bằng mã QR.".into(),
            ));
            return;
        }
        let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
        let send2me_id = s
            .login
            .as_ref()
            .map(|l| l.send2me_id.clone())
            .unwrap_or_default();
        self.reset_runtime_sync_state();
        self.switch_account_settings(&uin);
        let bootstrap_epoch = self.store.switch_account(&uin);
        let persisted_ps = self.store.load_poll_state_for(&uin).await;
        if !self.store.matches_account_epoch(&uin, bootstrap_epoch) {
            return;
        }
        {
            let mut ps = self.poll_state.lock().await;
            *ps = persisted_ps.unwrap_or_default();
        }
        self.set_session_verified(true);
        self.outbox_dirty
            .store(true, std::sync::atomic::Ordering::Release);
        self.sync_state.arm_auto_phone_sync();
        self.save_account_snapshot_async(uin.clone(), "auth").await;
        let name = s
            .login
            .as_ref()
            .map(|l| l.display_name.clone())
            .unwrap_or_default();
        let avatar = s
            .login
            .as_ref()
            .map(|l| l.avatar.clone())
            .filter(|a| !a.is_empty());
        self.emit(CoreEvent::LoginSuccess {
            name,
            uin: uin.clone(),
            avatar,
        });

        let transport = SessionSyncTransport(&s);
        let outcome = MessageSyncPipeline::refresh_threads(
            &transport,
            SyncRefreshContext {
                store: &self.store,
                cursor_gate: &self.cursor_gate,
                poll_state: &self.poll_state,
                known_threads: &self.known_threads,
                uin: &uin,
                send2me_id: &send2me_id,
                now_unix: unix_now(),
                reload_poll_state_always: true,
            },
            |_| {},
        )
        .await;
        if !outcome.stale_epoch
            && self
                .apply_sync_control_effects(
                    &s,
                    &uin,
                    bootstrap_epoch,
                    super::threads::prefs::SyncControlEffects {
                        sync_hidden_snapshot: true,
                        sync_archived_snapshot: true,
                        aliases: outcome.aliases,
                        pinned: outcome.pinned,
                        pinned_events: outcome.pinned_events,
                        hidden_chat_events: outcome.hidden_chat_events,
                        archived_chat_events: outcome.archived_chat_events,
                        mutes: outcome.mutes,
                        mute_events: outcome.mute_events,
                        sync_controls: outcome.sync_controls,
                        ..Default::default()
                    },
                )
                .await
        {
            self.emit(CoreEvent::ThreadsUpdated(outcome.threads));
        }

        if !self.sink.is_headless() {
            let engine_kw = Arc::clone(self);
            let mut account_rx = self.lifecycle.account_rx();
            self.lifecycle.spawn_account(async move {
                tokio::select! {
                    _ = wait_cancelled(&mut account_rx) => {}
                    _ = engine_kw.prefetch_stickers_for_session(&s, &uin, bootstrap_epoch) => {}
                }
                tokio::select! {
                    _ = wait_cancelled(&mut account_rx) => {}
                    _ = engine_kw.sync_conversation_labels_for_session(&s, &uin, bootstrap_epoch) => {}
                }
                tokio::select! {
                    _ = wait_cancelled(&mut account_rx) => {}
                    _ = engine_kw.sync_quick_messages_for_session(&s, &uin, bootstrap_epoch) => {}
                }
            });
        }
    }

    pub async fn logout(&self) {
        let cur_uin = {
            let s = self.lock_session();
            s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default()
        };
        let logout_epoch = self.teardown_account_state(TeardownKind::Logout).await;
        if !cur_uin.is_empty() {
            self.save_account_snapshot_async(cur_uin, "auth").await;
        }
        if !self.store.matches_account_epoch("", logout_epoch) {
            return;
        }
        self.cleanup_legacy_artifacts(LegacyCleanupMode::AllWithSession)
            .await;
        if !self.store.matches_account_epoch("", logout_epoch) {
            return;
        }
        let logout_snap = {
            let mut s = self.lock_session();
            s.logout();
            s.clone()
        };
        self.persist_device_identity_snapshot(logout_snap, "save device identity on logout")
            .await;
        if !self.store.matches_account_epoch("", logout_epoch) {
            return;
        }
        self.emit(CoreEvent::LoggedOut);
    }

    pub async fn switch_account(self: &Arc<Self>, target_uin: &str) {
        let valid_target = match alolite_common::data_dir::validate_account_id(target_uin) {
            Ok(id) => id,
            Err(e) => {
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Lỗi chuyển tài khoản: {e}"
                )));
                return;
            }
        };
        let target_session_path = self.paths.account_session_file(valid_target);
        let exists = tokio::task::spawn_blocking(move || target_session_path.exists())
            .await
            .unwrap_or(false);
        if !exists {
            self.emit(CoreEvent::StatusUpdate(format!(
                "Lỗi chuyển tài khoản: Không tìm thấy dữ liệu phiên của tài khoản {valid_target}"
            )));
            return;
        }
        self.teardown_account_state(TeardownKind::SwitchAccount)
            .await;

        let cur_uin = {
            let s = self.lock_session();
            s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default()
        };
        let paths = self.paths.clone();
        let target_owned = valid_target.to_string();
        let switch_res =
            tokio::task::spawn_blocking(move || switch_to_account(&paths, &cur_uin, &target_owned))
                .await;
        match switch_res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Lỗi chuyển tài khoản: {e}"
                )));
                return;
            }
            Err(e) => {
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Lỗi chuyển tài khoản: {e}"
                )));
                return;
            }
        }

        let load_snap = self.session_snapshot();
        let session_path = self.paths.session_file();
        let load_res = tokio::task::spawn_blocking(move || {
            let mut s = load_snap;
            let res = s.load_from_file(session_path);
            (s, res)
        })
        .await;
        let (loaded, uin, name, avatar) = match load_res {
            Ok((s_loaded, Ok(()))) => {
                let uin = s_loaded
                    .login
                    .as_ref()
                    .map(|l| l.uin.clone())
                    .unwrap_or_default();
                let name = s_loaded
                    .login
                    .as_ref()
                    .map(|l| l.display_name.clone())
                    .unwrap_or_default();
                let ava = s_loaded
                    .login
                    .as_ref()
                    .and_then(|l| (!l.avatar.is_empty()).then(|| l.avatar.clone()));
                {
                    let mut s = self.lock_session();
                    *s = s_loaded;
                }
                (true, uin, name, ava)
            }
            Ok((_, Err(err))) => {
                alolite_common::logger::log_error(
                    "auth",
                    &format!("switch_account load_from_file: {err}"),
                );
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không thể giải mã phiên tài khoản từ OS Keyring: {err}"
                )));
                (false, String::new(), String::new(), None)
            }
            Err(err) => {
                alolite_common::logger::log_error("auth", &format!("switch_account join: {err}"));
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không thể nạp phiên tài khoản: {err}"
                )));
                (false, String::new(), String::new(), None)
            }
        };
        if loaded && !uin.is_empty() {
            self.switch_account_settings(&uin);
            let switch_epoch = self.store.switch_account(&uin);
            let snapshot = self.session_snapshot();
            let verified =
                snapshot.has_live_credentials() && snapshot.session_status().await.is_valid();
            if !self.store.matches_account_epoch(&uin, switch_epoch) {
                return;
            }
            self.set_session_verified(verified);
            let (threads, saved_ps) = self.store.hydrate_account_threads(&uin, 50).await;
            if !self.store.matches_account_epoch(&uin, switch_epoch) {
                return;
            }
            {
                let mut ps = self.poll_state.lock().await;
                *ps = saved_ps.unwrap_or_default();
            }
            self.set_known_threads_from_threads(&threads);
            let sync_uin = uin.clone();
            self.emit(CoreEvent::AccountSwitched {
                uin,
                name,
                avatar,
                threads,
                contact_aliases: self.contact_aliases_snapshot(),
            });
            let hydrated_qm = self
                .hydrate_quick_messages_local(&sync_uin, switch_epoch)
                .await;
            if self.store.matches_account_epoch(&sync_uin, switch_epoch) {
                self.emit(CoreEvent::QuickMessagesSynced(hydrated_qm));
            }
            if verified {
                let engine = Arc::clone(self);
                let mut account_rx = self.lifecycle.account_rx();
                self.lifecycle.spawn_account(async move {
                    tokio::select! {
                        _ = wait_cancelled(&mut account_rx) => {}
                        _ = engine.refresh_threads(false) => {}
                    }
                    tokio::select! {
                        _ = wait_cancelled(&mut account_rx) => {}
                        _ = engine.sync_conversation_labels_for_session(
                            &snapshot,
                            &sync_uin,
                            switch_epoch,
                        ) => {}
                    }
                    tokio::select! {
                        _ = wait_cancelled(&mut account_rx) => {}
                        _ = engine.sync_quick_messages_for_session(
                            &snapshot,
                            &sync_uin,
                            switch_epoch,
                        ) => {}
                    }
                });
            }
        }
    }

    pub async fn wipe_local_data(&self) {
        self.teardown_account_state(TeardownKind::WipeLocalData)
            .await;
        self.store.wipe_local_data().await;
        self.rendered_media.clear();
        let paths = self.paths.clone();
        let cas_cache = Arc::clone(self.media_pipeline.cache());
        if let Err(err) = tokio::task::spawn_blocking(move || {
            cleanup_legacy_artifacts_blocking(&paths, LegacyCleanupMode::LegacyDbAndCache);
            cas_cache.clear();
        })
        .await
        {
            alolite_common::logger::log_error(
                "auth",
                &format!("wipe_local_data cleanup join: {err}"),
            );
        }
        self.emit(CoreEvent::LocalDataWiped);
    }

    pub async fn reset_app_data(&self) {
        self.teardown_account_state(TeardownKind::Logout).await;
        self.store.reset_all_data().await;
        self.rendered_media.clear();
        {
            let mut s = self.lock_session();
            s.logout();
            s.known_uids.clear();
            s.domains = Default::default();
        }
        let paths = self.paths.clone();
        let cas_cache = Arc::clone(self.media_pipeline.cache());
        if let Err(err) = tokio::task::spawn_blocking(move || {
            cleanup_all_app_data_blocking(&paths);
            cas_cache.clear();
        })
        .await
        {
            alolite_common::logger::log_error(
                "auth",
                &format!("reset_app_data cleanup join: {err}"),
            );
        }
        self.switch_account_settings("");
        self.emit(CoreEvent::AppDataReset);
    }

    pub async fn add_new_account(self: &Arc<Self>) {
        self.logout().await;
        self.request_qr().await;
    }

    pub async fn list_saved_accounts(&self) -> Vec<AccountProfile> {
        let cur_uin = {
            let s = self.lock_session();
            s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default()
        };
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || svc_list_saved_accounts(&paths, &cur_uin))
            .await
            .unwrap_or_default()
    }

    pub async fn delete_saved_account(&self, uin: &str) -> anyhow::Result<()> {
        let valid_uin = alolite_common::data_dir::validate_account_id(uin)?.to_string();
        let is_active = {
            let s = self.lock_session();
            let sess_uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
            sess_uin == valid_uin || self.store.active_uin() == valid_uin
        };
        if is_active {
            self.teardown_account_state(TeardownKind::Logout).await;
            {
                let mut s = self.lock_session();
                s.logout();
            }
        }
        let store = self.store.clone();
        let paths = self.paths.clone();
        let res = tokio::task::spawn_blocking(move || {
            store.invalidate_pool_for_uin_blocking(&valid_uin);
            svc_delete_saved_account(&paths, &valid_uin)
        })
        .await
        .map_err(|e| anyhow::anyhow!("delete saved account task failed: {e}"))?;
        if is_active && res.is_ok() {
            self.emit(CoreEvent::LoggedOut);
        }
        res
    }
}
