use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use alolite_core::core::ipc::{CoreCommand, CoreErrorCode, CoreErrorDto, CoreErrorReason};
use alolite_core::services::account_manager::AccountProfile;
use alolite_core::{
    AppSettings, CoreBootstrapSnapshot, CoreEngine, DevDiagnosticsSnapshot, ImportSummaryDto,
};
use tauri::{AppHandle, State};

use crate::notifications::NotificationController;
use crate::screenshot::ocr::{OcrResult, OcrState};
use crate::screenshot::{CapturedScreenshot, ScreenshotShortcutInfo};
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
pub async fn open_diagnostics_dir(state: State<'_, AppCoreState>) -> Result<(), CoreErrorDto> {
    state
        .engine
        .open_diagnostics_dir()
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn open_logs_dir(state: State<'_, AppCoreState>) -> Result<(), CoreErrorDto> {
    state
        .engine
        .open_logs_dir()
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn preview_log_cleanup(
    state: State<'_, AppCoreState>,
    request: alolite_core::logger::LogCleanupRequest,
) -> Result<alolite_core::logger::LogCleanupSummary, CoreErrorDto> {
    state
        .engine
        .preview_log_cleanup(request)
        .await
        .map_err(CoreErrorDto::from_error)
}

#[tauri::command]
pub async fn clear_logs(
    state: State<'_, AppCoreState>,
    request: alolite_core::logger::LogCleanupRequest,
) -> Result<alolite_core::logger::LogCleanupSummary, CoreErrorDto> {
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
pub async fn list_audio_devices(
) -> Result<alolite_core::services::call_media::AudioDeviceList, CoreErrorDto> {
    tokio::task::spawn_blocking(alolite_core::services::call_media::list_audio_devices)
        .await
        .map_err(|e| CoreErrorDto::internal(e.to_string()))
}

#[tauri::command]
pub async fn list_camera_devices(
) -> Result<Vec<alolite_core::services::call_media::CameraDeviceInfo>, CoreErrorDto> {
    tokio::task::spawn_blocking(alolite_core::services::call_media::list_camera_devices)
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
pub async fn open_path_in_os(
    state: State<'_, AppCoreState>,
    path: String,
) -> Result<(), CoreErrorDto> {
    state
        .engine
        .open_path_in_os(PathBuf::from(path))
        .await
        .map_err(CoreErrorDto::from_error)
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
) -> Result<alolite_core::protocol::messaging::UrlSafetyCheckResult, CoreErrorDto> {
    Ok(state.engine.check_url_safety(&url).await)
}

#[tauri::command]
pub async fn fetch_account_settings(
    state: State<'_, AppCoreState>,
) -> Result<alolite_core::protocol::session::AccountPrivacySettings, CoreErrorDto> {
    state.engine.fetch_account_settings().await
}

#[tauri::command]
pub async fn update_account_privacy_setting(
    state: State<'_, AppCoreState>,
    patch: alolite_core::protocol::session::AccountPrivacyPatch,
) -> Result<AppSettings, CoreErrorDto> {
    state.engine.update_account_privacy_setting(patch).await
}

#[tauri::command]
pub async fn update_two_factor_setting(
    state: State<'_, AppCoreState>,
    enabled: bool,
    otp: Option<String>,
) -> Result<alolite_core::protocol::session::TwoFactorUpdateOutcome, CoreErrorDto> {
    state.engine.update_two_factor_setting(enabled, otp).await
}

#[tauri::command]
pub async fn fetch_recent_searches(
    state: State<'_, AppCoreState>,
    version: i64,
) -> Result<alolite_core::protocol::social::RecentSearchState, CoreErrorDto> {
    state.engine.fetch_recent_searches(version).await
}

#[tauri::command]
pub async fn update_recent_searches(
    state: State<'_, AppCoreState>,
    items: Vec<alolite_core::protocol::social::RecentSearchEntry>,
    version: i64,
) -> Result<alolite_core::protocol::social::RecentSearchState, CoreErrorDto> {
    state.engine.update_recent_searches(items, version).await
}

static CLIPBOARD_HANDLE: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();

fn resolve_local_asset_path(raw: &str) -> Result<Option<PathBuf>, CoreErrorDto> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ImagePathEmpty,
            "image path must not be empty",
        ));
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return Ok(Some(PathBuf::from(trimmed)));
    };
    match parsed.scheme() {
        "file" => parsed.to_file_path().map(Some).map_err(|()| {
            CoreErrorDto::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::InvalidImageFilePath,
                "invalid image file path",
            )
        }),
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
        other => Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::UnsupportedImageSourceScheme,
            format!("unsupported image source scheme '{other}:'"),
        )
        .with_param("scheme", other)),
    }
}

