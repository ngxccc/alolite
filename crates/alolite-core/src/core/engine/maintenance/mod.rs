use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

mod diagnostics;

use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::{
    detect_inline_video_support, embedded_app_logo_data_url, CoreBootstrapSnapshot, PinnedPackMeta,
};
use crate::core::settings::AppSettings;
use crate::core::stickers::{
    builtin_pack_stickers, load_custom_sticker_packs, FEATURED_PACK_TABS, ONION_STICKERS,
    POPULAR_STICKERS,
};
use alolite_common::clock::unix_now;
use alolite_services::updater::{
    apply_github_release_update, fetch_github_latest_release, notify_os_new_update,
    UpdateCheckResult,
};
use alolite_storage::MessageStore;
use diagnostics::not_logged_in_dto;

#[derive(Default)]
pub(super) struct UpdateCoordinator {
    last_notified_version: Option<String>,
    last_auto_install_version: Option<String>,
}

impl UpdateCoordinator {
    pub(super) fn should_notify(&mut self, version: &str) -> bool {
        if self.last_notified_version.as_deref() == Some(version) {
            return false;
        }
        self.last_notified_version = Some(version.to_string());
        true
    }

    pub(super) fn should_auto_install(&mut self, version: &str) -> bool {
        if self.last_auto_install_version.as_deref() == Some(version) {
            return false;
        }
        self.last_auto_install_version = Some(version.to_string());
        true
    }
}

struct UpdateDownloadGuard {
    flag: Arc<std::sync::atomic::AtomicBool>,
}

impl UpdateDownloadGuard {
    fn try_acquire(flag: &Arc<std::sync::atomic::AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self {
                flag: Arc::clone(flag),
            })
    }
}

impl Drop for UpdateDownloadGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

impl CoreEngine {
    pub async fn check_for_updates(&self, silent: bool) {
        let res = fetch_github_latest_release().await;
        self.handle_update_check_result(res, silent).await;
    }

