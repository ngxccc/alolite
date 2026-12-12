use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::{
    detect_inline_video_support, embedded_app_logo_data_url, CoreBootstrapSnapshot, DevCryptoInfo,
    DevDiagnosticsSnapshot, ImportSummaryDto, PinnedPackMeta,
};
use crate::core::settings::AppSettings;
use crate::core::stickers::{
    builtin_pack_stickers, load_custom_sticker_packs, FEATURED_PACK_TABS, ONION_STICKERS,
    POPULAR_STICKERS,
};
use alolite_common::clock::unix_now;
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use alolite_services::updater::{
    apply_github_release_update, fetch_github_latest_release, notify_os_new_update,
    UpdateCheckResult,
};
use alolite_storage::MessageStore;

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

    pub async fn export_diagnostic_report(&self) -> std::result::Result<String, String> {
        alolite_common::logger::flush_log_file();
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || build_diagnostic_report(&paths))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn open_diagnostics_dir(
        &self,
    ) -> std::result::Result<(), crate::core::ipc::CoreErrorDto> {
        self.open_path_in_os(self.paths.diagnostics_dir()).await
    }

    pub async fn open_logs_dir(&self) -> std::result::Result<(), crate::core::ipc::CoreErrorDto> {
        let dir = self.paths.logs_dir();
        let dir_to_create = dir.clone();
        tokio::task::spawn_blocking(move || std::fs::create_dir_all(&dir_to_create))
            .await
            .map_err(|e| crate::core::ipc::CoreErrorDto::internal(e.to_string()))?
            .map_err(|e| crate::core::ipc::CoreErrorDto::internal(e.to_string()))?;
        self.open_path_in_os(dir).await
    }

    pub async fn preview_log_cleanup(
        &self,
        req: alolite_common::logger::LogCleanupRequest,
    ) -> std::result::Result<alolite_common::logger::LogCleanupSummary, String> {
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || {
            alolite_common::logger::preview_log_cleanup(&paths, &req)
        })
        .await
        .map_err(|e| e.to_string())
    }

    pub async fn clear_logs(
        &self,
        req: alolite_common::logger::LogCleanupRequest,
    ) -> std::result::Result<alolite_common::logger::LogCleanupSummary, String> {
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || {
            alolite_common::logger::execute_log_cleanup(&paths, &req)
        })
        .await
        .map_err(|e| e.to_string())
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

    pub async fn import_zl_zip_backup(
        &self,
        archive_path: PathBuf,
    ) -> std::result::Result<
        super::zl_zip_importer::ZlZipImportReport,
        crate::core::ipc::CoreErrorDto,
    > {
        if !archive_path.is_file() {
            return Err(crate::core::ipc::CoreErrorDto::from_anyhow(
                TypedCoreError::with_reason(
                    CoreErrorCode::NotFound,
                    CoreErrorReason::BackupArchiveNotFound,
                    format!("backup archive not found: {}", archive_path.display()),
                )
                .with_param("path", archive_path.display())
                .into(),
            ));
        }
        let (uid, dkey) = {
            let s = self.lock_session();
            let uid = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
            let dkey = s.backup_dkey().unwrap_or_default().to_string();
            (uid, dkey)
        };
        if uid.is_empty() || dkey.is_empty() {
            return Err(not_logged_in_dto());
        }
        let opts = super::zl_zip_importer::ZlZipImportOptions {
            uid,
            dkey,
            media_cas_dir: self.paths.media_cas_dir(),
            allowed_group_ids: None,
            version_override: None,
        };
        let report = self
            .store
            .import_zl_zip_backup(archive_path, opts)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)?;

        let threads = self.list_threads(MessageStore::PRELOAD_MSGS).await;
        self.emit(CoreEvent::ThreadsUpdated(threads));
        if report.media_restored > 0 {
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đã nhập {} tin nhắn từ {} hội thoại và khôi phục {} tệp media!",
                report.messages_imported, report.threads_imported, report.media_restored
            )));
        } else {
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đã nhập thành công {} tin nhắn từ {} hội thoại!",
                report.messages_imported, report.threads_imported
            )));
        }
        Ok(report)
    }

    pub async fn import_history_from_path(
        &self,
        src_path: PathBuf,
    ) -> std::result::Result<ImportSummaryDto, crate::core::ipc::CoreErrorDto> {
        if !src_path.exists() {
            return Err(crate::core::ipc::CoreErrorDto::from_anyhow(
                TypedCoreError::with_reason(
                    CoreErrorCode::NotFound,
                    CoreErrorReason::ImportPathNotFound,
                    format!("import path not found: {}", src_path.display()),
                )
                .with_param("path", src_path.display())
                .into(),
            ));
        }
        let src_display = src_path.display().to_string();
        if is_zl_zip_backup_file(&src_path) {
            let report = self.import_zl_zip_backup(src_path).await?;
            return Ok(ImportSummaryDto {
                threads_imported: report.threads_imported,
                messages_imported: report.messages_imported,
                source_path: src_display,
            });
        }
        let report = self
            .store
            .import_history_from_path(src_path)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)?;

        let threads = self.list_threads(MessageStore::PRELOAD_MSGS).await;
        self.emit(CoreEvent::ThreadsUpdated(threads));
        let dto = ImportSummaryDto {
            threads_imported: report.threads_imported,
            messages_imported: report.messages_imported,
            source_path: src_display,
        };
        self.emit(CoreEvent::StatusUpdate(format!(
            "Đã nhập thành công {} tin nhắn từ {} hội thoại!",
            dto.messages_imported, dto.threads_imported
        )));
        Ok(dto)
    }

    pub async fn auto_detect_and_import_history(
        &self,
    ) -> std::result::Result<ImportSummaryDto, crate::core::ipc::CoreErrorDto> {
        for cand in zalo_history_candidates() {
            if cand.exists() {
                return self.import_history_from_path(cand).await;
            }
        }
        Err(crate::core::ipc::CoreErrorDto::from_anyhow(
            TypedCoreError::with_reason(
                CoreErrorCode::NotFound,
                CoreErrorReason::DefaultZaloDirNotFound,
                "default Zalo directory not found",
            )
            .into(),
        ))
    }

    pub fn dev_diagnostics(&self) -> DevDiagnosticsSnapshot {
        DevDiagnosticsSnapshot {
            dev_mode: alolite_common::logger::is_dev_mode(),
            logs: alolite_common::logger::get_entries(),
            findings: alolite_common::logger::scan_logs(),
            crypto: DevCryptoInfo {
                zpw_ver: alolite_protocol::session::ZPW_VER,
                zpw_type: alolite_protocol::session::ZPW_TYPE,
                cipher_algo: "AES-128-CBC / AES-256-CBC (PKCS7, Zero IV)",
                sign_key_formula: "md5('zsecure' + tag + sorted_values)",
                param_cipher_key_len: alolite_protocol::param_cipher::PARAM_CIPHER_KEY.len(),
            },
        }
    }
}

