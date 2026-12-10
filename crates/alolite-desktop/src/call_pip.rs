use alolite_core::core::engine::CallSnapshot;
use alolite_core::logger;
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder,
};

pub const CALL_PIP_WINDOW_LABEL: &str = "call-pip";
pub const CALL_PIP_CLOSED_EVENT: &str = "call-pip-closed";

pub const CALL_PIP_AUDIO_WIDTH: f64 = 304.0;
pub const CALL_PIP_AUDIO_HEIGHT: f64 = 76.0;
pub const CALL_PIP_VIDEO_WIDTH: f64 = 360.0;
pub const CALL_PIP_VIDEO_HEIGHT: f64 = 240.0;

const CALL_PIP_MIN_WIDTH: f64 = 260.0;
const CALL_PIP_MIN_HEIGHT: f64 = 68.0;
const CALL_PIP_MAX_WIDTH: f64 = 1280.0;
const CALL_PIP_MAX_HEIGHT: f64 = 760.0;
const CALL_PIP_MARGIN_RIGHT: f64 = 24.0;
const CALL_PIP_MARGIN_BOTTOM: f64 = 72.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallPipSnapshot {
    pub call: CallSnapshot,
    pub theme_mode: String,
}

#[must_use]
pub fn default_pip_size(video_mode: bool) -> (f64, f64) {
    if video_mode {
        (CALL_PIP_VIDEO_WIDTH, CALL_PIP_VIDEO_HEIGHT)
    } else {
        (CALL_PIP_AUDIO_WIDTH, CALL_PIP_AUDIO_HEIGHT)
    }
}

#[must_use]
pub fn clamp_pip_size(width: f64, height: f64) -> (f64, f64) {
    let w = if width.is_finite() {
        width.clamp(CALL_PIP_MIN_WIDTH, CALL_PIP_MAX_WIDTH)
    } else {
        CALL_PIP_VIDEO_WIDTH
    };
    let h = if height.is_finite() {
        height.clamp(CALL_PIP_MIN_HEIGHT, CALL_PIP_MAX_HEIGHT)
    } else {
        CALL_PIP_VIDEO_HEIGHT
    };
    (w, h)
}

#[must_use]
pub fn compute_bottom_right_position(
    monitor_w: f64,
    monitor_h: f64,
    win_w: f64,
    win_h: f64,
) -> (f64, f64) {
    let x = (monitor_w - win_w - CALL_PIP_MARGIN_RIGHT).max(24.0);
    let y = (monitor_h - win_h - CALL_PIP_MARGIN_BOTTOM).max(24.0);
    (x, y)
}

pub fn open_or_focus_window(app: &AppHandle, video_mode: bool) -> Result<(), String> {
    let (w, h) = default_pip_size(video_mode);
    if let Some(win) = app.get_webview_window(CALL_PIP_WINDOW_LABEL) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort focus/show of existing call-pip window"
        )]
        {
            let _ = win.set_size(LogicalSize::new(w, h));
            let _ = win.set_always_on_top(true);
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
        return Ok(());
    }

    let mut builder = WebviewWindowBuilder::new(
        app,
        CALL_PIP_WINDOW_LABEL,
        WebviewUrl::App("index.html?window=call-pip".into()),
    )
    .title("Cuộc gọi AloLite")
    .inner_size(w, h)
    .min_inner_size(CALL_PIP_MIN_WIDTH, CALL_PIP_MIN_HEIGHT)
    .resizable(true)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(true);

    if let Ok(Some(monitor)) = app.primary_monitor() {
        let scale = monitor.scale_factor().max(1.0);
        let mon_w = f64::from(monitor.size().width) / scale;
        let mon_h = f64::from(monitor.size().height) / scale;
        let (x, y) = compute_bottom_right_position(mon_w, mon_h, w, h);
        builder = builder.position(x, y);
    }

    let win = builder
        .build()
        .map_err(|e| format!("Không thể mở cửa sổ cuộc gọi nổi: {e}"))?;
    if let Err(err) = win.set_always_on_top(true) {
        logger::log_tag(
            "call",
            logger::LogLevel::Warn,
            &format!("set_always_on_top on call-pip: {err}"),
        );
    }
    Ok(())
}

pub fn resize_window(app: &AppHandle, width: f64, height: f64) -> Result<(), String> {
    let Some(win) = app.get_webview_window(CALL_PIP_WINDOW_LABEL) else {
        return Ok(());
    };
    let (w, h) = clamp_pip_size(width, height);
    win.set_size(LogicalSize::new(w, h))
        .map_err(|e| format!("Không thể đổi kích thước cửa sổ cuộc gọi nổi: {e}"))?;

    // Keep the window inside the visible screen area if expanding near bottom-right.
    if let (Ok(Some(monitor)), Ok(pos)) = (win.current_monitor(), win.outer_position()) {
        let scale = monitor.scale_factor().max(1.0);
        let mon_w = f64::from(monitor.size().width) / scale;
        let mon_h = f64::from(monitor.size().height) / scale;
        let cur_x = f64::from(pos.x) / scale;
        let cur_y = f64::from(pos.y) / scale;
        let clamped_x = cur_x.min((mon_w - w - 12.0).max(12.0)).max(12.0);
        let clamped_y = cur_y.min((mon_h - h - 12.0).max(12.0)).max(12.0);
        if (clamped_x - cur_x).abs() > 1.0 || (clamped_y - cur_y).abs() > 1.0 {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort reposition of call-pip window inside monitor bounds"
            )]
            let _ = win.set_position(LogicalPosition::new(clamped_x, clamped_y));
        }
    }
    Ok(())
}

pub fn close_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(CALL_PIP_WINDOW_LABEL) {
        if let Err(err) = win.close() {
            logger::log_tag(
                "call",
                logger::LogLevel::Warn,
                &format!("close call-pip window: {err}"),
            );
        }
    }
}

pub fn notify_main_closed(app: &AppHandle, restore_in_app: bool) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort Tauri event emit; main webview may be closing"
    )]
    let _ = app.emit_to("main", CALL_PIP_CLOSED_EVENT, restore_in_app);
}

pub fn return_to_main(app: &AppHandle) {
    notify_main_closed(app, true);
    close_window(app);
    crate::deep_link::focus_main_window(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sizes_distinguish_audio_and_video_modes() {
        let (aw, ah) = default_pip_size(false);
        let (vw, vh) = default_pip_size(true);
        assert!(ah < vh);
        assert!(aw <= vw);
    }

    #[test]
    fn clamp_pip_size_enforces_bounds_and_handles_non_finite() {
        assert_eq!(
            clamp_pip_size(10.0, 10.0),
            (CALL_PIP_MIN_WIDTH, CALL_PIP_MIN_HEIGHT)
        );
        assert_eq!(
            clamp_pip_size(9999.0, 9999.0),
            (CALL_PIP_MAX_WIDTH, CALL_PIP_MAX_HEIGHT)
        );
        assert_eq!(
            clamp_pip_size(f64::NAN, f64::INFINITY),
            (CALL_PIP_VIDEO_WIDTH, CALL_PIP_VIDEO_HEIGHT)
        );
    }

    #[test]
    fn bottom_right_position_clamps_for_small_displays() {
        let (x, y) = compute_bottom_right_position(1920.0, 1080.0, 360.0, 240.0);
        assert_eq!((x, y), (1536.0, 768.0));
        let (sx, sy) = compute_bottom_right_position(300.0, 200.0, 360.0, 240.0);
        assert_eq!((sx, sy), (24.0, 24.0));
    }
}
