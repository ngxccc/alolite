//! Detects whether the desktop session has an active system tray host.
//! On Linux (e.g. stock GNOME without an AppIndicator extension), no process owns
//! `org.kde.StatusNotifierWatcher` on the session D-Bus; probing prevents hiding
//! the window into an unreachable tray.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(target_os = "linux")]
const WATCHER_BUS_NAME: &str = "org.kde.StatusNotifierWatcher";

#[cfg(target_os = "linux")]
const INITIAL_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(target_os = "linux")]
const RECHECK_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

pub struct TrayHostMonitor {
    available: AtomicBool,
}

impl TrayHostMonitor {
    /// Probes initial tray host availability with a bounded timeout on Linux
    /// (always `true` on Windows/macOS) and spawns a periodic background recheck on Linux.
    pub fn start() -> Arc<Self> {
        #[cfg(target_os = "linux")]
        let (initial, mut conn) = tauri::async_runtime::block_on(async {
            let mut conn = None;
            let ok = probe_tray_host_with_conn(&mut conn, INITIAL_PROBE_TIMEOUT).await;
            (ok, conn)
        });

        #[cfg(not(target_os = "linux"))]
        let initial = true;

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
                    let Some(m) = weak.upgrade() else {
                        break;
                    };
                    let ok = probe_tray_host_with_conn(&mut conn, RECHECK_PROBE_TIMEOUT).await;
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

#[cfg(target_os = "linux")]
async fn probe_tray_host_with_conn(
    conn_slot: &mut Option<zbus::Connection>,
    timeout: std::time::Duration,
) -> bool {
    if conn_slot.is_none() {
        match tokio::time::timeout(timeout, zbus::Connection::session()).await {
            Ok(Ok(conn)) => *conn_slot = Some(conn),
            _ => return false,
        }
    }

    let Some(conn) = conn_slot.as_ref() else {
        return false;
    };

    let call = conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(WATCHER_BUS_NAME,),
    );
    match tokio::time::timeout(timeout, call).await {
        Ok(Ok(reply)) => reply.body().deserialize::<bool>().unwrap_or(false),
        Ok(Err(_)) | Err(_) => {
            *conn_slot = None;
            false
        }
    }
}
