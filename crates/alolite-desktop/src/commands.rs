use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use alolite_core::core::ipc::{CoreCommand, CoreErrorDto};
use alolite_core::services::account_manager::AccountProfile;
use alolite_core::{
    AppSettings, CoreBootstrapSnapshot, CoreEngine, DevDiagnosticsSnapshot, ImportSummaryDto,
};
use tauri::State;

use crate::notifications::NotificationController;
use crate::tray::TrayController;

pub struct AppCoreState {
    pub engine: Arc<CoreEngine>,
    // Short critical section used only to `.take()` the server on `RunEvent::Exit` without `.await`.
    pub ipc_server: std::sync::Mutex<Option<alolite_core::mcp::LocalIpcServer>>,
    pub tray: Option<Arc<TrayController>>,
    pub notifications: Arc<NotificationController>,
}

#[tauri::command]
pub async fn dispatch_command(
    state: State<'_, AppCoreState>,
    cmd: CoreCommand,
) -> Result<(), CoreErrorDto> {
    state.engine.dispatch_command(cmd).await
}

#[tauri::command]
pub fn mark_thread_read_local(state: State<'_, AppCoreState>, thread_id: String) {
    state.engine.mark_thread_read_local(&thread_id);
}

#[tauri::command]
pub async fn bootstrap_state(
    state: State<'_, AppCoreState>,
) -> Result<CoreBootstrapSnapshot, String> {
    let snapshot = state.engine.bootstrap_snapshot().await;
    if let Some(tray) = &state.tray {
        tray.seed_from_snapshot_once(&snapshot.threads, &snapshot.settings);
    }
    state
        .notifications
        .seed_from_snapshot_once(&snapshot.threads, &snapshot.settings);
    Ok(snapshot)
}

#[tauri::command]
pub async fn get_saved_accounts(
    state: State<'_, AppCoreState>,
) -> Result<Vec<AccountProfile>, String> {
    Ok(state.engine.list_saved_accounts().await)
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppCoreState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    Ok(state.engine.save_settings(settings))
}

#[tauri::command]
pub async fn import_local_history(
    state: State<'_, AppCoreState>,
    path: String,
) -> Result<ImportSummaryDto, String> {
    state
        .engine
        .import_history_from_path(PathBuf::from(path))
        .await
}

#[tauri::command]
pub async fn auto_detect_import_history(
    state: State<'_, AppCoreState>,
) -> Result<ImportSummaryDto, String> {
    state.engine.auto_detect_and_import_history().await
}

#[tauri::command]
pub async fn export_custom_stickers_tpl(state: State<'_, AppCoreState>) -> Result<String, String> {
    state.engine.export_custom_stickers_template().await
}

#[tauri::command]
pub async fn export_diagnostic_report(state: State<'_, AppCoreState>) -> Result<String, String> {
    state.engine.export_diagnostic_report().await
}

#[tauri::command]
pub async fn open_diagnostics_dir(state: State<'_, AppCoreState>) -> Result<(), String> {
    state.engine.open_diagnostics_dir().await
}

#[tauri::command]
pub fn get_autoreply_rules(
    state: State<'_, AppCoreState>,
) -> Result<Vec<alolite_core::core::AutoReplyRule>, String> {
    Ok(state.engine.autoreply_rules())
}

#[tauri::command]
pub fn get_dev_diagnostics(
    state: State<'_, AppCoreState>,
) -> Result<DevDiagnosticsSnapshot, String> {
    Ok(state.engine.dev_diagnostics())
}

