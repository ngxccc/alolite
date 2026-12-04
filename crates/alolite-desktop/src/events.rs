use alolite_core::{CoreEvent, CoreEventDto, CoreEventSink};
use tauri::{AppHandle, Emitter};

pub struct TauriEventSink {
    pub app: AppHandle,
}

impl CoreEventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        let dto = CoreEventDto::from(event);
        drop(self.app.emit("core-event", dto));
    }
}
