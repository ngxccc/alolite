#[cfg(target_os = "linux")]
mod linux;
pub mod ocr;
pub mod onnx_ocr;
mod ort_runtime;
#[cfg(target_os = "windows")]
mod windows;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use alolite_common::logger;
use base64::Engine;
use image::ImageFormat;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
#[cfg(not(target_os = "linux"))]
use tauri_plugin_notification::NotificationExt;

pub const SCREENSHOT_CAPTURED_EVENT: &str = "screenshot-captured";
pub const SCREENSHOT_SAVED_EVENT: &str = "screenshot-saved";
pub const SCREENSHOT_ERROR_EVENT: &str = "screenshot-error";

pub const MAX_SCREENSHOT_BYTES: usize = 20 * 1024 * 1024;
pub(crate) const MAX_OCR_IMAGE_DIMENSION: u32 = 16_384;
pub(crate) const MAX_OCR_IMAGE_PIXELS: u64 = 64_000_000;
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(60);

const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapturedScreenshot {
    pub file_name: String,
    pub bytes_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenshotShortcutInfo {
    pub global_shortcut_active: bool,
    pub is_wayland: bool,
    pub compositor: Option<String>,
    pub cli_command: String,
}

#[derive(Default)]
pub struct ScreenshotState {
    in_flight: AtomicBool,
    silent_save: AtomicBool,
    global_shortcut_active: AtomicBool,
}

pub type PendingScreenshotState = crate::window_shell::FrontendEventGate<CapturedScreenshot>;

pub struct CaptureGuard<'a> {
    flag: &'a AtomicBool,
}

impl Drop for CaptureGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

impl ScreenshotState {
    pub fn try_acquire(&self) -> Option<CaptureGuard<'_>> {
        self.in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| CaptureGuard {
                flag: &self.in_flight,
            })
    }

    pub fn set_silent_save(&self, enabled: bool) {
        self.silent_save.store(enabled, Ordering::Release);
    }

    pub fn is_silent_save(&self) -> bool {
        self.silent_save.load(Ordering::Acquire)
    }

    pub fn set_global_shortcut_active(&self, active: bool) {
        self.global_shortcut_active.store(active, Ordering::Release);
    }

    pub fn is_global_shortcut_active(&self) -> bool {
        self.global_shortcut_active.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub fn is_in_flight(&self) -> bool {
        self.in_flight.load(Ordering::Acquire)
    }
}

pub fn validate_png_bytes(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.is_empty() {
        return Err("Ảnh chụp màn hình trống.".to_string());
    }
    if bytes.len() > MAX_SCREENSHOT_BYTES {
        return Err("Ảnh chụp màn hình vượt quá giới hạn 20 MB.".to_string());
    }
    if bytes.get(..PNG_MAGIC.len()) != Some(PNG_MAGIC.as_slice()) {
        return Err("Dữ liệu ảnh chụp không phải định dạng PNG hợp lệ.".to_string());
    }
    let reader = image::ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let (width, height) = reader
        .into_dimensions()
        .map_err(|err| format!("Không thể đọc kích thước ảnh PNG: {err}"))?;
    if width == 0 || height == 0 {
        return Err("Ảnh chụp màn hình có kích thước không hợp lệ.".to_string());
    }
    const MAX_PNG_DIMENSION: u32 = 16_384;
    const MAX_PNG_PIXELS: u64 = 64_000_000;
    if width > MAX_PNG_DIMENSION
        || height > MAX_PNG_DIMENSION
        || (width as u64).saturating_mul(height as u64) > MAX_PNG_PIXELS
    {
        return Err("Ảnh chụp màn hình vượt quá kích thước pixel cho phép.".to_string());
    }
    Ok((width, height))
}

pub fn validate_and_encode_png(bytes: &[u8]) -> Result<CapturedScreenshot, String> {
    validate_png_bytes(bytes)?;
    let bytes_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(CapturedScreenshot {
        file_name: generate_screenshot_file_name(),
        bytes_base64,
    })
}

fn generate_screenshot_file_name() -> String {
    let millis = alolite_common::clock::now_ms();
    format!("screenshot_{millis}.png")
}

/// Upper bound (10 seconds) for configurable screenshot capture delays.
pub const MAX_CAPTURE_DELAY_MS: u64 = 10_000;

/// Clamps an optional capture delay in milliseconds to `[0, MAX_CAPTURE_DELAY_MS]`.
pub fn clamp_capture_delay_ms(delay_ms: Option<i64>) -> u64 {
    match delay_ms {
        Some(v) if v <= 0 => 0,
        Some(v) => (v as u64).min(MAX_CAPTURE_DELAY_MS),
        None => 0,
    }
}