    pub(super) async fn handle_update_check_result(
        &self,
        res: Result<UpdateCheckResult, String>,
        silent: bool,
    ) {
        let auto_action = match &res {
            Ok(info) if silent && info.has_update => {
                let settings = self.settings();
                let mut coord = self
                    .update_coordinator
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if !self.sink.is_headless() && coord.should_notify(&info.latest_version) {
                    notify_os_new_update(
                        &info.latest_version,
                        &info.current_version,
                        &info.release_title,
                    );
                }
                if settings.auto_install_updates && coord.should_auto_install(&info.latest_version)
                {
                    match (info.download_url.clone(), info.asset_name.clone()) {
                        (Some(url), Some(asset)) if !url.is_empty() && !asset.is_empty() => Some((
                            url,
                            asset,
                            info.latest_version.clone(),
                            info.expected_sha256.clone(),
                        )),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => None,
        };

        self.emit(CoreEvent::UpdateCheckFinished {
            result: res,
            silent,
        });

        if let Some((url, asset, target_version, expected_sha256)) = auto_action {
            self.download_and_apply_update(url, asset, target_version, expected_sha256)
                .await;
        }
    }

    pub async fn download_and_apply_update(
        &self,
        download_url: String,
        asset_name: String,
        target_version: String,
        expected_sha256: Option<String>,
    ) {
        let Some(_download_guard) = UpdateDownloadGuard::try_acquire(&self.update_downloading)
        else {
            return;
        };
        self.emit(CoreEvent::UpdateDownloadStatus {
            downloading: true,
            message: format!("Đang tải bản cập nhật v{target_version}…"),
            phase: crate::core::ipc::UpdateDownloadPhase::Downloading,
        });
        let sink = Arc::clone(&self.sink);
        match apply_github_release_update(
            &download_url,
            &asset_name,
            &target_version,
            expected_sha256.as_deref(),
            |downloaded, total| {
                sink.emit(CoreEvent::UpdateDownloadProgress { downloaded, total });
            },
        )
        .await
        {
            Ok(restarting) => {
                if restarting {
                    self.emit(CoreEvent::UpdateAppliedAndRestarting(target_version));
                } else {
                    self.emit(CoreEvent::UpdateDownloadStatus {
                        downloading: false,
                        message: format!(
                            "Đã tải và mở bộ cài đặt {asset_name} (v{target_version})"
                        ),
                        phase: crate::core::ipc::UpdateDownloadPhase::Completed,
                    });
                }
            }
            Err(e) => {
                self.emit(CoreEvent::UpdateDownloadStatus {
                    downloading: false,
                    message: format!("Lỗi cập nhật: {e}"),
                    phase: crate::core::ipc::UpdateDownloadPhase::Failed,
                });
            }
        }
    }

    pub async fn bootstrap_snapshot(&self) -> CoreBootstrapSnapshot {
        if self.settings.persists_to_disk() {
            self.load_startup_session().await;
        }
        let settings = self.settings();
        let privacy = std::sync::Arc::clone(&self.lock_session().privacy);
        settings.apply_privacy_blockers(&privacy);
        self.apply_call_audio_settings(&settings);

        let (logged_in, uin, display_name, avatar, send2me_id) = {
            let s = self.lock_session();
            // Authenticated endpoints need the cookie plus the AES key; a snapshot holding
            // only `login` cannot work, so it must not unlock the chat UI.
            let logged_in = s.has_live_credentials() && !s.is_expired_marked();
            let (uin, display_name, avatar, send2me_id) = s
                .login
                .as_ref()
                .map(|l| {
                    (
                        l.uin.clone(),
                        l.display_name.clone(),
                        (!l.avatar.is_empty()).then_some(l.avatar.clone()),
                        l.send2me_id.clone(),
                    )
                })
                .unwrap_or_default();
            (logged_in, uin, display_name, avatar, send2me_id)
        };
        let start_epoch = self.store.current_epoch();

        let paths_for_accounts = self.paths.clone();
        let uin_for_accounts = uin.clone();
        let custom_stickers_path = self.paths.custom_stickers_file();
        let aux_fut = tokio::task::spawn_blocking(move || {
            let accounts = alolite_services::account_manager::list_saved_accounts(
                &paths_for_accounts,
                &uin_for_accounts,
            );
            let packs = load_custom_sticker_packs(custom_stickers_path);
            let video_cap = detect_inline_video_support();
            (accounts, packs, video_cap)
        });
        let threads_fut = async {
            if logged_in {
                self.list_threads(MessageStore::PRELOAD_MSGS).await
            } else {
                Vec::new()
            }
        };
        let quick_messages_fut = async {
            if logged_in {
                self.hydrate_quick_messages_local(&uin, start_epoch).await
            } else {
                alolite_protocol::business::QuickMessagesSnapshot::default()
            }
        };
        let (mut threads, aux_res, quick_messages) =
            tokio::join!(threads_fut, aux_fut, quick_messages_fut);
        let (saved_accounts, custom_packs, (inline_video_supported, inline_video_reason)) =
            aux_res.unwrap_or_else(|_| (Vec::new(), Vec::new(), (true, None)));

        if logged_in && !threads.is_empty() {
            self.apply_cached_aliases_to_threads(&mut threads, &send2me_id);
        }
        super::threads::prefs::project_thread_presentation(
            &mut threads,
            &settings,
            &send2me_id,
            unix_now(),
        );
        alolite_protocol::messaging::threads::deduplicate_threads(&mut threads, None);
        if logged_in {
            self.spawn_bootstrap_enrichment(
                &uin,
                start_epoch,
                avatar.is_none(),
                &send2me_id,
                &threads,
            );
        }
        self.set_known_threads(
            threads
                .iter()
                .map(|t| (t.id.clone(), t.name.clone(), t.is_group))
                .collect(),
        );

        let db_path = self
            .store
            .db_path_for_uin(&uin)
            .to_string_lossy()
            .into_owned();
        let popular_stickers = POPULAR_STICKERS.iter().map(|p| p.to_item()).collect();
        let onion_stickers = ONION_STICKERS.iter().map(|p| p.to_item()).collect();
        let mut pinned_packs = Vec::with_capacity(custom_packs.len() + FEATURED_PACK_TABS.len());
        for custom in &custom_packs {
            if let Some(items) = builtin_pack_stickers(custom.cate_id, &custom_packs) {
                pinned_packs.push(PinnedPackMeta {
                    cate_id: custom.cate_id,
                    name: custom.name.clone(),
                    items,
                });
            }
        }
        for &(cid, title) in FEATURED_PACK_TABS {
            if pinned_packs.iter().any(|p| p.cate_id == cid) {
                continue;
            }
            if let Some(items) = builtin_pack_stickers(cid, &custom_packs) {
                pinned_packs.push(PinnedPackMeta {
                    cate_id: cid,
                    name: title.to_string(),
                    items,
                });
            }
        }
        let (voice_call_supported, voice_call_reason) = alolite_call_media::voice_call_capability();

        CoreBootstrapSnapshot {
            app_version: env!("CARGO_PKG_VERSION"),
            dev_mode: alolite_common::logger::is_dev_mode(),
            logged_in,
            uin,
            display_name,
            avatar,
            threads,
            contact_aliases: self.contact_aliases_snapshot(),
            conversation_labels: self.conversation_labels_snapshot(),
            quick_messages,
            settings,
            saved_accounts,
            popular_stickers,
            onion_stickers,
            pinned_packs,
            app_logo_data_url: embedded_app_logo_data_url(),
            active_db_path: db_path,
            sync_running: self.sync_state.cloud_running.load(Ordering::Relaxed),
            phone_sync_running: self.sync_state.phone_running.load(Ordering::Relaxed),
            inline_video_supported,
            inline_video_reason,
            voice_call_supported,
            voice_call_reason,
        }
    }

    fn spawn_bootstrap_enrichment(
        &self,
        uin: &str,
        start_epoch: u64,
        needs_profile_sync: bool,
        send2me_id: &str,
        threads: &[alolite_protocol::messaging::Thread],
    ) {
        if self.lifecycle.is_shutdown() {
            return;
        }
        let mut unresolved: Vec<alolite_protocol::messaging::Thread> = threads
            .iter()
            .filter(|t| {
                alolite_protocol::messaging::threads::is_generic_thread_name(&t.name)
                    || t.avatar.as_deref().unwrap_or("").is_empty()
                    || (t.is_group
                        && (t.presentation.member_count.is_none()
                            || t.presentation.members.is_empty()))
            })
            .cloned()
            .collect();
        if !needs_profile_sync && unresolved.is_empty() {
            return;
        }
        let mut s_probe = self.session_snapshot();
        let start_sek = s_probe.zpw_sek.clone();
        let uin_owned = uin.to_string();
        let session_arc = Arc::clone(&self.session);
        let store = self.store.clone();
        let sink = Arc::clone(&self.sink);
        let paths = self.paths.clone();
        let aliases_snap = self.contact_aliases_snapshot();
        let send2me_owned = send2me_id.to_string();
        let mut account_rx = self.lifecycle.account_rx();

        self.lifecycle.spawn_account(async move {
            if needs_profile_sync {
                let synced = tokio::select! {
                    _ = super::lifecycle::wait_cancelled(&mut account_rx) => return,
                    res = s_probe.sync_profile_me() => res,
                };
                if let Some((uid, name)) = synced {
                    let synced_avatar = s_probe
                        .login
                        .as_ref()
                        .map(|l| l.avatar.clone())
                        .filter(|a| !a.is_empty());
                    let (updated_ava, session_snap) = {
                        let mut sl = session_arc
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if sl.zpw_sek == start_sek
                            && store.matches_account_epoch(&uin_owned, start_epoch)
                            && (uid == uin_owned || uin_owned.is_empty())
                        {
                            let out = super::threads::apply_synced_profile(
                                &mut sl,
                                &uid,
                                &name,
                                synced_avatar.as_deref(),
                            );
                            (out, Some(sl.clone()))
                        } else {
                            (None, None)
                        }
                    };
                    if let Some(snap) = session_snap {
                        let session_file = paths.session_file();
                        let paths_acc = paths.clone();
                        let uid_acc = uid.clone();
                        if let Err(err) = tokio::task::spawn_blocking(move || {
                            if let Err(err) = snap.save_to_file(&session_file) {
                                alolite_common::logger::log_error(
                                    "core::bootstrap_enrichment",
                                    &format!("save_to_file after profile sync: {err}"),
                                );
                            }
                            if let Err(err) = alolite_services::account_manager::save_current_account_snapshot(
                                &paths_acc,
                                &uid_acc,
                            ) {
                                alolite_common::logger::log_error(
                                    "core::bootstrap_enrichment",
                                    &format!("save_account_snapshot: {err}"),
                                );
                            }
                        })
                        .await
                        {
                            alolite_common::logger::log_error(
                                "core::bootstrap_enrichment",
                                &format!("persist profile join: {err}"),
                            );
                        }
                        if store.matches_account_epoch(&uin_owned, start_epoch) {
                            sink.emit(CoreEvent::LoginSuccess {
                                name,
                                uin: uid,
                                avatar: updated_ava,
                            });
                        }
                    }
                }
            }

            if !unresolved.is_empty() && store.matches_account_epoch(&uin_owned, start_epoch) {
                tokio::select! {
                    _ = super::lifecycle::wait_cancelled(&mut account_rx) => return,
                    _ = alolite_protocol::social::groups::resolve_thread_names(&s_probe, &mut unresolved) => {}
                }
                if !store.matches_account_epoch(&uin_owned, start_epoch) {
                    return;
                }
                if !aliases_snap.is_empty() {
                    alolite_protocol::social::aliases::apply_contact_aliases_to_threads(
                        &mut unresolved,
                        &aliases_snap,
                        &send2me_owned,
                    );
                }
                if let Err(super::store_handle::StoreError::Storage(err)) = store
                    .persist_resolved_names_subset_for(&uin_owned, start_epoch, unresolved.clone())
                    .await
                {
                    alolite_common::logger::log_error(
                        "core::bootstrap_enrichment",
                        &format!("persist_resolved_names_subset_for: {err}"),
                    );
                }
                if store.matches_account_epoch(&uin_owned, start_epoch) {
                    sink.emit(CoreEvent::ThreadsUpdated(unresolved));
                }
            }
        });
    }

    /// Loads persisted local threads and settings for host controllers (tray/notifications)
    /// without performing network I/O so startup pre-seeding can run before background loops.
    pub async fn initial_host_seed(
        &self,
    ) -> (Vec<alolite_protocol::messaging::Thread>, AppSettings) {
        if self.settings.persists_to_disk() {
            self.load_startup_session().await;
        }
        let settings = self.settings();
        let (logged_in, send2me_id) = {
            let s = self.lock_session();
            let logged_in = s.has_live_credentials() && !s.is_expired_marked();
            let send2me_id = s
                .login
                .as_ref()
                .map(|l| l.send2me_id.clone())
                .unwrap_or_default();
            (logged_in, send2me_id)
        };
        let mut threads = if logged_in {
            self.list_threads(MessageStore::PRELOAD_MSGS).await
        } else {
            Vec::new()
        };
        super::threads::prefs::project_thread_presentation(
            &mut threads,
            &settings,
            &send2me_id,
            unix_now(),
        );
        alolite_protocol::messaging::threads::deduplicate_threads(&mut threads, None);
        (threads, settings)
    }

    pub fn save_settings(&self, settings: AppSettings) -> AppSettings {
        let privacy = std::sync::Arc::clone(&self.lock_session().privacy);
        settings.apply_privacy_blockers(&privacy);
        self.apply_call_audio_settings(&settings);
        let saved = self.update_settings_with(|current| *current = settings);
        self.store
            .set_preserve_recalled(saved.preserve_recalled_messages);
        self.emit(CoreEvent::SettingsUpdated(saved.clone()));
        saved
    }

    pub fn set_notifications_enabled(&self, enabled: bool) -> AppSettings {
        let updated = self.update_settings_with(|current| {
            current.enable_notifications = enabled;
        });
        self.emit(CoreEvent::SettingsUpdated(updated.clone()));
        updated
    }

    pub async fn fetch_account_settings(
        &self,
    ) -> std::result::Result<
        alolite_protocol::session::AccountPrivacySettings,
        crate::core::ipc::CoreErrorDto,
    > {
        let session = self.session_snapshot();
        if !session.has_live_credentials() {
            return Err(not_logged_in_dto());
        }
        let remote = session
            .fetch_account_settings()
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)?;
        if let Some(updated) = self
            .settings
            .update_if_changed(|current| current.apply_account_privacy_settings(&remote))
        {
            let privacy = std::sync::Arc::clone(&self.lock_session().privacy);
            updated.apply_privacy_blockers(&privacy);
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
        Ok(remote)
    }

    pub async fn update_account_privacy_setting(
        &self,
        patch: alolite_protocol::session::AccountPrivacyPatch,
    ) -> std::result::Result<AppSettings, crate::core::ipc::CoreErrorDto> {
        let session = self.session_snapshot();
        if !session.has_live_credentials() {
            return Err(not_logged_in_dto());
        }
        session
            .update_account_settings(&patch)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)?;
        let saved = self.update_settings_with(|current| {
            current.apply_account_privacy_patch(&patch);
        });
        let privacy = std::sync::Arc::clone(&self.lock_session().privacy);
        saved.apply_privacy_blockers(&privacy);
        self.emit(CoreEvent::SettingsUpdated(saved.clone()));
        Ok(saved)
    }

    pub async fn update_two_factor_setting(
        &self,
        enabled: bool,
        otp: Option<String>,
    ) -> std::result::Result<
        alolite_protocol::session::TwoFactorUpdateOutcome,
        crate::core::ipc::CoreErrorDto,
    > {
        let session = self.session_snapshot();
        if !session.has_live_credentials() {
            return Err(not_logged_in_dto());
        }
        session
            .update_two_factor_setting(enabled, otp.as_deref())
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)
    }

    pub async fn export_custom_stickers_template(&self) -> std::result::Result<String, String> {
        let dest = self.paths.custom_stickers_file();
        tokio::task::spawn_blocking(move || {
            crate::core::stickers::export_custom_stickers_template(&dest)
                .map(|_| dest.display().to_string())
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn fetch_recent_searches(
        &self,
        version: i64,
    ) -> std::result::Result<
        alolite_protocol::social::RecentSearchState,
        crate::core::ipc::CoreErrorDto,
    > {
        let session = self.session_snapshot();
        if !session.has_live_credentials() {
            return Err(not_logged_in_dto());
        }
        alolite_protocol::social::recent_search::fetch_recent_searches(&session, version)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)
    }

    pub async fn update_recent_searches(
        &self,
        items: Vec<alolite_protocol::social::RecentSearchEntry>,
        version: i64,
    ) -> std::result::Result<
        alolite_protocol::social::RecentSearchState,
        crate::core::ipc::CoreErrorDto,
    > {
        let session = self.session_snapshot();
        if !session.has_live_credentials() {
            return Err(not_logged_in_dto());
        }
        alolite_protocol::social::recent_search::update_recent_searches(&session, &items, version)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)
    }

    pub async fn open_path_in_os(
        &self,
        path: PathBuf,
    ) -> std::result::Result<(), crate::core::ipc::CoreErrorDto> {
        tokio::task::spawn_blocking(move || {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort directory creation before OS opener reports path errors"
            )]
            let _ = std::fs::create_dir_all(&path);
            #[cfg(target_os = "windows")]
            let mut cmd = {
                let mut c = std::process::Command::new("explorer");
                c.arg(&path);
                c
            };
            #[cfg(target_os = "macos")]
            let mut cmd = {
                let mut c = std::process::Command::new("open");
                c.arg(&path);
                c
            };
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            let mut cmd = {
                let mut c = std::process::Command::new("xdg-open");
                c.arg(&path);
                c
            };
            cmd.spawn()
                .map(|_| ())
                .map_err(|e| crate::core::ipc::CoreErrorDto::internal(e.to_string()))
        })
        .await
        .map_err(|e| crate::core::ipc::CoreErrorDto::internal(e.to_string()))?
    }
}

#[cfg(test)]
mod updater_coordinator_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn coordinator_deduplicates_notifications_and_auto_install_per_version() {
        let mut coord = UpdateCoordinator::default();
        assert!(coord.should_notify("0.7.0"));
        assert!(!coord.should_notify("0.7.0"));
        assert!(coord.should_notify("0.8.0"));

        assert!(coord.should_auto_install("0.7.0"));
        assert!(!coord.should_auto_install("0.7.0"));
        assert!(coord.should_auto_install("0.8.0"));
    }

    #[test]
    fn download_guard_blocks_concurrent_acquisition_and_releases_on_drop() {
        let flag = Arc::new(AtomicBool::new(false));
        let first = UpdateDownloadGuard::try_acquire(&flag);
        assert!(first.is_some());
        assert!(UpdateDownloadGuard::try_acquire(&flag).is_none());
        drop(first);
        assert!(UpdateDownloadGuard::try_acquire(&flag).is_some());
    }
}
