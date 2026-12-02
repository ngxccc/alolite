//! System maintenance, updates, notification permissions, settings, and diagnostic tools.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::CoreEngine;
use crate::clock::unix_now;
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
use crate::protocol::messaging::Thread;
use crate::services::native_notifications::{request_if_user_action, status as notif_status};
use crate::services::updater::{apply_github_release_update, fetch_github_latest_release};
use crate::storage::MessageStore;

impl CoreEngine {
    pub async fn read_notification_auth(&self, request_id: u64, request: bool) {
        let result = if request {
            request_if_user_action(true).await
        } else {
            notif_status().await
        };
        self.emit(CoreEvent::NotificationAuthorization { request_id, result });
    }

    pub async fn check_for_updates(&self, silent: bool) {
        let res = fetch_github_latest_release().await;
        self.emit(CoreEvent::UpdateCheckFinished {
            result: res,
            silent,
        });
    }

    pub async fn download_and_apply_update(
        &self,
        download_url: String,
        asset_name: String,
        target_version: String,
        expected_sha256: Option<String>,
    ) {
        self.emit(CoreEvent::UpdateDownloadStatus {
            downloading: true,
            message: format!("Đang tải bản cập nhật v{target_version}…"),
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
                    });
                }
            }
            Err(e) => {
                self.emit(CoreEvent::UpdateDownloadStatus {
                    downloading: false,
                    message: format!("Lỗi cập nhật: {e}"),
                });
            }
        }
    }

    /// Build the full initial snapshot required by desktop UI hosts (Tauri WebView, etc.).
    pub async fn bootstrap_snapshot(&self) -> CoreBootstrapSnapshot {
        self.bootstrap_snapshot_with_threads(Vec::new()).await
    }

    pub(super) async fn bootstrap_snapshot_with_threads(
        &self,
        preloaded_threads: Vec<Thread>,
    ) -> CoreBootstrapSnapshot {
        if self.settings.persists_to_disk() {
            self.load_startup_session().await;
        }
        let settings = self.settings();
        settings.apply_privacy_blockers();
        self.apply_call_audio_settings(&settings);

        let (logged_in, uin, mut display_name, mut avatar, send2me_id) = {
            let s = self.session.lock().await;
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
        if logged_in && avatar.is_none() {
            let mut s_probe = self.session.lock().await.clone();
            if let Some((uid, name)) = s_probe.sync_profile_me().await {
                let synced_avatar = s_probe
                    .login
                    .as_ref()
                    .map(|l| l.avatar.clone())
                    .filter(|a| !a.is_empty());
                if let Some(ava) = synced_avatar.as_deref() {
                    let updated_ava = {
                        let mut sl = self.session.lock().await;
                        let out =
                            super::threads::apply_synced_profile(&mut sl, &uid, &name, Some(ava));
                        let _ = sl.save_to_file(self.paths.session_file());
                        out
                    };
                    let _ = crate::services::account_manager::save_current_account_snapshot(
                        &self.paths,
                        &uid,
                    );
                    if updated_ava.is_some() {
                        avatar = updated_ava;
                    }
                    if display_name.is_empty() && !name.is_empty() {
                        display_name = name;
                    }
                }
            }
        }

        let mut threads = if preloaded_threads.is_empty() && logged_in {
            self.list_threads(MessageStore::PRELOAD_MSGS).await
        } else {
            preloaded_threads
        };
        if logged_in && !threads.is_empty() {
            let s_snap = self.session.lock().await.clone();
            crate::protocol::social::groups::resolve_thread_names(&s_snap, &mut threads).await;
        }
        if !send2me_id.is_empty() {
            for t in threads.iter_mut() {
                if !t.is_group && t.name.contains("Cloud của tôi") {
                    t.id = send2me_id.clone();
                }
            }
        }
        let now_ts = unix_now();
        for t in threads.iter_mut() {
            let aliases = super::threads::thread_id_aliases(&t.id, t.is_group);
            if aliases
                .iter()
                .any(|id| settings.pinned_threads.iter().any(|p| p == id))
            {
                t.presentation.pinned = true;
            }
            if aliases
                .iter()
                .any(|id| settings.hidden_threads.contains(id))
            {
                t.presentation.hidden = true;
            }
            if let Some(&until) = aliases.iter().find_map(|id| settings.muted_threads.get(id)) {
                if until == -1 || until > now_ts {
                    t.presentation.muted = true;
                    t.unread.muted = true;
                    t.unread.muted_until = (until > 0).then_some(until);
                }
            } else if t.unread.is_muted() {
                t.presentation.muted = true;
            }
        }
        crate::protocol::messaging::threads::deduplicate_threads(&mut threads, None);
        self.set_known_threads(
            threads
                .iter()
                .map(|t| (t.id.clone(), t.name.clone(), t.is_group))
                .collect(),
        );

        let saved_accounts =
            crate::services::account_manager::list_saved_accounts(&self.paths, &uin);
        let db_path = self
            .store
            .db_path_for_uin(&uin)
            .to_string_lossy()
            .into_owned();
        let popular_stickers = POPULAR_STICKERS.iter().map(|p| p.to_item()).collect();
        let onion_stickers = ONION_STICKERS.iter().map(|p| p.to_item()).collect();
        let custom_packs = load_custom_sticker_packs(self.paths.custom_stickers_file());
        let mut pinned_packs = Vec::new();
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

        let (inline_video_supported, inline_video_reason) =
            tokio::task::spawn_blocking(detect_inline_video_support)
                .await
                .unwrap_or((true, None));
        let (voice_call_supported, voice_call_reason) =
            crate::services::call_media::voice_call_capability();

        CoreBootstrapSnapshot {
            app_version: env!("CARGO_PKG_VERSION"),
            dev_mode: crate::logger::is_dev_mode(),
            logged_in,
            uin,
            display_name,
            avatar,
            threads,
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

    /// Save UI settings, synchronize runtime privacy blockers, and return the persisted copy.
    pub fn save_settings(&self, settings: AppSettings) -> AppSettings {
        settings.apply_privacy_blockers();
        self.apply_call_audio_settings(&settings);
        self.update_settings_with(|current| *current = settings)
    }

    /// Export a sample `custom_stickers.json` template inside `spawn_blocking` (`INV-3`).
    ///
    /// # Errors
    /// Returns a formatted error message when the blocking export fails.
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

    /// Create `path` if missing and open it in the host OS file manager via `spawn_blocking` (`INV-3`).
    ///
    /// # Errors
    /// Returns a formatted error message if spawning the OS file opener fails.
    pub async fn open_path_in_os(&self, path: PathBuf) -> std::result::Result<(), String> {
        tokio::task::spawn_blocking(move || {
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
            cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Import local SQLite/JSON Zalo history backup into the active account's SQLite DB.
    pub async fn import_history_from_path(
        &self,
        src_path: PathBuf,
    ) -> std::result::Result<ImportSummaryDto, String> {
        if !src_path.exists() {
            return Err(format!("Đường dẫn không tồn tại: {}", src_path.display()));
        }
        let src_display = src_path.display().to_string();
        let report = self
            .store
            .import_history_from_path(src_path)
            .await
            .map_err(|e| e.to_string())?;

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

    /// Scan common OS-specific Zalo directories and import the first existing store.
    pub async fn auto_detect_and_import_history(
        &self,
    ) -> std::result::Result<ImportSummaryDto, String> {
        for cand in zalo_history_candidates() {
            if cand.exists() {
                return self.import_history_from_path(cand).await;
            }
        }
        Err("Không tìm thấy thư mục Zalo mặc định. Vui lòng nhập đường dẫn thủ công.".into())
    }

    /// Return diagnostic HTTP logs, scan findings, and public protocol parameters (never secrets).
    pub fn dev_diagnostics(&self) -> DevDiagnosticsSnapshot {
        DevDiagnosticsSnapshot {
            dev_mode: crate::logger::is_dev_mode(),
            logs: crate::logger::get_entries(),
            findings: crate::logger::scan_logs(),
            crypto: DevCryptoInfo {
                zpw_ver: crate::session::ZPW_VER,
                zpw_type: crate::session::ZPW_TYPE,
                cipher_algo: "AES-128-CBC / AES-256-CBC (PKCS7, Zero IV)",
                sign_key_formula: "md5('zsecure' + tag + sorted_values)",
                param_cipher_key_len: crate::param_cipher::PARAM_CIPHER_KEY.len(),
            },
        }
    }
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
            out.push(p.join(crate::data_dir::LEGACY_HISTORY_DB_FILENAME));
            out.push(p.join(crate::data_dir::THREADS_CACHE_FILENAME));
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
            home_p.join(crate::data_dir::LEGACY_HISTORY_DB_FILENAME),
            home_p.join(crate::data_dir::THREADS_CACHE_FILENAME),
        ]
    }
}