pub async fn capture_region_png_bytes(app: &AppHandle) -> Result<Option<Vec<u8>>, String> {
    capture_region_png_bytes_with_delay(app, 0).await
}

pub async fn capture_region_png_bytes_with_delay(
    app: &AppHandle,
    delay_ms: u64,
) -> Result<Option<Vec<u8>>, String> {
    let state = app.state::<ScreenshotState>();
    let Some(_guard) = state.try_acquire() else {
        logger::log_tag(
            "screenshot",
            logger::LogLevel::Info,
            "ignoring overlapping screenshot request while another capture is active",
        );
        return Ok(None);
    };

    let clamped = delay_ms.min(MAX_CAPTURE_DELAY_MS);
    if clamped > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(clamped)).await;
    }

    let raw_bytes = capture_platform_png().await?;
    match raw_bytes {
        None => Ok(None),
        Some(bytes) => {
            validate_png_bytes(&bytes)?;
            Ok(Some(bytes))
        }
    }
}

pub async fn capture_region_screenshot(
    app: &AppHandle,
) -> Result<Option<CapturedScreenshot>, String> {
    capture_region_screenshot_with_delay(app, 0).await
}

pub async fn capture_region_screenshot_with_delay(
    app: &AppHandle,
    delay_ms: u64,
) -> Result<Option<CapturedScreenshot>, String> {
    match capture_region_png_bytes_with_delay(app, delay_ms).await? {
        None => Ok(None),
        Some(bytes) => validate_and_encode_png(&bytes).map(Some),
    }
}

pub fn has_screenshot_flag(args: &[String]) -> bool {
    args.iter().any(|arg| {
        let trimmed = arg.trim();
        trimmed == "--screenshot" || trimmed.eq_ignore_ascii_case("alolite://screenshot")
    })
}

pub fn has_screenshot_save_flag(args: &[String]) -> bool {
    let has_direct_save = args.iter().any(|arg| {
        let trimmed = arg.trim();
        trimmed == "--screenshot-save" || trimmed.eq_ignore_ascii_case("alolite://screenshot-save")
    });
    if has_direct_save {
        return true;
    }
    has_screenshot_flag(args) && args.iter().any(|arg| arg.trim() == "--save")
}

fn resolve_screenshot_save_dir(app: &AppHandle) -> PathBuf {
    if let Ok(pictures) = app.path().picture_dir() {
        return pictures.join("AloLite");
    }
    if let Ok(downloads) = app.path().download_dir() {
        return downloads;
    }
    std::env::temp_dir()
}

async fn save_png_to_disk(app: &AppHandle, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = resolve_screenshot_save_dir(app);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|err| format!("Không thể tạo thư mục lưu ảnh chụp: {err}"))?;
    let path = dir.join(generate_screenshot_file_name());
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|err| format!("Không thể lưu ảnh chụp màn hình: {err}"))?;
    Ok(path)
}

fn notify_screenshot_saved(app: &AppHandle, path: &Path) {
    let body = path.display().to_string();
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        if let Err(err) = notify_rust::Notification::new()
            .appname("AloLite")
            .summary("Đã lưu ảnh chụp màn hình")
            .body(&body)
            .show()
        {
            logger::log_tag(
                "screenshot",
                logger::LogLevel::Warn,
                &format!("failed to show screenshot-saved notification: {err}"),
            );
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        if let Err(err) = app
            .notification()
            .builder()
            .title("Đã lưu ảnh chụp màn hình")
            .body(body)
            .show()
        {
            logger::log_tag(
                "screenshot",
                logger::LogLevel::Warn,
                &format!("failed to show screenshot-saved notification: {err}"),
            );
        }
    }
}

pub fn spawn_global_capture(app: &AppHandle) {
    spawn_global_capture_with_options(app, false);
}

