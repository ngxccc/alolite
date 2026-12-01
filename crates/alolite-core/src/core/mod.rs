//! UI-agnostic application core engine and domain events.
//!
//! Keeps all protocol, session, WebSocket, long-poll, SQLite persistence, and image decoding
//! completely decoupled from `eframe`/`egui` so GUI frontends (egui today, Tauri later) and
//! headless modes (`--mcp`, `--api-port`) share one runtime owner.

pub mod autoreply;
pub mod engine;
pub mod events;
pub mod ipc;
pub mod settings;
pub mod stickers;

pub use autoreply::{
    load_autoreply_rules, match_autoreply_rule, save_autoreply_rules, AutoReplyRule,
};
pub use engine::{CoreEngine, CoreStatus};
pub use events::{CallPhase, CoreEvent, CoreEventSink, CoreImageData, NoopEventSink};
pub use ipc::{
    CoreBootstrapSnapshot, CoreEventDto, DevCryptoInfo, DevDiagnosticsSnapshot, ImportSummaryDto,
    PinnedPackMeta,
};
pub use settings::AppSettings;
