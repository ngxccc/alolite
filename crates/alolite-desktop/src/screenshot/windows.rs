use std::sync::mpsc;
use std::time::{Duration, Instant};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use tokio::time::timeout;

use super::CAPTURE_TIMEOUT;

const POLL_INTERVAL: Duration = Duration::from_millis(25);
const PROCESS_CHECK_EVERY_N_TICKS: u32 = 2;
const OVERLAY_CLOSE_GRACE: Duration = Duration::from_millis(400);
const BLOCKING_CAPTURE_BUDGET: Duration = Duration::from_secs(55);

mod win32 {
    const SW_SHOWNORMAL: i32 = 1;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: isize = -1;
    const MAX_PATH: usize = 260;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; MAX_PATH],
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, th32_process_id: u32) -> isize;
        fn Process32FirstW(snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(object: isize) -> i32;
    }

    struct SnapshotGuard(isize);

    impl Drop for SnapshotGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a valid snapshot handle returned by `CreateToolhelp32Snapshot`
            // (checked != `INVALID_HANDLE_VALUE` before constructing `SnapshotGuard`) and is closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn encode_wide_nul(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn clipboard_sequence_number() -> u32 {
        // SAFETY: `GetClipboardSequenceNumber` takes no pointers or handles and is safe to call
        // from any thread.
        unsafe { GetClipboardSequenceNumber() }
    }

    pub fn launch_ms_screenclip() -> Result<(), String> {
        let operation = encode_wide_nul("open");
        let target = encode_wide_nul("ms-screenclip:");
        // SAFETY: `operation` and `target` are valid NUL-terminated UTF-16 buffers that remain
        // alive for the duration of `ShellExecuteW`, and optional pointers are null.
        let result = unsafe {
            ShellExecuteW(
                0,
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result > 32 {
            Ok(())
        } else {
            Err(format!(
                "Không thể khởi chạy Snipping Tool (ShellExecuteW mã {result})."
            ))
        }
    }

    pub fn is_snipping_overlay_running() -> bool {
        // SAFETY: `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` takes no pointers and returns
        // either `INVALID_HANDLE_VALUE` or an owned handle wrapped in `SnapshotGuard`.
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if handle == INVALID_HANDLE_VALUE || handle == 0 {
            return false;
        }
        let _guard = SnapshotGuard(handle);

        let mut entry = ProcessEntry32W {
            dw_size: u32::try_from(std::mem::size_of::<ProcessEntry32W>()).unwrap_or(0),
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; MAX_PATH],
        };

        // SAFETY: `handle` is an open process snapshot and `entry` has `dw_size` initialized to
        // `size_of::<ProcessEntry32W>()` for `Process32FirstW`.
        let mut has_next = unsafe { Process32FirstW(handle, &mut entry) } != 0;
        while has_next {
            let nul_pos = entry
                .sz_exe_file
                .iter()
                .position(|&ch| ch == 0)
                .unwrap_or(MAX_PATH);
            let exe_name = String::from_utf16_lossy(&entry.sz_exe_file[..nul_pos]);
            if super::is_snipping_process_name(&exe_name) {
                return true;
            }
            // SAFETY: `handle` is an open process snapshot and `entry` is a valid `ProcessEntry32W`.
            has_next = unsafe { Process32NextW(handle, &mut entry) } != 0;
        }

        false
    }
}

enum ClipboardReadError {
    Transient,
    Fatal(String),
}

fn is_snipping_process_name(exe_name: &str) -> bool {
    exe_name.eq_ignore_ascii_case("ScreenClippingHost.exe")
        || exe_name.eq_ignore_ascii_case("SnippingTool.exe")
}