pub fn spawn_global_capture_with_options(app: &AppHandle, force_silent_save: bool) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let silent_save = force_silent_save || handle.state::<ScreenshotState>().is_silent_save();
        if silent_save {
            match capture_region_png_bytes(&handle).await {
                Ok(Some(bytes)) => match save_png_to_disk(&handle, &bytes).await {
                    Ok(saved_path) => {
                        notify_screenshot_saved(&handle, &saved_path);
                        let path_str = saved_path.display().to_string();
                        if let Err(emit_err) = handle.emit(SCREENSHOT_SAVED_EVENT, path_str) {
                            logger::log_tag(
                                "screenshot",
                                logger::LogLevel::Warn,
                                &format!("failed to emit screenshot-saved: {emit_err}"),
                            );
                        }
                    }
                    Err(err_msg) => {
                        logger::log_tag("screenshot", logger::LogLevel::Warn, &err_msg);
                        if let Err(emit_err) = handle.emit(SCREENSHOT_ERROR_EVENT, err_msg) {
                            logger::log_tag(
                                "screenshot",
                                logger::LogLevel::Warn,
                                &format!("failed to emit screenshot-error: {emit_err}"),
                            );
                        }
                    }
                },
                Ok(None) => {}
                Err(err_msg) => {
                    logger::log_tag(
                        "screenshot",
                        logger::LogLevel::Warn,
                        &format!("silent screenshot capture failed: {err_msg}"),
                    );
                    if let Err(emit_err) = handle.emit(SCREENSHOT_ERROR_EVENT, err_msg) {
                        logger::log_tag(
                            "screenshot",
                            logger::LogLevel::Warn,
                            &format!("failed to emit screenshot-error: {emit_err}"),
                        );
                    }
                }
            }
            return;
        }

        match capture_region_screenshot(&handle).await {
            Ok(Some(captured)) => {
                crate::window_shell::focus_main_window(&handle);
                if let Some(pending) = handle.try_state::<PendingScreenshotState>() {
                    pending.record_or_emit(
                        &handle,
                        SCREENSHOT_CAPTURED_EVENT,
                        "screenshot",
                        captured,
                    );
                } else if let Err(emit_err) = handle.emit(SCREENSHOT_CAPTURED_EVENT, captured) {
                    logger::log_tag(
                        "screenshot",
                        logger::LogLevel::Warn,
                        &format!("failed to emit screenshot-captured: {emit_err}"),
                    );
                }
            }
            Ok(None) => {}
            Err(err_msg) => {
                logger::log_tag(
                    "screenshot",
                    logger::LogLevel::Warn,
                    &format!("global screenshot capture failed: {err_msg}"),
                );
                if let Err(emit_err) = handle.emit(SCREENSHOT_ERROR_EVENT, err_msg) {
                    logger::log_tag(
                        "screenshot",
                        logger::LogLevel::Warn,
                        &format!("failed to emit screenshot-error: {emit_err}"),
                    );
                }
            }
        }
    });
}

pub fn is_wayland_session() -> bool {
    #[cfg(target_os = "linux")]
    {
        let has_wayland_display = std::env::var_os("WAYLAND_DISPLAY")
            .is_some_and(|v| !v.to_string_lossy().trim().is_empty());
        let is_xdg_wayland = std::env::var("XDG_SESSION_TYPE")
            .is_ok_and(|v| v.trim().eq_ignore_ascii_case("wayland"));
        has_wayland_display || is_xdg_wayland
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

fn detect_linux_compositor() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("NIRI_SOCKET").is_some_and(|v| !v.is_empty()) {
            return Some("niri".to_string());
        }
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty()) {
            return Some("hyprland".to_string());
        }
        if std::env::var_os("SWAYSOCK").is_some_and(|v| !v.is_empty()) {
            return Some("sway".to_string());
        }
        std::env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

pub fn get_screenshot_shortcut_info(app: &AppHandle) -> ScreenshotShortcutInfo {
    let state = app.state::<ScreenshotState>();
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(str::to_string))
        .unwrap_or_else(|| "alolite-desktop".to_string());
    ScreenshotShortcutInfo {
        global_shortcut_active: state.is_global_shortcut_active(),
        is_wayland: is_wayland_session(),
        compositor: detect_linux_compositor(),
        cli_command: format!("{exe} --screenshot"),
    }
}

pub fn register_global_shortcut(app: &AppHandle) {
    let state = app.state::<ScreenshotState>();
    if is_wayland_session() {
        // Wayland compositors (Niri, Hyprland, Sway) isolate unfocused input and do not
        // deliver X11 XGrabKey hotkeys to background apps; users bind `--screenshot` in compositor config.
        state.set_global_shortcut_active(false);
        logger::log_tag(
            "screenshot",
            logger::LogLevel::Info,
            "Wayland session detected; OS-level global shortcut Ctrl+Alt+S requires compositor keybind (--screenshot)",
        );
        return;
    }

    let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyS);
    match app
        .global_shortcut()
        .on_shortcut(shortcut, move |app_handle, _shortcut, event| {
            if event.state() != ShortcutState::Pressed {
                return;
            }
            spawn_global_capture(app_handle);
        }) {
        Ok(()) => state.set_global_shortcut_active(true),
        Err(err) => {
            state.set_global_shortcut_active(false);
            // Competing screenshot tools may reject global grabs;
            // fail open because in-app Ctrl+Alt+S and the composer button remain available.
            logger::log_tag(
                "screenshot",
                logger::LogLevel::Warn,
                &format!("global shortcut Ctrl+Alt+S unavailable (fail-open): {err}"),
            );
        }
    }
}

