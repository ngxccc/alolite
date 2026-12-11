//! OS session-lock and user-idle detection for automatic anti-peeking protection.
//!
//! - Windows: direct Win32 FFI (`WTSQuerySessionInformationW` + `GetLastInputInfo`).
//! - Linux: session D-Bus (`org.freedesktop.ScreenSaver`, `org.gnome.ScreenSaver`,
//!   `org.gnome.Mutter.IdleMonitor`) via `zbus`.
//! - Other platforms: gracefully reports unavailable without failing.

use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub const SYSTEM_IDLE_EVENT: &str = "system-idle";
const IDLE_POLL_INTERVAL: Duration = Duration::from_secs(5);
const DEFAULT_IDLE_BLUR_THRESHOLD_SECS: u64 = 180;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleSnapshot {
    pub session_locked: bool,
    pub idle_secs: Option<u64>,
}

impl IdleSnapshot {
    #[allow(dead_code, reason = "used on targets without native idle probes")]
    pub const fn unavailable() -> Self {
        Self {
            session_locked: false,
            idle_secs: None,
        }
    }
}

/// Returns `true` when the OS session is locked or user input has been idle for at least
/// `idle_threshold_secs`.
pub fn should_blur_for_idle(snapshot: IdleSnapshot, idle_threshold_secs: u64) -> bool {
    snapshot.session_locked
        || snapshot
            .idle_secs
            .is_some_and(|secs| secs >= idle_threshold_secs)
}

/// Spawns a lightweight background loop that polls OS lock/idle state and emits
/// `system-idle` (`bool`) to the frontend only when the state transitions.
pub fn spawn_idle_watcher(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last_idle: Option<bool> = None;
        #[cfg(target_os = "linux")]
        let mut linux_prober = linux::LinuxIdleProber::new();
        let mut interval = tokio::time::interval(IDLE_POLL_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            interval.tick().await;
            let main_visible = app
                .get_webview_window("main")
                .and_then(|win| win.is_visible().ok())
                .unwrap_or(false);
            if !main_visible {
                continue;
            }

            #[cfg(target_os = "linux")]
            let snapshot = linux_prober.probe_dbus().await;
            #[cfg(not(target_os = "linux"))]
            let snapshot = probe_system_idle().await;

            let is_idle = should_blur_for_idle(snapshot, DEFAULT_IDLE_BLUR_THRESHOLD_SECS);
            if last_idle != Some(is_idle) {
                last_idle = Some(is_idle);
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort UI notification on OS idle state change"
                )]
                let _ = app.emit(SYSTEM_IDLE_EVENT, is_idle);
            }
        }
    });
}

