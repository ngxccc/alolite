//! Typed [`CoreEngine`] actions shared by MCP JSON-RPC tool calls and local HTTP REST routes.
//!
//! Keeps REST handlers and JSON-RPC handlers decoupled from one another so neither adapter
//! round-trips arguments or results through intermediate tool-call JSON payloads.

use crate::core::{AutoReplyRule, CoreEngine};
use serde_json::{json, Value};

/// Build the status payload returned by `zalo_status`, `GET /api/v1/status`, and `GET /health`.
pub async fn status(engine: &CoreEngine) -> Value {
    let st = engine.status().await;
    json!({
        "ok": true,
        "app": st.app,
        "version": st.version,
        "logged_in": st.logged_in,
        "uin": st.uin,
        "display_name": st.display_name,
        "threads_in_db": st.threads_in_db,
    })
}

/// List up to `limit` (clamped at 500) recent thread summaries from local storage.
pub async fn list_threads(engine: &CoreEngine, limit: usize) -> Value {
    let clamped = limit.min(500);
    let threads = engine.list_threads(5).await;
    let items: Vec<Value> = threads
        .into_iter()
        .take(clamped)
        .map(|t| {
            json!({
                "id": t.id,
                "name": t.name,
                "is_group": t.is_group,
                "preview": t.preview,
                "time": t.time,
                "message_count": t.messages.len(),
            })
        })
        .collect();
    json!({ "threads": items })
}

/// Fetch up to `limit` (clamped at 500) messages for `thread_id`, returning `(is_error, payload)`.
pub async fn get_messages(engine: &CoreEngine, thread_id: &str, limit: usize) -> (bool, Value) {
    let clamped = limit.min(500);
    match engine.get_messages(thread_id, clamped).await {
        Ok(msgs) => (false, json!({ "thread_id": thread_id, "messages": msgs })),
        Err(e) => (true, json!({ "error": e.to_string() })),
    }
}

/// Search up to `limit` (clamped at 200) stored messages matching `query`, returning `(is_error, payload)`.
pub async fn search_messages(engine: &CoreEngine, query: &str, limit: usize) -> (bool, Value) {
    let clamped = limit.min(200);
    match engine.search_messages(query, clamped).await {
        Ok(hits) => (false, json!({ "query": query, "results": hits })),
        Err(e) => (true, json!({ "error": e.to_string() })),
    }
}

/// Send a plain-text message to a user or group thread, returning `(is_error, payload)`.
pub async fn send_message(
    engine: &CoreEngine,
    to_id: &str,
    text: &str,
    is_group: bool,
) -> (bool, Value) {
    match engine.send_text(to_id, text, is_group).await {
        Ok(receipt) => (
            !receipt.is_ok(),
            json!({ "ok": receipt.is_ok(), "to_id": to_id, "receipt": receipt }),
        ),
        Err(e) => (true, json!({ "error": e.to_string() })),
    }
}

/// Execute an auto-reply configuration action (`list`, `add`, or `clear`), returning `(is_error, payload)`.
pub async fn configure_autoreply(
    engine: &CoreEngine,
    action: &str,
    keyword: &str,
    reply_text: &str,
    match_mode: &str,
) -> (bool, Value) {
    match action {
        "list" => (false, json!({ "rules": engine.autoreply_rules() })),
        "clear" => match engine.clear_autoreply_rules().await {
            Ok(rules) => (false, json!({ "ok": true, "rules": rules })),
            Err(e) => (true, json!({ "error": e.to_string() })),
        },
        "add" => match engine
            .add_autoreply_rule(keyword, reply_text, match_mode)
            .await
        {
            Ok(rules) => (false, json!({ "ok": true, "rules": rules })),
            Err(e) => (true, json!({ "error": e.to_string() })),
        },
        _ => (
            true,
            json!({ "error": format!("Unsupported action: {action}") }),
        ),
    }
}

/// Replace and persist the full auto-reply rule list via [`CoreEngine`].
///
/// # Errors
/// Returns an error if writing `autoreply_rules.json` fails.
pub async fn replace_autoreply_rules(
    engine: &CoreEngine,
    rules: Vec<AutoReplyRule>,
) -> anyhow::Result<Vec<AutoReplyRule>> {
    engine.save_autoreply_rules(rules.clone()).await?;
    Ok(rules)
}

/// Build the full local export JSON snapshot (`threads` + `autoreply_rules`).
pub async fn export_snapshot(engine: &CoreEngine) -> Value {
    let threads = engine.list_threads(1000).await;
    let autoreply = engine.autoreply_rules();
    json!({
        "ok": true,
        "exported_at": crate::clock::unix_now(),
        "version": env!("CARGO_PKG_VERSION"),
        "threads": threads,
        "autoreply_rules": autoreply,
    })
}
