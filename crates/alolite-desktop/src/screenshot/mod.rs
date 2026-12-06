#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use alolite_core::logger;
use base64::Engine;
use image::ImageFormat;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

pub const SCREENSHOT_CAPTURED_EVENT: &str = "screenshot-captured";
pub const SCREENSHOT_ERROR_EVENT: &str = "screenshot-error";

pub const MAX_SCREENSHOT_BYTES: usize = 20 * 1024 * 1024;
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(60);

const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapturedScreenshot {
    pub file_name: String,
    pub bytes_base64: String,
}

#[derive(Default)]
pub struct ScreenshotState {
    in_flight: AtomicBool,
}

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
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("screenshot_{millis}.png")
}

pub async fn capture_region_screenshot(
    app: &AppHandle,
) -> Result<Option<CapturedScreenshot>, String> {
    let state = app.state::<ScreenshotState>();
    let Some(_guard) = state.try_acquire() else {
        logger::log_tag(
            "screenshot",
            logger::LogLevel::Info,
            "ignoring overlapping screenshot request while another capture is active",
        );
        return Ok(None);
    };

    let raw_bytes = capture_platform_png().await?;
    match raw_bytes {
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

pub fn spawn_global_capture(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        match capture_region_screenshot(&handle).await {
            Ok(Some(captured)) => {
                crate::deep_link::focus_main_window(&handle);
                if let Err(emit_err) = handle.emit(SCREENSHOT_CAPTURED_EVENT, captured) {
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

pub fn register_global_shortcut(app: &AppHandle) {
    let shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyS);
    if let Err(err) =
        app.global_shortcut()
            .on_shortcut(shortcut, move |app_handle, _shortcut, event| {
                if event.state() != ShortcutState::Pressed {
                    return;
                }
                spawn_global_capture(app_handle);
            })
    {
        // Wayland compositors and competing screenshot tools may reject global grabs;
        // fail open because in-app Ctrl+Alt+S and the composer button remain available.
        logger::log_tag(
            "screenshot",
            logger::LogLevel::Warn,
            &format!("global shortcut Ctrl+Alt+S unavailable (fail-open): {err}"),
        );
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
    fn has_screenshot_flag_detects_cli_flag_and_uri() {
        assert!(has_screenshot_flag(&[
            "alolite".to_string(),
            "--screenshot".to_string()
        ]));
        assert!(has_screenshot_flag(&["alolite://screenshot".to_string()]));
        assert!(!has_screenshot_flag(&[
            "alolite".to_string(),
            "--start-hidden".to_string()
        ]));
    }
}