#[cfg(target_os = "windows")]
async fn probe_system_idle() -> IdleSnapshot {
    tokio::task::spawn_blocking(win32::probe_sync)
        .await
        .unwrap_or_else(|_| IdleSnapshot::unavailable())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
async fn probe_system_idle() -> IdleSnapshot {
    IdleSnapshot::unavailable()
}

#[cfg(target_os = "windows")]
mod win32 {
    use super::IdleSnapshot;
    use std::ffi::c_void;

    const WTS_CURRENT_SERVER_HANDLE: *mut c_void = std::ptr::null_mut();
    const WTS_CURRENT_SESSION: u32 = u32::MAX;
    const WTS_SESSION_INFO_EX: u32 = 25;
    const WTS_SESSIONSTATE_LOCK: i32 = 0;

    #[repr(C)]
    #[allow(dead_code, reason = "Win32 LASTINPUTINFO FFI layout")]
    struct LastInputInfo {
        cb_size: u32,
        dw_time: u32,
    }

    #[repr(C)]
    #[allow(dead_code, reason = "Win32 WTSINFOEX_LEVEL1_W FFI header layout")]
    struct WtsInfoExLevel1WHeader {
        session_id: u32,
        session_state: i32,
        session_flags: i32,
    }

    #[repr(C)]
    struct WtsInfoExWHeader {
        level: u32,
        data: WtsInfoExLevel1WHeader,
    }

    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSQuerySessionInformationW(
            h_server: *mut c_void,
            session_id: u32,
            wts_info_class: u32,
            pp_buffer: *mut *mut c_void,
            p_bytes_returned: *mut u32,
        ) -> i32;
        fn WTSFreeMemory(p_memory: *mut c_void);
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }

    fn session_locked() -> bool {
        let mut buffer: *mut c_void = std::ptr::null_mut();
        let mut bytes_returned: u32 = 0;
        // SAFETY: Win32 fills `buffer` with a WTS-allocated WTSINFOEXW struct of size
        // `bytes_returned`; we verify length before unaligned read and always free via WTSFreeMemory.
        unsafe {
            let ok = WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION,
                WTS_SESSION_INFO_EX,
                &mut buffer,
                &mut bytes_returned,
            );
            if ok == 0 || buffer.is_null() {
                return false;
            }
            let locked = (bytes_returned as usize) >= std::mem::size_of::<WtsInfoExWHeader>() && {
                let header = buffer.cast::<WtsInfoExWHeader>().read_unaligned();
                header.level == 1 && header.data.session_flags == WTS_SESSIONSTATE_LOCK
            };
            WTSFreeMemory(buffer);
            locked
        }
    }

    fn input_idle_secs() -> Option<u64> {
        let mut info = LastInputInfo {
            cb_size: std::mem::size_of::<LastInputInfo>() as u32,
            dw_time: 0,
        };
        // SAFETY: `info` is properly initialized with its exact struct size for GetLastInputInfo.
        let ok = unsafe { GetLastInputInfo(&mut info) };
        if ok == 0 {
            return None;
        }
        // SAFETY: `GetTickCount` takes no pointers and returns monotonic millisecond ticks.
        let now_ms = unsafe { GetTickCount() };
        let elapsed_ms = now_ms.wrapping_sub(info.dw_time);
        Some(u64::from(elapsed_ms / 1000))
    }

    pub(super) fn probe_sync() -> IdleSnapshot {
        let locked = session_locked();
        let idle_secs = if locked { None } else { input_idle_secs() };
        IdleSnapshot {
            session_locked: locked,
            idle_secs,
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::IdleSnapshot;
    use std::time::Duration;

    const DBUS_TIMEOUT: Duration = Duration::from_secs(2);

    #[derive(Clone, Copy)]
    enum ScreensaverBackend {
        Freedesktop,
        Gnome,
    }

    #[derive(Clone, Copy)]
    enum IdleBackend {
        Mutter,
        Freedesktop,
    }

    pub(super) struct LinuxIdleProber {
        conn: Option<zbus::Connection>,
        screensaver: Option<ScreensaverBackend>,
        idle_monitor: Option<IdleBackend>,
    }

    impl LinuxIdleProber {
        pub(super) fn new() -> Self {
            Self {
                conn: None,
                screensaver: None,
                idle_monitor: None,
            }
        }

        pub(super) async fn probe_dbus(&mut self) -> IdleSnapshot {
            if self.conn.is_none() {
                match tokio::time::timeout(DBUS_TIMEOUT, zbus::Connection::session()).await {
                    Ok(Ok(conn)) => self.conn = Some(conn),
                    _ => return IdleSnapshot::unavailable(),
                }
            }
            let Some(conn) = self.conn.as_ref() else {
                return IdleSnapshot::unavailable();
            };

            let screensaver_res = query_screensaver(conn, &mut self.screensaver).await;
            if screensaver_res == Some(true) {
                return IdleSnapshot {
                    session_locked: true,
                    idle_secs: None,
                };
            }

            let idle_secs = query_idle_secs(conn, &mut self.idle_monitor).await;
            if screensaver_res.is_none() && idle_secs.is_none() {
                // Both probes failed; drop cached connection so the next tick reconnects cleanly.
                self.conn = None;
            }

            IdleSnapshot {
                session_locked: false,
                idle_secs,
            }
        }
    }

    async fn query_screensaver(
        conn: &zbus::Connection,
        cached: &mut Option<ScreensaverBackend>,
    ) -> Option<bool> {
        if let Some(backend) = *cached {
            if let Some(active) = query_screensaver_backend(conn, backend).await {
                return Some(active);
            }
            *cached = None;
        }
        for backend in [ScreensaverBackend::Freedesktop, ScreensaverBackend::Gnome] {
            if let Some(active) = query_screensaver_backend(conn, backend).await {
                *cached = Some(backend);
                return Some(active);
            }
        }
        None
    }

    async fn query_idle_secs(
        conn: &zbus::Connection,
        cached: &mut Option<IdleBackend>,
    ) -> Option<u64> {
        if let Some(backend) = *cached {
            if let Some(secs) = query_idle_backend(conn, backend).await {
                return Some(secs);
            }
            *cached = None;
        }
        for backend in [IdleBackend::Mutter, IdleBackend::Freedesktop] {
            if let Some(secs) = query_idle_backend(conn, backend).await {
                *cached = Some(backend);
                return Some(secs);
            }
        }
        None
    }

    async fn query_screensaver_backend(
        conn: &zbus::Connection,
        backend: ScreensaverBackend,
    ) -> Option<bool> {
        match backend {
            ScreensaverBackend::Freedesktop => {
                query_screensaver_active(
                    conn,
                    "org.freedesktop.ScreenSaver",
                    "/org/freedesktop/ScreenSaver",
                    "org.freedesktop.ScreenSaver",
                )
                .await
            }
            ScreensaverBackend::Gnome => {
                query_screensaver_active(
                    conn,
                    "org.gnome.ScreenSaver",
                    "/org/gnome/ScreenSaver",
                    "org.gnome.ScreenSaver",
                )
                .await
            }
        }
    }

    async fn query_idle_backend(conn: &zbus::Connection, backend: IdleBackend) -> Option<u64> {
        match backend {
            IdleBackend::Mutter => query_mutter_idle_secs(conn).await,
            IdleBackend::Freedesktop => query_freedesktop_idle_secs(conn).await,
        }
    }

    async fn query_screensaver_active(
        conn: &zbus::Connection,
        dest: &str,
        path: &str,
        iface: &str,
    ) -> Option<bool> {
        let reply = tokio::time::timeout(
            DBUS_TIMEOUT,
            conn.call_method(Some(dest), path, Some(iface), "GetActive", &()),
        )
        .await
        .ok()?
        .ok()?;
        reply.body().deserialize::<bool>().ok()
    }

    async fn query_mutter_idle_secs(conn: &zbus::Connection) -> Option<u64> {
        let reply = tokio::time::timeout(
            DBUS_TIMEOUT,
            conn.call_method(
                Some("org.gnome.Mutter.IdleMonitor"),
                "/org/gnome/Mutter/IdleMonitor/Core",
                Some("org.gnome.Mutter.IdleMonitor"),
                "GetIdletime",
                &(),
            ),
        )
        .await
        .ok()?
        .ok()?;
        let idle_ms = reply.body().deserialize::<u64>().ok()?;
        Some(idle_ms / 1000)
    }

    async fn query_freedesktop_idle_secs(conn: &zbus::Connection) -> Option<u64> {
        let reply = tokio::time::timeout(
            DBUS_TIMEOUT,
            conn.call_method(
                Some("org.freedesktop.ScreenSaver"),
                "/org/freedesktop/ScreenSaver",
                Some("org.freedesktop.ScreenSaver"),
                "GetSessionIdleTime",
                &(),
            ),
        )
        .await
        .ok()?
        .ok()?;
        let idle_secs = reply.body().deserialize::<u32>().ok()?;
        Some(u64::from(idle_secs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_blur_when_locked_or_idle_past_threshold() {
        assert!(!should_blur_for_idle(IdleSnapshot::unavailable(), 180));
        assert!(!should_blur_for_idle(
            IdleSnapshot {
                session_locked: false,
                idle_secs: Some(179),
            },
            180
        ));
        assert!(should_blur_for_idle(
            IdleSnapshot {
                session_locked: false,
                idle_secs: Some(180),
            },
            180
        ));
        assert!(should_blur_for_idle(
            IdleSnapshot {
                session_locked: true,
                idle_secs: Some(0),
            },
            180
        ));
    }
}
