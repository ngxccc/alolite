//! Detects whether the desktop session has an active system tray host.
//!
//! On Linux (e.g. stock GNOME without an AppIndicator extension), no process owns
//! `org.kde.StatusNotifierWatcher` on the session D-Bus. Hiding the window on close
//! or launching `--start-hidden` in that environment would leave the app unreachable,
//! so we probe the watcher and fall back to normal window visibility/exit behavior.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(target_os = "linux")]
const WATCHER_BUS_NAME: &str = "org.kde.StatusNotifierWatcher";

#[cfg(target_os = "linux")]
const DBUS_PROBE_ARGS: &[&str] = &[
    "call",
    "--session",
    "--dest",
    "org.freedesktop.DBus",
    "--object-path",
    "/org/freedesktop/DBus",
    "--method",
    "org.freedesktop.DBus.NameHasOwner",
    WATCHER_BUS_NAME,
];

pub struct TrayHostMonitor {
    available: AtomicBool,
}

impl TrayHostMonitor {
    /// Probes initial tray host availability synchronously (fast D-Bus query on Linux;
    /// always `true` on Windows/macOS) and spawns a periodic background recheck on Linux.
    pub fn start() -> Arc<Self> {
        let initial = probe_tray_host_sync();
        let monitor = Arc::new(Self {
            available: AtomicBool::new(initial),
        });

        #[cfg(target_os = "linux")]
        {
            let weak = Arc::downgrade(&monitor);
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
                interval.tick().await; // skip immediate tick; initial sync probe already ran
                loop {
                    interval.tick().await;
                    let Some(m) = weak.upgrade() else {
                        break;
                    };
                    let ok = probe_tray_host_async().await;
                    m.available.store(ok, Ordering::Relaxed);
                }
            });
        }

        monitor
    }

    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }
}

#[cfg(not(target_os = "linux"))]
fn probe_tray_host_sync() -> bool {
    true
}

#[cfg(target_os = "linux")]
fn parse_gdbus_bool(stdout: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stdout);
    text.contains("true")
}

#[cfg(target_os = "linux")]
fn probe_tray_host_sync() -> bool {
    std::process::Command::new("gdbus")
        .args(DBUS_PROBE_ARGS)
        .output()
        .map(|out| out.status.success() && parse_gdbus_bool(&out.stdout))
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
async fn probe_tray_host_async() -> bool {
    let fut = tokio::process::Command::new("gdbus")
        .args(DBUS_PROBE_ARGS)
        .output();
    match tokio::time::timeout(std::time::Duration::from_secs(3), fut).await {
        Ok(Ok(out)) => out.status.success() && parse_gdbus_bool(&out.stdout),
        _ => false,
    }
}
