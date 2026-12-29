use std::path::PathBuf;
use std::sync::Arc;

use alolite_core::core::ipc::{CoreCommand, CoreErrorCode, CoreErrorDto, CoreErrorReason};
use alolite_core::{
    AppSettings, CoreBootstrapSnapshot, CoreEngine, DevDiagnosticsSnapshot, ImportSummaryDto,
};
use alolite_services::account_manager::AccountProfile;
use tauri::{AppHandle, State};

use crate::notifications::NotificationController;
use crate::screenshot::ocr::{OcrResult, OcrState};
use crate::screenshot::{CapturedScreenshot, ScreenshotShortcutInfo};
use crate::tray::TrayController;

pub struct AppCoreState {
    pub engine: Arc<CoreEngine>,
    // Short critical section used only to `.take()` the server on `RunEvent::Exit` without `.await`.
    pub ipc_server: std::sync::Mutex<Option<alolite_mcp::LocalIpcServer>>,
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
    if state.notifications.is_window_hidden() {
        return;
    }
    state.engine.mark_thread_read_local(&thread_id);
}

#[tauri::command]
pub async fn bootstrap_state(
    state: State<'_, AppCoreState>,
) -> Result<CoreBootstrapSnapshot, CoreErrorDto> {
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
) -> Result<Vec<AccountProfile>, CoreErrorDto> {
    Ok(state.engine.list_saved_accounts().await)
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppCoreState>,
    settings: AppSettings,
) -> Result<AppSettings, CoreErrorDto> {
    Ok(state.engine.save_settings(settings))
}

#[tauri::command]
pub async fn import_local_history(
    state: State<'_, AppCoreState>,
    path: String,
) -> Result<ImportSummaryDto, CoreErrorDto> {
    state
        .engine
        .import_history_from_path(PathBuf::from(path))
        .await
}

#[tauri::command]
pub async fn auto_detect_import_history(
    state: State<'_, AppCoreState>,
) -> Result<ImportSummaryDto, CoreErrorDto> {
    state.engine.auto_detect_and_import_history().await
}

