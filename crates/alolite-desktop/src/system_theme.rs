//! Linux desktop dark/light theme watcher via `org.freedesktop.portal.Settings`
//! (`color-scheme`) over D-Bus (`zbus`), with `gsettings` fallback.

use std::sync::atomic::{AtomicU8, Ordering};

const THEME_UNKNOWN: u8 = 0;
const THEME_DARK: u8 = 1;
const THEME_LIGHT: u8 = 2;

static LATEST_SYSTEM_THEME: AtomicU8 = AtomicU8::new(THEME_UNKNOWN);

pub fn latest_system_theme() -> Option<&'static str> {
    match LATEST_SYSTEM_THEME.load(Ordering::Acquire) {
        THEME_DARK => Some("dark"),
        THEME_LIGHT => Some("light"),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
pub fn spawn_theme_watcher(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(linux::run_watcher(app));
}

#[cfg(not(target_os = "linux"))]
pub fn spawn_theme_watcher(_app: tauri::AppHandle) {}

#[cfg(target_os = "linux")]
mod linux {
    use std::pin::Pin;
    use std::time::Duration;

    use alolite_core::logger;
    use tauri::Emitter as _;
    use zbus::export::futures_core::Stream as _;
    use zbus::OwnedVariant;

    const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
    const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
    const PORTAL_IFACE: &str = "org.freedesktop.portal.Settings";
    const APPEARANCE_NS: &str = "org.freedesktop.appearance";
    const COLOR_SCHEME_KEY: &str = "color-scheme";
    const DBUS_TIMEOUT: Duration = Duration::from_secs(3);

    fn map_portal_scheme(val: u32) -> Option<&'static str> {
        match val {
            1 => Some("dark"),
            2 => Some("light"),
            _ => None,
        }
    }

    async fn read_portal_color_scheme(conn: &zbus::Connection) -> Option<&'static str> {
        let proxy = tokio::time::timeout(
            DBUS_TIMEOUT,
            zbus::Proxy::new(conn, PORTAL_BUS, PORTAL_PATH, PORTAL_IFACE),
        )
        .await
        .ok()?
        .ok()?;
        let reply: OwnedVariant = tokio::time::timeout(
            DBUS_TIMEOUT,
            proxy.call("ReadOne", &(APPEARANCE_NS, COLOR_SCHEME_KEY)),
        )
        .await
        .ok()?
        .ok()?;
        let code = u32::try_from(&reply).ok()?;
        map_portal_scheme(code)
    }

    async fn read_gsettings_color_scheme() -> Option<&'static str> {
        let out = tokio::time::timeout(
            DBUS_TIMEOUT,
            tokio::process::Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "color-scheme"])
                .output(),
        )
        .await
        .ok()?
        .ok()?;
        if !out.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let trimmed = stdout.trim().trim_matches('\'');
        match trimmed {
            "prefer-dark" => Some("dark"),
            "prefer-light" | "default" => Some("light"),
            _ => None,
        }
    }

    fn emit_if_changed(
        app: &tauri::AppHandle,
        last_sent: &mut Option<&'static str>,
        theme: &'static str,
    ) {
        if *last_sent == Some(theme) {
            return;
        }
        *last_sent = Some(theme);
        let code = match theme {
            "dark" => super::THEME_DARK,
            "light" => super::THEME_LIGHT,
            _ => super::THEME_UNKNOWN,
        };
        super::LATEST_SYSTEM_THEME.store(code, super::Ordering::Release);
        if let Err(err) = app.emit("alolite://system-theme", theme) {
            logger::log_tag(
                "theme",
                logger::LogLevel::Warn,
                &format!("failed to emit system theme event: {err}"),
            );
        }
    }

    async fn next_signal(stream: &mut zbus::proxy::SignalStream<'_>) -> Option<zbus::Message> {
        std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
    }

    pub(super) async fn run_watcher(app: tauri::AppHandle) {
        let mut last_sent: Option<&'static str> = None;

        let Ok(Ok(conn)) = tokio::time::timeout(DBUS_TIMEOUT, zbus::Connection::session()).await
        else {
            if let Some(theme) = read_gsettings_color_scheme().await {
                emit_if_changed(&app, &mut last_sent, theme);
            }
            return;
        };

        if let Some(theme) = read_portal_color_scheme(&conn).await {
            emit_if_changed(&app, &mut last_sent, theme);
        } else if let Some(theme) = read_gsettings_color_scheme().await {
            emit_if_changed(&app, &mut last_sent, theme);
        }

        let Ok(Ok(proxy)) = tokio::time::timeout(
            DBUS_TIMEOUT,
            zbus::Proxy::new(&conn, PORTAL_BUS, PORTAL_PATH, PORTAL_IFACE),
        )
        .await
        else {
            return;
        };

        let Ok(mut stream) = proxy.receive_signal("SettingChanged").await else {
            return;
        };

        while let Some(msg) = next_signal(&mut stream).await {
            let Ok((ns, key, val)) = msg.body().deserialize::<(String, String, OwnedVariant)>()
            else {
                continue;
            };
            if ns != APPEARANCE_NS || key != COLOR_SCHEME_KEY {
                continue;
            }
            if let Some(theme) = u32::try_from(&val).ok().and_then(map_portal_scheme) {
                emit_if_changed(&app, &mut last_sent, theme);
            } else if let Some(theme) = read_gsettings_color_scheme().await {
                emit_if_changed(&app, &mut last_sent, theme);
            }
        }
    }
}
