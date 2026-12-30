//! AloLite Core — UI-independent Tokio `CoreEngine`, IPC DTOs, settings, and autoreply.

pub mod core;

/// Shared embedded PNG bytes for the application icon (avoids duplicating across crates).
pub const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/app_icon.png");

pub use core::{
    AppSettings, CallAudioMode, CoreBootstrapSnapshot, CoreEngine, CoreEngineBuilder, CoreEvent,
    CoreEventDto, CoreEventSink, CoreImageData, CoreStatus, DevDiagnosticsSnapshot,
    ImportSummaryDto, LocalHttpServerFuture, LocalHttpServerStarter, NoopEventSink,
    StorageUsageBreakdown,
};