fn encode_rgba_to_png(rgba: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    let w = u32::try_from(width)
        .map_err(|err| format!("Kích thước chiều rộng ảnh không hợp lệ: {err}"))?;
    let h = u32::try_from(height)
        .map_err(|err| format!("Kích thước chiều cao ảnh không hợp lệ: {err}"))?;
    if w == 0 || h == 0 {
        return Err("Ảnh chụp màn hình có kích thước không hợp lệ.".to_string());
    }
    let expected_len = width
        .checked_mul(height)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "Kích thước ảnh chụp vượt quá giới hạn.".to_string())?;
    let Some(pixel_slice) = rgba.get(..expected_len) else {
        return Err("Dữ liệu pixel ảnh chụp không đầy đủ.".to_string());
    };

    let mut out = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub);
    encoder
        .write_image(pixel_slice, w, h, ExtendedColorType::Rgba8)
        .map_err(|err| format!("Không thể mã hóa ảnh PNG: {err}"))?;
    Ok(out)
}

fn try_read_clipboard_png() -> Result<Option<Vec<u8>>, ClipboardReadError> {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return Err(ClipboardReadError::Transient);
    };
    match clipboard.get_image() {
        Ok(img) => encode_rgba_to_png(img.bytes.as_ref(), img.width, img.height)
            .map(Some)
            .map_err(ClipboardReadError::Fatal),
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(_) => Err(ClipboardReadError::Transient),
    }
}

fn capture_region_blocking(cancel_rx: &mpsc::Receiver<()>) -> Result<Option<Vec<u8>>, String> {
    let initial_seq = win32::clipboard_sequence_number();
    let mut last_non_image_seq = initial_seq;
    win32::launch_ms_screenclip()?;

    let deadline = Instant::now() + BLOCKING_CAPTURE_BUDGET;
    let mut overlay_seen = false;
    let mut overlay_closed_at: Option<Instant> = None;
    let mut tick: u32 = 0;

    while Instant::now() < deadline {
        if cancel_rx.try_recv().is_ok() {
            return Ok(None);
        }

        let current_seq = win32::clipboard_sequence_number();
        if current_seq != last_non_image_seq {
            match try_read_clipboard_png() {
                Ok(Some(bytes)) => return Ok(Some(bytes)),
                Ok(None) => {
                    // Clipboard changed to non-image content; skip re-opening until next change.
                    last_non_image_seq = current_seq;
                }
                Err(ClipboardReadError::Transient) => {
                    // Transient clipboard lock by Snipping Tool; retry on next tick.
                }
                Err(ClipboardReadError::Fatal(msg)) => return Err(msg),
            }
        }

        if tick % PROCESS_CHECK_EVERY_N_TICKS == 0 {
            if win32::is_snipping_overlay_running() {
                overlay_seen = true;
                overlay_closed_at = None;
            } else if overlay_seen {
                let closed_at = overlay_closed_at.get_or_insert_with(Instant::now);
                if closed_at.elapsed() >= OVERLAY_CLOSE_GRACE {
                    return Ok(None);
                }
            }
        }

        tick = tick.wrapping_add(1);
        std::thread::sleep(POLL_INTERVAL);
    }

    Ok(None)
}

pub async fn capture_region_png() -> Result<Option<Vec<u8>>, String> {
    let (cancel_tx, cancel_rx) = mpsc::channel();
    let handle = tokio::task::spawn_blocking(move || capture_region_blocking(&cancel_rx));

    match timeout(CAPTURE_TIMEOUT, handle).await {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => Err(format!("Lỗi tác vụ chụp màn hình: {err}")),
        Err(_elapsed) => {
            let _ = cancel_tx.send(());
            Err("Quá thời gian chờ chụp màn hình (60 giây).".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_snipping_process_name_matches_expected_executables() {
        assert!(is_snipping_process_name("ScreenClippingHost.exe"));
        assert!(is_snipping_process_name("screenclippinghost.exe"));
        assert!(is_snipping_process_name("SnippingTool.exe"));
        assert!(!is_snipping_process_name("explorer.exe"));
    }

    #[test]
    fn encode_rgba_to_png_produces_valid_png_header_and_rejects_invalid_inputs() {
        let rgba = [255_u8, 0, 0, 255, 0, 255, 0, 255];
        let png = encode_rgba_to_png(&rgba, 2, 1).expect("valid 2x1 RGBA must encode to PNG");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(encode_rgba_to_png(&rgba, 0, 1).is_err());
        assert!(encode_rgba_to_png(&rgba[..4], 2, 1).is_err());
    }
}
