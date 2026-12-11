//! AloLite Core — UI-independent Zalo protocol, Tokio `CoreEngine`, SQLite store, and MCP server.

pub mod common;
pub mod core;
pub mod mcp;
pub mod protocol;
pub mod services;
pub mod storage;

/// Shared embedded PNG bytes for the application icon (avoids duplicating across crates).
pub const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/app_icon.png");

pub use common::data_dir::AppPaths;
pub use common::{clock, data_dir, logger};
pub use core::{
    AppSettings, CallAudioMode, CoreBootstrapSnapshot, CoreEngine, CoreEngineBuilder, CoreEvent,
    CoreEventDto, CoreEventSink, CoreImageData, CoreStatus, DevDiagnosticsSnapshot,
    ImportSummaryDto, NoopEventSink,
};
pub use protocol::{
    auth, crypto, endpoints, messaging, param_cipher, registry, session, social, socket, sync,
    wire, ActionAck, ApiDomain, CommandSpec, SendMessageReceipt,
};
