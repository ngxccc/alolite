use std::sync::Arc;
use std::time::Duration;

use alolite_core::core::CallPhase;
use alolite_core::{CoreEvent, CoreEventSink};
use tauri::{AppHandle, Emitter};

use crate::notifications::NotificationController;
use crate::tray::TrayController;

const UPDATE_RESTART_EXIT_DELAY: Duration = Duration::from_millis(400);

pub struct TauriEventSink {
    pub app: AppHandle,
    pub tray: Option<Arc<TrayController>>,
    pub notifications: Arc<NotificationController>,
}

impl CoreEventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        let should_exit_for_restart = matches!(event, CoreEvent::UpdateAppliedAndRestarting(_));
        let should_close_call_pip = matches!(
            event,
            CoreEvent::CallStateChanged {
                phase: CallPhase::Idle,
                ..
            } | CoreEvent::LoggedOut
        );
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
        if should_close_call_pip {
            crate::call_pip::close_window(&self.app);
        }
        if should_exit_for_restart {
            let app = self.app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(UPDATE_RESTART_EXIT_DELAY).await;
                app.exit(0);
            });
        }
    }
}
