use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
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

    pub async fn bootstrap_snapshot(&self) -> CoreBootstrapSnapshot {
        if self.settings.persists_to_disk() {
            self.load_startup_session().await;
        }
        let settings = self.settings();
        let privacy = std::sync::Arc::clone(&self.lock_session().privacy);
        settings.apply_privacy_blockers(&privacy);
        self.apply_call_audio_settings(&settings);

        let (logged_in, uin, mut display_name, mut avatar, send2me_id) = {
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
        if logged_in && avatar.is_none() {
            let start_epoch = self.store.current_epoch();
            let mut s_probe = self.session_snapshot();
            let start_sek = s_probe.zpw_sek.clone();
            if let Some((uid, name)) = s_probe.sync_profile_me().await {
                let synced_avatar = s_probe
                    .login
                    .as_ref()
                    .map(|l| l.avatar.clone())
                    .filter(|a| !a.is_empty());
                if let Some(ava) = synced_avatar.as_deref() {
                    let (updated_ava, session_snap) = {
                        let mut sl = self.lock_session();
                        if sl.zpw_sek == start_sek
                            && self.store.matches_account_epoch(&uin, start_epoch)
                            && (uid == uin || uin.is_empty())
                        {
                            let out = super::threads::apply_synced_profile(
                                &mut sl,
                                &uid,
                                &name,
                                Some(ava),
                            );
                            (out, Some(sl.clone()))
                        } else {
                            (None, None)
                        }
                    };
                    if let Some(snap) = session_snap {
                        let _ = self
                            .persist_session_snapshot(
                                snap,
                                "save_to_file after profile sync",
                                false,
                            )
                            .await;
                        self.save_account_snapshot_async(uid.clone(), "maintenance")
                            .await;
                        if updated_ava.is_some() {
                            avatar = updated_ava;
                        }
                        if display_name.is_empty() && !name.is_empty() {
                            display_name = name;
                        }
                    }
                }
            }
        }

        let mut threads = if logged_in {
            self.list_threads(MessageStore::PRELOAD_MSGS).await
        } else {
            Vec::new()
        };
        if logged_in && !threads.is_empty() {
            let s_snap = self.session_snapshot();
            crate::protocol::social::groups::resolve_thread_names(&s_snap, &mut threads).await;
            self.apply_cached_aliases_to_threads(&mut threads, &send2me_id);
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

        let paths_for_accounts = self.paths.clone();
        let uin_for_accounts = uin.clone();
        let custom_stickers_path = self.paths.custom_stickers_file();
        let (saved_accounts, custom_packs) = tokio::task::spawn_blocking(move || {
            let accounts = crate::services::account_manager::list_saved_accounts(
                &paths_for_accounts,
                &uin_for_accounts,
            );
            let packs = load_custom_sticker_packs(custom_stickers_path);
            (accounts, packs)
        })
        .await
        .unwrap_or_default();
        let db_path = self
            .store
            .db_path_for_uin(&uin)
            .to_string_lossy()
            .into_owned();
        let popular_stickers = POPULAR_STICKERS.iter().map(|p| p.to_item()).collect();
        let onion_stickers = ONION_STICKERS.iter().map(|p| p.to_item()).collect();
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
            contact_aliases: self.contact_aliases_snapshot(),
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

    /// Loads persisted local threads and settings for host controllers (tray/notifications)
    /// without performing network I/O so startup pre-seeding can run before background loops.
    pub async fn initial_host_seed(
        &self,
    ) -> (Vec<crate::protocol::messaging::Thread>, AppSettings) {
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
        if !send2me_id.is_empty() {
            for t in &mut threads {
                if !t.is_group && t.name.contains("Cloud của tôi") {
                    t.id.clone_from(&send2me_id);
                }
            }
        }
        let now_ts = unix_now();
        for t in &mut threads {
            let aliases = super::threads::thread_id_aliases(&t.id, t.is_group);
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
        (threads, settings)
    }

    pub fn save_settings(&self, settings: AppSettings) -> AppSettings {
        let privacy = std::sync::Arc::clone(&self.lock_session().privacy);
        settings.apply_privacy_blockers(&privacy);
        self.apply_call_audio_settings(&settings);
        let saved = self.update_settings_with(|current| *current = settings);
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
        crate::logger::flush_log_file();
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || build_diagnostic_report(&paths))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn open_diagnostics_dir(&self) -> std::result::Result<(), String> {
        self.open_path_in_os(self.paths.diagnostics_dir()).await
    }

    pub async fn open_path_in_os(&self, path: PathBuf) -> std::result::Result<(), String> {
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
            cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())?
    }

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
    let scrubbed = crate::logger::scrub_sensitive_log_text(trimmed);
    if scrubbed.trim().is_empty() {
        None
    } else {
        Some(scrubbed.into_owned())
    }
}

fn build_diagnostic_report(
    paths: &crate::common::data_dir::AppPaths,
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
    report.push_str(&format!("dev_mode: {}\n", crate::logger::is_dev_mode()));
    report.push_str(&format!(
        "dropped_log_lines: {}\n\n",
        crate::logger::dropped_log_lines()
    ));

    let log_file = paths.app_log_file();
    let rotated_log = crate::common::data_dir::AppPaths::rotated_log_file(&log_file);
    let crash_log = paths.crash_log_file();
    let mut sections = 0usize;
    for (path, max_bytes) in [
        (&crash_log, 128 * 1024),
        (&rotated_log, 256 * 1024),
        (&log_file, 512 * 1024),
    ] {
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("diagnostic.log");
        if let Some(body) = read_scrubbed_tail(path, max_bytes) {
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
    crate::common::data_dir::ensure_parent_dir(&dest).map_err(|e| e.to_string())?;
    crate::common::data_dir::write_private_atomic(&dest, report.as_bytes())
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
