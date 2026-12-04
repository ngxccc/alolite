//! Cross-platform taskbar/launcher unread badge updater.
//! Windows uses `set_overlay_icon`; Linux emits `com.canonical.Unity.LauncherEntry.Update`
//! on session D-Bus alongside `set_badge_count`; macOS uses `set_badge_count`.

use tauri::{AppHandle, Manager};

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
static GDBUS_MISSING: AtomicBool = AtomicBool::new(false);

/// Updates the OS taskbar/launcher badge asynchronously (called from a serialized worker).
pub async fn update_launcher_badge_async(app: &AppHandle, count: u32) {
    #[cfg(target_os = "windows")]
    update_windows_overlay(app, count);

    #[cfg(target_os = "linux")]
    update_linux_launcher_async(app, count).await;

    #[cfg(target_os = "macos")]
    update_macos_badge(app, count);
}

/// Clears the OS taskbar/launcher badge synchronously before process exit.
pub fn clear_launcher_badge_sync(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    update_windows_overlay(app, 0);

    #[cfg(target_os = "linux")]
    clear_linux_launcher_sync(app);

    #[cfg(target_os = "macos")]
    update_macos_badge(app, 0);
}

#[cfg(target_os = "windows")]
fn update_windows_overlay(app: &AppHandle, count: u32) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let overlay =
        alolite_core::core::desktop_tray::BadgeIconCompositor::overlay_badge_for_count(count)
            .map(|icon| tauri::image::Image::new_owned(icon.rgba, icon.width, icon.height));
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort Windows taskbar overlay badge update"
    )]
    let _ = win.set_overlay_icon(overlay);
}

#[cfg(target_os = "linux")]
fn linux_desktop_uri() -> String {
    if let Ok(flatpak_id) = std::env::var("FLATPAK_ID") {
        let trimmed = flatpak_id.trim();
        if !trimmed.is_empty() {
            return format!("application://{trimmed}.desktop");
        }
    }
    "application://alolite.desktop".to_string()
}

#[cfg(target_os = "linux")]
async fn update_linux_launcher_async(app: &AppHandle, count: u32) {
    if let Some(win) = app.get_webview_window("main") {
        let badge = if count > 0 {
            Some(i64::from(count))
        } else {
            None
        };
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort launcher badge count update"
        )]
        let _ = win.set_badge_count(badge);
    }

    if GDBUS_MISSING.load(Ordering::Relaxed) {
        return;
    }

    let visible = if count > 0 { "true" } else { "false" };
    let payload = format!("{{ 'count': <int64 {count}>, 'count-visible': <{visible}> }}");
    let desktop_uri = linux_desktop_uri();
    let fut = tokio::process::Command::new("gdbus")
        .args([
            "emit",
            "--session",
            "--object-path",
            "/com/canonical/Unity/LauncherEntry",
            "--signal",
            "com.canonical.Unity.LauncherEntry.Update",
            &desktop_uri,
            &payload,
        ])
        .kill_on_drop(true)
        .output();
    if let Ok(Err(err)) = tokio::time::timeout(std::time::Duration::from_secs(2), fut).await {
        if err.kind() == std::io::ErrorKind::NotFound {
            GDBUS_MISSING.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(target_os = "linux")]
fn clear_linux_launcher_sync(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort Linux launcher badge clear on exit"
        )]
        let _ = win.set_badge_count(None);
    }
    if GDBUS_MISSING.load(Ordering::Relaxed) {
        return;
    }
    let desktop_uri = linux_desktop_uri();
    if let Err(err) = std::process::Command::new("gdbus")
        .args([
            "emit",
            "--session",
            "--object-path",
            "/com/canonical/Unity/LauncherEntry",
            "--signal",
            "com.canonical.Unity.LauncherEntry.Update",
            &desktop_uri,
            "{ 'count': <int64 0>, 'count-visible': <false> }",
        ])
        .output()
    {
        if err.kind() == std::io::ErrorKind::NotFound {
            GDBUS_MISSING.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(target_os = "macos")]
fn update_macos_badge(app: &AppHandle, count: u32) {
    if let Some(win) = app.get_webview_window("main") {
        let badge = if count > 0 {
            Some(i64::from(count))
        } else {
            None
        };
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort launcher badge count update"
        )]
        let _ = win.set_badge_count(badge);
    }
}
