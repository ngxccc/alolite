//! Detects whether the desktop session has an active system tray host.
//! On Linux (e.g. stock GNOME without an AppIndicator extension), no process owns
//! `org.kde.StatusNotifierWatcher` on the session D-Bus; probing prevents hiding
//! the window into an unreachable tray.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(target_os = "linux")]
const WATCHER_BUS_NAME: &str = "org.kde.StatusNotifierWatcher";

#[cfg(target_os = "linux")]
const DBUS_PROBE_ARGS: &[&str] = &[
    "call",
    "--session",
    "--timeout",
    "2",
    "--dest",
    "org.freedesktop.DBus",
    "--object-path",
    "/org/freedesktop/DBus",
    "--method",
    "org.freedesktop.DBus.NameHasOwner",
    WATCHER_BUS_NAME,
];

#[cfg(target_os = "linux")]
static GDBUS_MISSING: AtomicBool = AtomicBool::new(false);

pub struct TrayHostMonitor {
    available: AtomicBool,
}

impl TrayHostMonitor {
    /// Probes initial tray host availability with a bounded timeout on Linux
    /// (always `true` on Windows/macOS) and spawns a periodic background recheck on Linux.
    pub fn start() -> Arc<Self> {
        let initial = probe_tray_host_sync();
        let monitor = Arc::new(Self {
            available: AtomicBool::new(initial),
        });

        #[cfg(target_os = "linux")]
        {
            let weak = Arc::downgrade(&monitor);
            tauri::async_runtime::spawn(async move {
                // Retry quickly at startup if the panel's StatusNotifierWatcher wasn't ready yet.
                let mut delay_secs: u64 = if initial { 60 } else { 5 };
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
                    if GDBUS_MISSING.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some(m) = weak.upgrade() else {
                        break;
                    };
                    let ok = probe_tray_host_async().await;
                    m.available.store(ok, Ordering::Relaxed);
                    delay_secs = if ok { 60 } else { (delay_secs * 2).min(60) };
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
    String::from_utf8_lossy(stdout).trim().starts_with("(true")
}

#[cfg(target_os = "linux")]
fn probe_tray_host_sync() -> bool {
    if GDBUS_MISSING.load(Ordering::Relaxed) {
        return false;
    }
    match std::process::Command::new("gdbus")
        .args(DBUS_PROBE_ARGS)
        .output()
    {
        Ok(out) => out.status.success() && parse_gdbus_bool(&out.stdout),
        Err(err) => {
            if err.kind() == std::io::ErrorKind::NotFound {
                GDBUS_MISSING.store(true, Ordering::Relaxed);
            }
            false
        }
    }
}

#[cfg(target_os = "linux")]
async fn probe_tray_host_async() -> bool {
    if GDBUS_MISSING.load(Ordering::Relaxed) {
        return false;
    }
    let fut = tokio::process::Command::new("gdbus")
        .args(DBUS_PROBE_ARGS)
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(std::time::Duration::from_secs(3), fut).await {
        Ok(Ok(out)) => out.status.success() && parse_gdbus_bool(&out.stdout),
        Ok(Err(err)) => {
            if err.kind() == std::io::ErrorKind::NotFound {
                GDBUS_MISSING.store(true, Ordering::Relaxed);
            }
            false
        }
        Err(_) => false,
    }
}
