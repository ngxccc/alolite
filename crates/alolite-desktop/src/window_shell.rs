//! Desktop window shell helpers and boot/unload-safe frontend event buffering.

use std::sync::Mutex;

use alolite_common::logger;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

struct GateInner<T> {
    frontend_ready: bool,
    pending: Option<T>,
}

impl<T> Default for GateInner<T> {
    fn default() -> Self {
        Self {
            frontend_ready: false,
            pending: None,
        }
    }
}

/// Buffers a single latest host event while the main WebView is booting or unloaded,
/// and delivers immediately once the frontend has hydrated via `take_pending`.
pub struct FrontendEventGate<T> {
    inner: Mutex<GateInner<T>>,
}

impl<T> Default for FrontendEventGate<T> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(GateInner::default()),
        }
    }
}

impl<T: Serialize + Clone> FrontendEventGate<T> {
    /// Buffers `payload` while the frontend is booting; once `take_pending` has run,
    /// returns `Some(payload)` so the caller emits it outside the lock.
    pub fn queue_or_ready(&self, payload: T) -> Option<T> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.frontend_ready {
            Some(payload)
        } else {
            guard.pending = Some(payload);
            None
        }
    }

    pub fn record_or_emit(&self, app: &AppHandle, event_name: &str, log_tag: &str, payload: T) {
        if let Some(ready) = self.queue_or_ready(payload) {
            if let Err(err) = app.emit(event_name, ready) {
                logger::log_tag(
                    log_tag,
                    logger::LogLevel::Warn,
                    &format!("failed to emit {event_name}: {err}"),
                );
            }
        }
    }

    pub fn take_pending(&self) -> Option<T> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.frontend_ready = true;
        guard.pending.take()
    }

    /// Marks the main WebView as unloaded (e.g. tray unload) so subsequent
    /// events buffer again until the recreated WebView calls `take_pending`.
    pub fn mark_frontend_unloaded(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.frontend_ready = false;
    }
}

/// Marks all managed frontend event gates as unloaded when the main WebView is destroyed.
pub fn mark_all_frontend_gates_unloaded(app: &AppHandle) {
    if let Some(pending) = app.try_state::<crate::deep_link::PendingDeepLinkState>() {
        pending.mark_frontend_unloaded();
    }
    if let Some(pending) = app.try_state::<crate::screenshot::PendingScreenshotState>() {
        pending.mark_frontend_unloaded();
    }
}

/// Restores and focuses the main application window (routing through tray controller when present).
pub fn focus_main_window(app: &AppHandle) {
    if let Some(state) = app.try_state::<crate::commands::AppCoreState>() {
        if let Some(tray) = &state.tray {
            tray.show_main_window();
            return;
        }
    }
    if let Some(win) = app.get_webview_window("main") {
        if let Err(err) = win.unminimize() {
            logger::log_tag(
                "desktop",
                logger::LogLevel::Warn,
                &format!("unminimize main window: {err}"),
            );
        }
        if let Err(err) = win.show() {
            logger::log_tag(
                "desktop",
                logger::LogLevel::Warn,
                &format!("show main window: {err}"),
            );
        }
        if let Err(err) = win.set_focus() {
            logger::log_tag(
                "desktop",
                logger::LogLevel::Warn,
                &format!("focus main window: {err}"),
            );
        }
    }
    if let Some(state) = app.try_state::<crate::commands::AppCoreState>() {
        state.notifications.on_window_shown();
    }
}

#[cfg(test)]
mod tests {
    use super::FrontendEventGate;

    #[test]
    fn frontend_event_gate_buffers_until_ready_and_rearms_on_unload() {
        let gate = FrontendEventGate::<String>::default();

        assert_eq!(gate.queue_or_ready("first".to_string()), None);
        assert_eq!(gate.queue_or_ready("latest".to_string()), None);
        assert_eq!(gate.take_pending(), Some("latest".to_string()));
        assert_eq!(gate.take_pending(), None);

        assert_eq!(
            gate.queue_or_ready("live".to_string()),
            Some("live".to_string())
        );

        gate.mark_frontend_unloaded();
        assert_eq!(gate.queue_or_ready("after-unload".to_string()), None);
        assert_eq!(gate.take_pending(), Some("after-unload".to_string()));
    }
}
