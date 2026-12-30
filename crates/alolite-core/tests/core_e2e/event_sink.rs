use std::sync::{Arc, Mutex};

use alolite_core::{CoreEvent, CoreEventSink};

#[derive(Default)]
pub struct RecordingEventSink {
    events: Arc<Mutex<Vec<CoreEvent>>>,
}

impl RecordingEventSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> Vec<CoreEvent> {
        self.events.lock().unwrap().clone()
    }
}

impl CoreEventSink for RecordingEventSink {
    fn emit(&self, ev: CoreEvent) {
        self.events.lock().unwrap().push(ev);
    }
}