fn not_logged_in_dto() -> crate::core::ipc::CoreErrorDto {
    crate::core::ipc::CoreErrorDto::from_anyhow(
        TypedCoreError::with_reason(
            CoreErrorCode::NotLoggedIn,
            CoreErrorReason::NotLoggedIn,
            "not logged in",
        )
        .into(),
    )
}

fn is_zl_zip_backup_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    lower.ends_with(".zl.zip") || lower.ends_with(".zip")
}

fn read_scrubbed_tail(path: &Path, max_bytes: usize) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let truncated = len > max_bytes as u64;
    if truncated {
        let offset = len.saturating_sub(max_bytes as u64);
        file.seek(SeekFrom::Start(offset)).ok()?;
    }
    let mut buf = Vec::with_capacity(max_bytes.min(len as usize));
    file.read_to_end(&mut buf).ok()?;
    let raw = String::from_utf8_lossy(&buf);
    let trimmed = if truncated {
        raw.split_once('\n').map_or(raw.as_ref(), |(_, rest)| rest)
    } else {
        raw.as_ref()
    };
    let scrubbed = alolite_common::logger::scrub_sensitive_log_text(trimmed);
    if scrubbed.trim().is_empty() {
        None
    } else {
        Some(scrubbed.into_owned())
    }
}

