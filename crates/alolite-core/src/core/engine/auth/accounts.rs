//! Account teardown, session expiry handling, switching, wipe, and saved-account management.

use std::sync::Arc;
use std::time::Duration;

use super::super::lifecycle::wait_cancelled;
use super::super::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_common::data_dir::AppPaths;
use alolite_protocol::messaging::polling::PollState;
use alolite_protocol::session::SessionStatus;
use alolite_services::account_manager::{
    delete_saved_account as svc_delete_saved_account,
    list_saved_accounts as svc_list_saved_accounts, switch_to_account, AccountProfile,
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
        super::super::store_handle::remove_db_and_sidecars(&paths.legacy_history_db());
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

impl CoreEngine {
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

    pub(in crate::core::engine) async fn handle_expired_session_for_epoch(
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

    pub(in crate::core::engine) async fn handle_rpc_expiry_if_needed(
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