async fn capture_platform_png() -> Result<Option<Vec<u8>>, String> {
    #[cfg(target_os = "linux")]
    {
        linux::capture_region_png().await
    }
    #[cfg(target_os = "windows")]
    {
        windows::capture_region_png().await
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Err("Chụp vùng màn hình hiện chỉ hỗ trợ Linux (Wayland/X11) và Windows.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    fn make_valid_png_1x1() -> Vec<u8> {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(1, 1, Rgba([255, 0, 0, 255]));
        let mut buf = Vec::new();
        let mut cursor = Cursor::new(&mut buf);
        assert!(img.write_to(&mut cursor, ImageFormat::Png).is_ok());
        buf
    }

    #[test]
    fn screenshot_state_rejects_concurrent_capture_and_releases_on_drop() {
        let state = ScreenshotState::default();
        assert!(!state.is_in_flight());
        assert!(!state.is_silent_save());
        state.set_silent_save(true);
        assert!(state.is_silent_save());
        {
            let guard = state.try_acquire();
            assert!(guard.is_some());
            assert!(state.is_in_flight());
            assert!(state.try_acquire().is_none());
        }
        assert!(!state.is_in_flight());
        assert!(state.try_acquire().is_some());
    }

    #[test]
    fn validate_and_encode_png_accepts_valid_png_and_serializes_expected_keys() {
        let png = make_valid_png_1x1();
        let encoded = validate_and_encode_png(&png);
        assert!(encoded.is_ok());
        if let Ok(captured) = encoded {
            assert!(captured.file_name.starts_with("screenshot_"));
            assert!(captured.file_name.ends_with(".png"));
            let json = serde_json::to_value(&captured);
            assert!(json.is_ok());
            if let Ok(val) = json {
                assert!(val.get("file_name").and_then(|v| v.as_str()).is_some());
                assert!(val.get("bytes_base64").and_then(|v| v.as_str()).is_some());
            }
        }
    }

    #[test]
    fn validate_png_bytes_rejects_empty_oversized_non_png_and_corrupt_data() {
        assert!(validate_png_bytes(&[]).is_err());

        let oversized = vec![0u8; MAX_SCREENSHOT_BYTES + 1];
        assert!(validate_png_bytes(&oversized).is_err());

        assert!(validate_png_bytes(b"not a png payload").is_err());

        let mut corrupt_png = PNG_MAGIC.to_vec();
        corrupt_png.extend_from_slice(&[0, 0, 0, 0]);
        assert!(validate_png_bytes(&corrupt_png).is_err());
    }

    #[test]
    fn has_screenshot_flag_and_save_flag_detect_cli_flags_and_uris() {
        assert!(has_screenshot_flag(&[
            "alolite".to_string(),
            "--screenshot".to_string()
        ]));
        assert!(has_screenshot_flag(&["alolite://screenshot".to_string()]));
        assert!(!has_screenshot_flag(&[
            "alolite".to_string(),
            "--start-hidden".to_string()
        ]));

        assert!(has_screenshot_save_flag(&[
            "alolite".to_string(),
            "--screenshot-save".to_string()
        ]));
        assert!(has_screenshot_save_flag(&[
            "alolite".to_string(),
            "--screenshot".to_string(),
            "--save".to_string()
        ]));
        assert!(has_screenshot_save_flag(&[
            "alolite://screenshot-save".to_string()
        ]));
        assert!(!has_screenshot_save_flag(&[
            "alolite".to_string(),
            "--screenshot".to_string()
        ]));
    }

    #[test]
    fn clamp_capture_delay_ms_bounds_invalid_and_extreme_values() {
        assert_eq!(clamp_capture_delay_ms(None), 0);
        assert_eq!(clamp_capture_delay_ms(Some(0)), 0);
        assert_eq!(clamp_capture_delay_ms(Some(-1)), 0);
        assert_eq!(clamp_capture_delay_ms(Some(i64::MIN)), 0);
        assert_eq!(clamp_capture_delay_ms(Some(100)), 100);
        assert_eq!(clamp_capture_delay_ms(Some(500)), 500);
        assert_eq!(clamp_capture_delay_ms(Some(10_000)), MAX_CAPTURE_DELAY_MS);
        assert_eq!(clamp_capture_delay_ms(Some(15_000)), MAX_CAPTURE_DELAY_MS);
        assert_eq!(clamp_capture_delay_ms(Some(i64::MAX)), MAX_CAPTURE_DELAY_MS);
    }
}