#[tauri::command]
pub async fn export_custom_stickers_tpl(
    state: State<'_, AppCoreState>,
) -> Result<String, CoreErrorDto> {
    let res = state.engine.export_custom_stickers_template().await;
    res.map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn export_diagnostic_report(
    state: State<'_, AppCoreState>,
) -> Result<String, CoreErrorDto> {
    state
        .engine
        .export_diagnostic_report()
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn preview_log_cleanup(
    state: State<'_, AppCoreState>,
    request: alolite_common::logger::LogCleanupRequest,
) -> Result<alolite_common::logger::LogCleanupSummary, CoreErrorDto> {
    state
        .engine
        .preview_log_cleanup(request)
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn clear_logs(
    state: State<'_, AppCoreState>,
    request: alolite_common::logger::LogCleanupRequest,
) -> Result<alolite_common::logger::LogCleanupSummary, CoreErrorDto> {
    state
        .engine
        .clear_logs(request)
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub fn get_autoreply_rules(
    state: State<'_, AppCoreState>,
) -> Result<Vec<alolite_core::core::AutoReplyRule>, CoreErrorDto> {
    Ok(state.engine.autoreply_rules())
}

#[tauri::command]
pub fn get_dev_diagnostics(
    state: State<'_, AppCoreState>,
) -> Result<DevDiagnosticsSnapshot, CoreErrorDto> {
    Ok(state.engine.dev_diagnostics())
}

#[tauri::command]
pub async fn list_audio_devices() -> Result<alolite_call_media::AudioDeviceList, CoreErrorDto> {
    tokio::task::spawn_blocking(alolite_call_media::list_audio_devices)
        .await
        .map_err(|e| CoreErrorDto::internal(e.to_string()))
}

#[tauri::command]
pub async fn list_camera_devices() -> Result<Vec<alolite_call_media::CameraDeviceInfo>, CoreErrorDto>
{
    tokio::task::spawn_blocking(alolite_call_media::list_camera_devices)
        .await
        .map_err(|e| CoreErrorDto::internal(e.to_string()))
}

#[tauri::command]
pub async fn subscribe_call_video_stream(
    state: State<'_, AppCoreState>,
    prefer_h264_passthrough: bool,
    on_frame: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
) -> Result<(), CoreErrorDto> {
    let hub = state.engine.call_video_hub();
    let mut sub = hub.subscribe(prefer_h264_passthrough);
    let generation = sub.generation;

    tokio::spawn(async move {
        if let Some(frame) = sub.local_yuv.borrow_and_update().clone() {
            if on_frame
                .send(tauri::ipc::InvokeResponseBody::Raw((*frame).clone()))
                .is_err()
            {
                return;
            }
        }
        if let Some(frame) = sub.remote_yuv.borrow_and_update().clone() {
            if on_frame
                .send(tauri::ipc::InvokeResponseBody::Raw((*frame).clone()))
                .is_err()
            {
                return;
            }
        }
        loop {
            if !hub.is_current_generation(generation) {
                break;
            }
            tokio::select! {
                res = sub.local_yuv.changed() => {
                    if res.is_err() {
                        break;
                    }
                    if let Some(frame) = sub.local_yuv.borrow_and_update().clone() {
                        if on_frame.send(tauri::ipc::InvokeResponseBody::Raw((*frame).clone())).is_err() {
                            break;
                        }
                    }
                }
                res = sub.remote_yuv.changed() => {
                    if res.is_err() {
                        break;
                    }
                    if let Some(frame) = sub.remote_yuv.borrow_and_update().clone() {
                        if on_frame.send(tauri::ipc::InvokeResponseBody::Raw((*frame).clone())).is_err() {
                            break;
                        }
                    }
                }
                maybe_h264 = sub.remote_h264.recv() => {
                    let Some(frame) = maybe_h264 else {
                        break;
                    };
                    if on_frame.send(tauri::ipc::InvokeResponseBody::Raw(frame)).is_err() {
                        break;
                    }
                }
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub fn open_call_pip_window(app: AppHandle, video_mode: bool) -> Result<(), CoreErrorDto> {
    crate::call_pip::open_or_focus_window(&app, video_mode).map_err(CoreErrorDto::internal)
}

#[tauri::command]
pub fn close_call_pip_window(app: AppHandle) -> Result<(), CoreErrorDto> {
    crate::call_pip::close_window(&app);
    Ok(())
}

#[tauri::command]
pub fn resize_call_pip_window(app: AppHandle, width: f64, height: f64) -> Result<(), CoreErrorDto> {
    crate::call_pip::resize_window(&app, width, height).map_err(CoreErrorDto::internal)
}

#[tauri::command]
pub fn return_from_call_pip(app: AppHandle) -> Result<(), CoreErrorDto> {
    crate::call_pip::return_to_main(&app);
    Ok(())
}

#[tauri::command]
pub fn get_call_pip_snapshot(
    state: State<'_, AppCoreState>,
) -> Result<crate::call_pip::CallPipSnapshot, CoreErrorDto> {
    Ok(crate::call_pip::CallPipSnapshot {
        call: state.engine.call_snapshot(),
        theme_mode: state.engine.settings().theme_mode,
    })
}

#[tauri::command]
pub fn spawn_multi_profile(profile: String) -> Result<(), CoreErrorDto> {
    let clean = profile.trim();
    if clean.is_empty() {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::MultiProfileNameEmpty,
            "multi-profile name must not be empty",
        ));
    }
    let exe = std::env::current_exe().map_err(|e| CoreErrorDto::internal(e.to_string()))?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--profile").arg(clean);
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| CoreErrorDto::internal(e.to_string()))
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
) -> Result<alolite_protocol::messaging::UrlSafetyCheckResult, CoreErrorDto> {
    Ok(state.engine.check_url_safety(&url).await)
}

#[tauri::command]
pub async fn fetch_account_settings(
    state: State<'_, AppCoreState>,
) -> Result<alolite_protocol::session::AccountPrivacySettings, CoreErrorDto> {
    state.engine.fetch_account_settings().await
}

#[tauri::command]
pub async fn update_account_privacy_setting(
    state: State<'_, AppCoreState>,
    patch: alolite_protocol::session::AccountPrivacyPatch,
) -> Result<AppSettings, CoreErrorDto> {
    state.engine.update_account_privacy_setting(patch).await
}

#[tauri::command]
pub async fn update_two_factor_setting(
    state: State<'_, AppCoreState>,
    enabled: bool,
    otp: Option<String>,
) -> Result<alolite_protocol::session::TwoFactorUpdateOutcome, CoreErrorDto> {
    state.engine.update_two_factor_setting(enabled, otp).await
}

#[tauri::command]
pub async fn fetch_recent_searches(
    state: State<'_, AppCoreState>,
    version: i64,
) -> Result<alolite_protocol::social::RecentSearchState, CoreErrorDto> {
    state.engine.fetch_recent_searches(version).await
}

#[tauri::command]
pub async fn update_recent_searches(
    state: State<'_, AppCoreState>,
    items: Vec<alolite_protocol::social::RecentSearchEntry>,
    version: i64,
) -> Result<alolite_protocol::social::RecentSearchState, CoreErrorDto> {
    state.engine.update_recent_searches(items, version).await
}

#[tauri::command]
pub async fn fetch_user_profile(
    state: State<'_, AppCoreState>,
    user_id: String,
) -> Result<alolite_protocol::social::friends::UserProfileDetail, CoreErrorDto> {
    state.engine.fetch_user_profile(user_id).await
}

#[tauri::command]
pub async fn fetch_media_image(
    state: State<'_, AppCoreState>,
    key: String,
    url: String,
) -> Result<bool, CoreErrorDto> {
    Ok(state.engine.fetch_media_image(key, url).await)
}

#[tauri::command]
pub async fn copy_image_to_clipboard(
    state: State<'_, AppCoreState>,
    url: String,
) -> Result<(), CoreErrorDto> {
    crate::clipboard::copy_image_to_clipboard(&state.engine, &url).await
}

#[tauri::command]
pub fn take_pending_screenshot(
    state: State<'_, crate::screenshot::PendingScreenshotState>,
) -> Option<CapturedScreenshot> {
    state.take_pending()
}

#[tauri::command]
pub fn get_system_theme() -> Option<&'static str> {
    crate::system_theme::latest_system_theme()
}

#[tauri::command]
pub async fn capture_region_screenshot(
    app: AppHandle,
) -> Result<Option<CapturedScreenshot>, CoreErrorDto> {
    crate::screenshot::capture_region_screenshot(&app)
        .await
        .map_err(CoreErrorDto::internal)
}

#[tauri::command]
pub fn set_screenshot_silent_save(
    state: State<'_, crate::screenshot::ScreenshotState>,
    enabled: bool,
) -> Result<(), CoreErrorDto> {
    state.set_silent_save(enabled);
    Ok(())
}

#[tauri::command]
pub fn get_screenshot_shortcut_info(
    app: AppHandle,
) -> Result<ScreenshotShortcutInfo, CoreErrorDto> {
    Ok(crate::screenshot::get_screenshot_shortcut_info(&app))
}

#[tauri::command]
pub async fn extract_text_from_image(
    app: AppHandle,
    state: State<'_, OcrState>,
    bytes_base64: String,
) -> Result<OcrResult, CoreErrorDto> {
    use tauri::Emitter;

    let cancel = state.start_request();
    crate::screenshot::ocr::extract_text_from_base64_png_with_progress(
        &bytes_base64,
        cancel,
        move |progress| {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort progress event emission to WebView"
            )]
            let _ = app.emit("ocr-progress", progress);
        },
    )
    .await
    .map_err(CoreErrorDto::internal)
}

#[tauri::command]
pub fn cancel_ocr_extraction(state: State<'_, OcrState>) -> Result<(), CoreErrorDto> {
    state.cancel_active();
    Ok(())
}

#[tauri::command]
pub async fn get_autostart_enabled() -> Result<bool, CoreErrorDto> {
    #[cfg(target_os = "linux")]
    {
        let Some(path) = crate::autostart::autostart_desktop_path() else {
            return Ok(false);
        };
        Ok(crate::autostart::is_enabled_at(&path).await)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(false)
    }
}

#[tauri::command]
pub async fn set_autostart_enabled(
    enabled: bool,
    start_hidden: bool,
) -> Result<bool, CoreErrorDto> {
    #[cfg(target_os = "linux")]
    {
        let path = crate::autostart::autostart_desktop_path()
            .ok_or_else(|| CoreErrorDto::internal("Could not resolve XDG autostart path"))?;
        let exec_path = std::env::current_exe()
            .map_err(|err| CoreErrorDto::internal(format!("current_exe: {err}")))?;
        crate::autostart::set_enabled_at(path, enabled, exec_path, start_hidden)
            .await
            .map_err(CoreErrorDto::from_error)?;
        Ok(enabled)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (enabled, start_hidden);
        Err(CoreErrorDto::internal(
            "Autostart toggle is currently supported on Linux only",
        ))
    }
}

#[tauri::command]
pub async fn get_storage_usage(
    state: State<'_, AppCoreState>,
) -> Result<alolite_core::StorageUsageBreakdown, CoreErrorDto> {
    state
        .engine
        .get_storage_usage()
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn clear_storage_cache(state: State<'_, AppCoreState>) -> Result<u64, CoreErrorDto> {
    state
        .engine
        .clear_storage_cache()
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn export_chat_history(
    state: State<'_, AppCoreState>,
    thread_id: Option<String>,
    format: String,
    dest_path: String,
) -> Result<usize, CoreErrorDto> {
    state
        .engine
        .export_chat_history(
            thread_id.as_deref(),
            &format,
            std::path::Path::new(dest_path.trim()),
        )
        .await
        .map_err(CoreErrorDto::from_error)
}
