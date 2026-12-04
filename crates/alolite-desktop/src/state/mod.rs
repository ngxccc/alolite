//! Desktop-only UI state machines (tray badge tracking, OS notification policy,
//! and shared per-thread mute/hidden/metadata policy state) evicted from `alolite-core`
//! per `ADR-0004`.

pub mod notifications;
pub mod thread_policy;
pub mod tray;
