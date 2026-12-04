use std::sync::Arc;

use alolite_core::{CoreEvent, CoreEventDto, CoreEventSink};
use tauri::{AppHandle, Emitter};

use crate::tray::TrayController;

pub struct TauriEventSink {
    pub app: AppHandle,
    pub tray: Option<Arc<TrayController>>,
}

impl CoreEventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        if let Some(tray) = &self.tray {
            tray.handle_core_event(&event);
        }
        let dto = CoreEventDto::from(event);
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort Tauri event emit; webview may be closing"
        )]
        let _ = self.app.emit("core-event", dto);
    }
}