#[tauri::command]
pub async fn list_audio_devices(
) -> Result<alolite_core::services::call_media::AudioDeviceList, String> {
    tokio::task::spawn_blocking(alolite_core::services::call_media::list_audio_devices)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_path_in_os(state: State<'_, AppCoreState>, path: String) -> Result<(), String> {
    state.engine.open_path_in_os(PathBuf::from(path)).await
}

#[tauri::command]
pub fn spawn_multi_profile(profile: String) -> Result<(), String> {
    let clean = profile.trim();
    if clean.is_empty() {
        return Err("Tên profile không được để trống".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--profile").arg(clean);
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn take_pending_deep_link(
    state: State<'_, crate::deep_link::PendingDeepLinkState>,
) -> Option<crate::deep_link::DeepLinkAction> {
    state.take_pending()
}

#[tauri::command]
pub fn set_active_thread(state: State<'_, AppCoreState>, thread_id: Option<String>) {
    state.notifications.set_active_thread(thread_id);
}

#[tauri::command]
pub async fn scan_url_safety(
    state: State<'_, AppCoreState>,
    url: String,
) -> Result<alolite_core::protocol::messaging::UrlSafetyCheckResult, String> {
    Ok(state.engine.check_url_safety(&url).await)
}

#[tauri::command]
pub async fn fetch_account_settings(
    state: State<'_, AppCoreState>,
) -> Result<alolite_core::protocol::session::AccountPrivacySettings, String> {
    state.engine.fetch_account_settings().await
}

#[tauri::command]
pub async fn update_account_privacy_setting(
    state: State<'_, AppCoreState>,
    patch: alolite_core::protocol::session::AccountPrivacyPatch,
) -> Result<AppSettings, String> {
    state.engine.update_account_privacy_setting(patch).await
}

#[tauri::command]
pub async fn update_two_factor_setting(
    state: State<'_, AppCoreState>,
    enabled: bool,
    otp: Option<String>,
) -> Result<alolite_core::protocol::session::TwoFactorUpdateOutcome, String> {
    state.engine.update_two_factor_setting(enabled, otp).await
}

#[tauri::command]
pub async fn fetch_recent_searches(
    state: State<'_, AppCoreState>,
    version: i64,
) -> Result<alolite_core::protocol::social::RecentSearchState, String> {
    state.engine.fetch_recent_searches(version).await
}

#[tauri::command]
pub async fn update_recent_searches(
    state: State<'_, AppCoreState>,
    items: Vec<alolite_core::protocol::social::RecentSearchEntry>,
    version: i64,
) -> Result<alolite_core::protocol::social::RecentSearchState, String> {
    state.engine.update_recent_searches(items, version).await
}

static CLIPBOARD_HANDLE: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();

fn resolve_local_asset_path(raw: &str) -> Result<Option<PathBuf>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Đường dẫn ảnh trống.".to_string());
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return Ok(Some(PathBuf::from(trimmed)));
    };
    match parsed.scheme() {
        "file" => parsed
            .to_file_path()
            .map(Some)
            .map_err(|()| "Đường dẫn tệp ảnh không hợp lệ.".to_string()),
        "asset" => {
            let p = PathBuf::from(parsed.path());
            Ok(Some(p))
        }
        "http" | "https" if parsed.host_str() == Some("asset.localhost") => {
            let decoded = parsed
                .path_segments()
                .map(|segs| segs.collect::<Vec<_>>().join("/"))
                .unwrap_or_default();
            let path = if decoded.starts_with('/') {
                PathBuf::from(decoded)
            } else {
                PathBuf::from(format!("/{decoded}"))
            };
            Ok(Some(path))
        }
        "http" | "https" => Ok(None),
        other => Err(format!("Không hỗ trợ nguồn ảnh '{other}:'.")),
    }
}

#[tauri::command]
pub async fn fetch_user_profile(
    state: State<'_, AppCoreState>,
    user_id: String,
) -> Result<alolite_core::protocol::social::friends::UserProfileDetail, String> {
    state.engine.fetch_user_profile(user_id).await
}

#[tauri::command]
pub async fn update_my_profile(
    state: State<'_, AppCoreState>,
    name: String,
    gender: i64,
    dob: String,
    status: Option<String>,
) -> Result<(), String> {
    state
        .engine
        .update_my_profile(name, gender, dob, status)
        .await
}

#[tauri::command]
pub async fn fetch_media_image(
    state: State<'_, AppCoreState>,
    key: String,
    url: String,
) -> Result<bool, String> {
    Ok(state.engine.fetch_media_image(key, url).await)
}

#[tauri::command]
pub async fn block_user(state: State<'_, AppCoreState>, user_id: String) -> Result<(), String> {
    state.engine.block_user(user_id).await
}

#[tauri::command]
pub async fn unblock_user(state: State<'_, AppCoreState>, user_id: String) -> Result<(), String> {
    state.engine.unblock_user(user_id).await
}

#[tauri::command]
pub async fn remove_friend(state: State<'_, AppCoreState>, user_id: String) -> Result<(), String> {
    state.engine.remove_friend(user_id).await
}

#[tauri::command]
pub async fn report_user(
    state: State<'_, AppCoreState>,
    user_id: String,
    reason: i64,
    content: Option<String>,
) -> Result<(), String> {
    state.engine.report_user(user_id, reason, content).await
}

#[tauri::command]
pub async fn copy_image_to_clipboard(url: String) -> Result<(), String> {
    let bytes = match resolve_local_asset_path(&url)? {
        Some(path) => tokio::fs::read(&path)
            .await
            .map_err(|e| format!("Không thể đọc tệp ảnh: {e}"))?,
        None => {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| format!("Không thể khởi tạo HTTP client: {e}"))?;
            let resp = client
                .get(url.trim())
                .send()
                .await
                .map_err(|e| format!("Không thể tải ảnh để sao chép: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Máy chủ trả về mã lỗi {}", resp.status()));
            }
            resp.bytes()
                .await
                .map_err(|e| format!("Không thể đọc dữ liệu ảnh: {e}"))?
                .to_vec()
        }
    };

    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Không thể giải mã hình ảnh: {e}"))?;
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let lock = CLIPBOARD_HANDLE.get_or_init(|| Mutex::new(None));
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            let cb = arboard::Clipboard::new()
                .map_err(|e| format!("Không thể mở clipboard hệ thống: {e}"))?;
            *guard = Some(cb);
        }
        let cb = guard
            .as_mut()
            .ok_or_else(|| "Không thể truy cập clipboard.".to_string())?;
        cb.set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: Cow::Owned(rgba.into_raw()),
        })
        .map_err(|e| format!("Không thể sao chép ảnh vào clipboard: {e}"))
    })
    .await
    .map_err(|e| format!("Lỗi tác vụ sao chép ảnh: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::resolve_local_asset_path;

    #[test]
    fn resolve_local_asset_path_handles_remote_and_local_urls() {
        assert_eq!(
            resolve_local_asset_path("https://example.com/a.jpg").unwrap(),
            None
        );
        assert_eq!(
            resolve_local_asset_path("asset://localhost/tmp/photo.png").unwrap(),
            Some(std::path::PathBuf::from("/tmp/photo.png"))
        );
        assert!(resolve_local_asset_path("   ").is_err());
        assert!(resolve_local_asset_path("javascript:alert(1)").is_err());
    }
}
