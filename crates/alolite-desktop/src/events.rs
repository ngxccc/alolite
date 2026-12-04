use std::sync::Arc;

use alolite_core::{CoreEvent, CoreEventSink};
use tauri::{AppHandle, Emitter};

use crate::notifications::NotificationController;
use crate::tray::TrayController;

pub struct TauriEventSink {
    pub app: AppHandle,
    pub tray: Option<Arc<TrayController>>,
    pub notifications: Arc<NotificationController>,
}

impl CoreEventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        if let Some(tray) = &self.tray {
            tray.handle_core_event(&event);
        }
        self.notifications.handle_core_event(&event);
        if let Some(dto) = event.into_dto() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort Tauri event emit; webview may be closing"
            )]
            let _ = self.app.emit("core-event", dto);
        }
    }
}
