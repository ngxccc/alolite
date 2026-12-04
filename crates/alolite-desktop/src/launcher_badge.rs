//! Cross-platform taskbar/launcher unread badge updater.
//! Windows uses `set_overlay_icon`; Linux emits `com.canonical.Unity.LauncherEntry.Update`
//! on session D-Bus alongside `set_badge_count`; macOS uses `set_badge_count`.

use tauri::{AppHandle, Manager};

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
static GDBUS_MISSING: AtomicBool = AtomicBool::new(false);

pub fn update_launcher_badge(app: &AppHandle, count: u32) {
    #[cfg(target_os = "windows")]
    update_windows_overlay(app, count);

    #[cfg(target_os = "linux")]
    update_linux_launcher(app, count);

    #[cfg(target_os = "macos")]
    update_macos_badge(app, count);
}

#[cfg(target_os = "windows")]
fn update_windows_overlay(app: &AppHandle, count: u32) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let overlay =
        alolite_core::core::desktop_tray::BadgeIconCompositor::overlay_badge_for_count(count)
            .map(|icon| tauri::image::Image::new_owned(icon.rgba, icon.width, icon.height));
    let _ = win.set_overlay_icon(overlay);
}

#[cfg(target_os = "linux")]
fn update_linux_launcher(app: &AppHandle, count: u32) {
    if let Some(win) = app.get_webview_window("main") {
        let badge = if count > 0 {
            Some(i64::from(count))
        } else {
            None
        };
        let _ = win.set_badge_count(badge);
    }

    if GDBUS_MISSING.load(Ordering::Relaxed) {
        return;
    }

    let visible = if count > 0 { "true" } else { "false" };
    let payload = format!("{{ 'count': <int64 {count}>, 'count-visible': <{visible}> }}");
    tauri::async_runtime::spawn(async move {
        let fut = tokio::process::Command::new("gdbus")
            .args([
                "emit",
                "--session",
                "--object-path",
                "/com/canonical/Unity/LauncherEntry",
                "--signal",
                "com.canonical.Unity.LauncherEntry.Update",
                "application://alolite.desktop",
                &payload,
            ])
            .output();
        match tokio::time::timeout(std::time::Duration::from_secs(2), fut).await {
            Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                GDBUS_MISSING.store(true, Ordering::Relaxed);
            }
            _ => {}
        }
    });
}

#[cfg(target_os = "macos")]
fn update_macos_badge(app: &AppHandle, count: u32) {
    if let Some(win) = app.get_webview_window("main") {
        let badge = if count > 0 {
            Some(i64::from(count))
        } else {
            None
        };
        let _ = win.set_badge_count(badge);
    }
}