#[tauri::command]
pub async fn fetch_user_profile(
    state: State<'_, AppCoreState>,
    user_id: String,
) -> Result<alolite_core::protocol::social::friends::UserProfileDetail, CoreErrorDto> {
    state.engine.fetch_user_profile(user_id).await
}

#[tauri::command]
pub async fn update_my_profile(
    state: State<'_, AppCoreState>,
    name: String,
    gender: i64,
    dob: String,
    status: Option<String>,
) -> Result<(), CoreErrorDto> {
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
) -> Result<bool, CoreErrorDto> {
    Ok(state.engine.fetch_media_image(key, url).await)
}

#[tauri::command]
pub async fn block_user(
    state: State<'_, AppCoreState>,
    user_id: String,
) -> Result<(), CoreErrorDto> {
    state.engine.block_user(user_id).await
}

#[tauri::command]
pub async fn unblock_user(
    state: State<'_, AppCoreState>,
    user_id: String,
) -> Result<(), CoreErrorDto> {
    state.engine.unblock_user(user_id).await
}

#[tauri::command]
pub async fn remove_friend(
    state: State<'_, AppCoreState>,
    user_id: String,
) -> Result<(), CoreErrorDto> {
    state.engine.remove_friend(user_id).await
}

#[tauri::command]
pub async fn report_user(
    state: State<'_, AppCoreState>,
    user_id: String,
    reason: i64,
    content: Option<String>,
) -> Result<(), CoreErrorDto> {
    state.engine.report_user(user_id, reason, content).await
}

const MAX_CLIPBOARD_IMAGE_BYTES: usize = 25 * 1024 * 1024;
const CLIPBOARD_IMAGE_MAX_REDIRECTS: usize = 5;

fn clipboard_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= CLIPBOARD_IMAGE_MAX_REDIRECTS {
                return attempt.stop();
            }
            if alolite_core::services::media_pipeline::validate_media_url(attempt.url().as_str())
                .is_err()
            {
                return attempt.error("blocked redirect target");
            }
            attempt.follow()
        });
        reqwest::Client::builder()
            .redirect(policy)
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_err| reqwest::Client::new())
    })
}

async fn ensure_allowed_clipboard_local_path(
    path: &Path,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, CoreErrorDto> {
    let canonical_path = tokio::fs::canonicalize(path).await.map_err(|e| {
        CoreErrorDto::with_reason(
            CoreErrorCode::Storage,
            CoreErrorReason::ClipboardImageReadFailed,
            format!("failed to resolve image file path: {e}"),
        )
    })?;
    let mut is_allowed = false;
    for root in allowed_roots {
        if let Ok(canon_root) = tokio::fs::canonicalize(root).await {
            if canonical_path.starts_with(&canon_root) {
                is_allowed = true;
                break;
            }
        }
    }
    if !is_allowed {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidImageFilePath,
            "image file path is outside allowed AloLite directories",
        ));
    }
    Ok(canonical_path)
}

