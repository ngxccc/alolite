//! Shared Linux session D-Bus connection and StatusNotifierWatcher tray host monitor.
//!
//! All Linux desktop host subsystems (`idle`, `launcher_badge`, `system_theme`,
//! `screenshot::linux`, and `TrayHostMonitor`) share a single lazily-opened session
//! `zbus::Connection` instead of opening independent D-Bus sockets.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(target_os = "linux")]
use std::sync::OnceLock;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
static SESSION_BUS: OnceLock<tokio::sync::Mutex<Option<Arc<zbus::Connection>>>> = OnceLock::new();

/// Returns a shared session D-Bus connection, opening it lazily within `timeout`.
/// The internal lock is never held across D-Bus RPC calls.
#[cfg(target_os = "linux")]
pub async fn session_connection(timeout: Duration) -> Option<Arc<zbus::Connection>> {
    let slot = SESSION_BUS.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = slot.lock().await;
    if let Some(conn) = guard.as_ref() {
        return Some(Arc::clone(conn));
    }
    match tokio::time::timeout(timeout, zbus::Connection::session()).await {
        Ok(Ok(conn)) => {
            let shared = Arc::new(conn);
            *guard = Some(Arc::clone(&shared));
            Some(shared)
        }
        _ => None,
    }
}

/// Drops the cached session D-Bus connection if it still matches `failed`,
/// allowing the next caller to reconnect cleanly.
#[cfg(target_os = "linux")]
pub async fn invalidate_session_connection(failed: &Arc<zbus::Connection>) {
    let Some(slot) = SESSION_BUS.get() else {
        return;
    };
    let mut guard = slot.lock().await;
    if guard
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, failed))
    {
        *guard = None;
    }
}

#[cfg(target_os = "linux")]
const WATCHER_BUS_NAME: &str = "org.kde.StatusNotifierWatcher";
#[cfg(target_os = "linux")]
const INITIAL_PROBE_TIMEOUT: Duration = Duration::from_millis(500);
#[cfg(target_os = "linux")]
const RECHECK_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Detects whether the desktop session has an active system tray host.
/// On Linux, probes `org.kde.StatusNotifierWatcher` on the shared session D-Bus
/// so close-to-tray never hides the window into an unreachable tray.
pub struct TrayHostMonitor {
    available: AtomicBool,
}

impl TrayHostMonitor {
    /// Probes initial tray host availability with a bounded timeout on Linux
    /// (always `true` on Windows/macOS) and spawns a periodic background recheck on Linux.
    pub fn start() -> Arc<Self> {
        #[cfg(target_os = "linux")]
        let initial = tauri::async_runtime::block_on(probe_tray_host(INITIAL_PROBE_TIMEOUT));

        #[cfg(not(target_os = "linux"))]
        let initial = true;

        let monitor = Arc::new(Self {
            available: AtomicBool::new(initial),
        });

        #[cfg(target_os = "linux")]
        {
            let weak = Arc::downgrade(&monitor);
            tauri::async_runtime::spawn(async move {
                let mut delay_secs: u64 = if initial { 60 } else { 5 };
                loop {
                    tokio::time::sleep(Duration::from_secs(delay_secs)).await;
                    let Some(m) = weak.upgrade() else {
                        break;
                    };
                    let ok = probe_tray_host(RECHECK_PROBE_TIMEOUT).await;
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
async fn probe_tray_host(timeout: Duration) -> bool {
    let Some(conn) = session_connection(timeout).await else {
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
            invalidate_session_connection(&conn).await;
            false
        }
    }
}
