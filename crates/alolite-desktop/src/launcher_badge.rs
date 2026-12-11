//! Cross-platform taskbar/launcher unread badge updater.
//! Windows uses `set_overlay_icon`; Linux emits `com.canonical.Unity.LauncherEntry.Update`
//! on session D-Bus via `zbus` alongside `set_badge_count`; macOS uses `set_badge_count`.

use tauri::{AppHandle, Manager};

#[cfg(target_os = "linux")]
const DBUS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(target_os = "linux")]
static SESSION_BUS: std::sync::OnceLock<tokio::sync::Mutex<Option<zbus::Connection>>> =
    std::sync::OnceLock::new();

/// Updates the OS taskbar/launcher badge asynchronously (called from a serialized worker).
pub async fn update_launcher_badge_async(app: &AppHandle, count: u32) {
    #[cfg(target_os = "windows")]
    update_windows_overlay(app, count);

    #[cfg(target_os = "linux")]
    update_linux_launcher_async(app, count).await;

    #[cfg(target_os = "macos")]
    update_macos_badge(app, count);
}

/// Clears the OS taskbar/launcher badge before process exit without blocking the UI thread.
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
    let overlay = crate::state::tray::BadgeIconCompositor::overlay_badge_for_count(count)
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
async fn emit_unity_launcher_badge(count: u32) {
    let bus_slot = SESSION_BUS.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = bus_slot.lock().await;
    if guard.is_none() {
        match tokio::time::timeout(DBUS_TIMEOUT, zbus::Connection::session()).await {
            Ok(Ok(conn)) => *guard = Some(conn),
            _ => return,
        }
    }

    let Some(conn) = guard.as_ref() else {
        return;
    };

    let desktop_uri = linux_desktop_uri();
    let mut props: std::collections::HashMap<&str, zbus::Variant<'_>> =
        std::collections::HashMap::with_capacity(2);
    props.insert("count", zbus::Variant::I64(i64::from(count)));
    props.insert("count-visible", zbus::Variant::Bool(count > 0));

    let res = tokio::time::timeout(
        DBUS_TIMEOUT,
        conn.emit_signal(
            None::<&str>,
            "/com/canonical/Unity/LauncherEntry",
            "com.canonical.Unity.LauncherEntry",
            "Update",
            &(desktop_uri.as_str(), props),
        ),
    )
    .await;
    if !matches!(res, Ok(Ok(()))) {
        *guard = None;
    }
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

    emit_unity_launcher_badge(count).await;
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
    tauri::async_runtime::spawn(emit_unity_launcher_badge(0));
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
