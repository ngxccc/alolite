use std::path::PathBuf;
use std::sync::Arc;

use alolite_core::core::ipc::{CoreCommand, CoreErrorDto};
use alolite_core::services::account_manager::AccountProfile;
use alolite_core::{
    AppSettings, CoreBootstrapSnapshot, CoreEngine, DevDiagnosticsSnapshot, ImportSummaryDto,
};
use tauri::{AppHandle, State};

use crate::notifications::NotificationController;
use crate::screenshot::ocr::OcrResult;
use crate::screenshot::CapturedScreenshot;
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
pub async fn capture_region_screenshot(
    app: AppHandle,
) -> Result<Option<CapturedScreenshot>, String> {
    crate::screenshot::capture_region_screenshot(&app).await
}

#[tauri::command]
pub async fn extract_text_from_image(bytes_base64: String) -> Result<OcrResult, String> {
    crate::screenshot::ocr::extract_text_from_base64_png(&bytes_base64).await
}
