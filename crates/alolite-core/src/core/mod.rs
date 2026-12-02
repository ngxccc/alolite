//! UI-agnostic application core engine and domain events.
//!
//! Keeps all protocol, session, WebSocket, long-poll, SQLite persistence, and image decoding
//! completely decoupled from UI toolkits so `alolite-desktop` (Tauri v2, optional `--api-port`)
//! and `alolite-mcp` (headless MCP stdio server) share one runtime owner.

pub mod autoreply;
pub mod engine;
pub mod events;
pub mod ipc;
pub mod settings;
pub mod stickers;

pub use crate::services::call_media::engine::CallAudioMode;
pub use autoreply::{
    load_autoreply_rules, match_autoreply_rule, save_autoreply_rules, AutoReplyRule,
    AutoReplyRuleSet,
};
pub use engine::{CoreEngine, CoreEngineBuilder, CoreStatus};
pub use events::{CallPhase, CoreEvent, CoreEventSink, CoreImageData, NoopEventSink};
pub use ipc::{
    CoreBootstrapSnapshot, CoreEventDto, DevCryptoInfo, DevDiagnosticsSnapshot, ImportSummaryDto,
    PinnedPackMeta,
};
pub use settings::AppSettings;