#[tauri::command]
pub async fn copy_image_to_clipboard(
    state: State<'_, AppCoreState>,
    url: String,
) -> Result<(), CoreErrorDto> {
    let bytes = match resolve_local_asset_path(&url)? {
        Some(path) => {
            let paths = state.engine.paths();
            let mut allowed_roots = vec![
                paths.rendered_media_cache_dir(),
                paths.stickers_cache_dir(),
                paths.media_cas_dir(),
            ];
            let dl_dir = state.engine.settings().download_dir;
            if !dl_dir.trim().is_empty() {
                allowed_roots.push(PathBuf::from(dl_dir.trim()));
            }
            let safe_path = ensure_allowed_clipboard_local_path(&path, &allowed_roots).await?;
            let meta = tokio::fs::metadata(&safe_path).await.map_err(|e| {
                CoreErrorDto::with_reason(
                    CoreErrorCode::Storage,
                    CoreErrorReason::ClipboardImageReadFailed,
                    format!("failed to inspect image file: {e}"),
                )
            })?;
            if meta.len() > MAX_CLIPBOARD_IMAGE_BYTES as u64 {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::InvalidInput,
                    CoreErrorReason::ClipboardImageReadFailed,
                    "image file exceeds maximum clipboard size (25 MiB)",
                ));
            }
            tokio::fs::read(&safe_path).await.map_err(|e| {
                CoreErrorDto::with_reason(
                    CoreErrorCode::Storage,
                    CoreErrorReason::ClipboardImageReadFailed,
                    format!("failed to read image file: {e}"),
                )
            })?
        }
        None => {
            let trimmed = url.trim();
            if let Err(err) = alolite_core::services::media_pipeline::validate_media_url(trimmed) {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::InvalidInput,
                    CoreErrorReason::UnsupportedImageSourceScheme,
                    format!("blocked clipboard image URL: {err}"),
                ));
            }
            let mut resp = clipboard_http_client()
                .get(trimmed)
                .send()
                .await
                .map_err(|e| {
                    CoreErrorDto::with_reason(
                        CoreErrorCode::Network,
                        CoreErrorReason::ClipboardImageDownloadFailed,
                        format!("failed to download image for clipboard: {e}"),
                    )
                })?;
            if !resp.status().is_success() {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::ClipboardImageHttpError,
                    format!("clipboard image request failed with HTTP {}", resp.status()),
                )
                .with_param("status", resp.status().as_u16()));
            }
            if resp
                .content_length()
                .is_some_and(|len| len > MAX_CLIPBOARD_IMAGE_BYTES as u64)
            {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::ClipboardImageDownloadFailed,
                    "clipboard image exceeds maximum size (25 MiB)",
                ));
            }
            let mut buf = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(|e| {
                CoreErrorDto::with_reason(
                    CoreErrorCode::Network,
                    CoreErrorReason::ClipboardImageDownloadFailed,
                    format!("failed to read clipboard image response bytes: {e}"),
                )
            })? {
                if buf.len().saturating_add(chunk.len()) > MAX_CLIPBOARD_IMAGE_BYTES {
                    return Err(CoreErrorDto::with_reason(
                        CoreErrorCode::Protocol,
                        CoreErrorReason::ClipboardImageDownloadFailed,
                        "clipboard image exceeds maximum size (25 MiB)",
                    ));
                }
                buf.extend_from_slice(&chunk);
            }
            buf
        }
    };

    tokio::task::spawn_blocking(move || {
        let img = match image::load_from_memory(&bytes) {
            Ok(img) => img,
            Err(e) if alolite_core::services::heic::is_heif_brand(&bytes) => {
                alolite_core::services::heic::decode_heic_to_dynamic_image(&bytes, 8_192, 8_192)
                    .map_err(|_| {
                        CoreErrorDto::with_reason(
                            CoreErrorCode::Internal,
                            CoreErrorReason::ClipboardImageDecodeFailed,
                            format!("failed to decode clipboard HEIC image: {e}"),
                        )
                    })?
            }
            Err(e) => {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::Internal,
                    CoreErrorReason::ClipboardImageDecodeFailed,
                    format!("failed to decode clipboard image: {e}"),
                ));
            }
        };
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let raw_pixels = rgba.into_raw();
        let lock = CLIPBOARD_HANDLE.get_or_init(|| Mutex::new(None));
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let write_attempt = |slot: &mut Option<arboard::Clipboard>, pixels: &[u8]| {
            if slot.is_none() {
                *slot = Some(arboard::Clipboard::new()?);
            }
            let Some(cb) = slot.as_mut() else {
                return Err(arboard::Error::Unknown {
                    description: "system clipboard handle unavailable".to_string(),
                });
            };
            cb.set_image(arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: Cow::Borrowed(pixels),
            })
        };
        if let Err(first_err) = write_attempt(&mut guard, &raw_pixels) {
            // Drop potentially stale X11/Wayland/Win32 clipboard handle and retry once.
            *guard = None;
            write_attempt(&mut guard, &raw_pixels).map_err(|retry_err| {
                *guard = None;
                CoreErrorDto::with_reason(
                    CoreErrorCode::Internal,
                    CoreErrorReason::ClipboardWriteFailed,
                    format!(
                        "failed to write image to clipboard: {retry_err} (initial: {first_err})"
                    ),
                )
            })
        } else {
            Ok(())
        }
    })
    .await
    .map_err(|e| {
        CoreErrorDto::with_reason(
            CoreErrorCode::Internal,
            CoreErrorReason::ClipboardWriteFailed,
            format!("clipboard copy task failed: {e}"),
        )
    })?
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