fn build_diagnostic_report(
    paths: &alolite_common::data_dir::AppPaths,
) -> std::result::Result<String, String> {
    let ts = unix_now();
    let instant = jiff::Timestamp::from_millisecond(ts.saturating_mul(1000)).unwrap_or_default();
    let dt = instant.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let utc_str = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
    );

    let mut report = String::new();
    report.push_str("=== AloLite Diagnostic Report ===\n");
    report.push_str(&format!("version: {}\n", env!("CARGO_PKG_VERSION")));
    report.push_str(&format!(
        "platform: {}/{}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    report.push_str(&format!("generated_utc: {utc_str}\n"));
    report.push_str(&format!(
        "dev_mode: {}\n",
        alolite_common::logger::is_dev_mode()
    ));
    report.push_str(&format!(
        "dropped_log_lines: {}\n\n",
        alolite_common::logger::dropped_log_lines()
    ));

    let mut candidates: Vec<(PathBuf, usize)> = Vec::new();
    let collect_newest =
        |out: &mut Vec<(PathBuf, usize)>, dir: PathBuf, limit: usize, max_bytes: usize| {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            let mut items: Vec<(PathBuf, std::time::SystemTime)> = entries
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if !e.file_type().ok()?.is_file() {
                        return None;
                    }
                    let mtime = e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    Some((p, mtime))
                })
                .collect();
            items.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.0.file_name().cmp(&a.0.file_name()))
            });
            for (p, _) in items.into_iter().take(limit).rev() {
                out.push((p, max_bytes));
            }
        };
    collect_newest(&mut candidates, paths.crash_logs_dir(), 2, 128 * 1024);
    if paths.legacy_crash_log_file().is_file() {
        candidates.push((paths.legacy_crash_log_file(), 128 * 1024));
    }
    collect_newest(&mut candidates, paths.app_logs_dir(), 2, 512 * 1024);
    let log_file = paths.app_log_file();
    let rotated_log = alolite_common::data_dir::AppPaths::rotated_log_file(&log_file);
    for (p, limit) in [
        (rotated_log, 256 * 1024),
        (log_file, 512 * 1024),
        (paths.legacy_app_log_files()[1].clone(), 256 * 1024),
        (paths.legacy_app_log_files()[0].clone(), 512 * 1024),
    ] {
        if p.is_file() {
            candidates.push((p, limit));
        }
    }

    let mut seen_canonical: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut sections = 0usize;
    for (path, max_bytes) in candidates {
        let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen_canonical.insert(key) {
            continue;
        }
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("diagnostic.log");
        if let Some(body) = read_scrubbed_tail(&path, max_bytes) {
            sections += 1;
            report.push_str(&format!("--- {label} ---\n"));
            report.push_str(&body);
            if !body.ends_with('\n') {
                report.push('\n');
            }
            report.push('\n');
        }
    }
    if sections == 0 {
        report.push_str("(Chưa có nhật ký lỗi hoặc sự cố nào được ghi nhận)\n");
    }

    let dest = paths
        .diagnostics_dir()
        .join(format!("alolite-diagnostics-{ts}.log"));
    alolite_common::data_dir::ensure_parent_dir(&dest).map_err(|e| e.to_string())?;
    alolite_common::data_dir::write_private_atomic(&dest, report.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(dest.display().to_string())
}

fn zalo_history_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut out = Vec::new();
        if let Some(app_data) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(app_data);
            out.push(p.join("ZaloData"));
            out.push(p.join("Zalo"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            out.push(PathBuf::from(local).join("ZaloPC"));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(profile);
            out.push(p.join(alolite_common::data_dir::LEGACY_HISTORY_DB_FILENAME));
            out.push(p.join(alolite_common::data_dir::THREADS_CACHE_FILENAME));
        }
        out
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let home_p = PathBuf::from(home);
        vec![
            home_p.join(".local/share/zalo"),
            home_p.join(".local/share/Zalo"),
            home_p.join(".config/zalo"),
            home_p.join(".config/Zalo"),
            home_p.join(".var/app/com.vng.zalo/data/zalo"),
            home_p.join(".var/app/com.vng.zalo/config/zalo"),
            home_p
                .join(".wine/drive_c/users")
                .join(std::env::var("USER").unwrap_or_default())
                .join("AppData/Roaming/Zalo"),
            home_p.join(alolite_common::data_dir::LEGACY_HISTORY_DB_FILENAME),
            home_p.join(alolite_common::data_dir::THREADS_CACHE_FILENAME),
        ]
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
