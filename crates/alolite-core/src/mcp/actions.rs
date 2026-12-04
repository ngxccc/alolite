use crate::core::{AutoReplyRule, CoreEngine};
use crate::storage::MessageCursor;
use serde_json::{json, Value};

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

pub async fn get_messages(
    engine: &CoreEngine,
    thread_id: &str,
    cursor: Option<MessageCursor>,
    limit: usize,
) -> (bool, Value) {
    let clamped = limit.min(500);
    match engine.get_messages_page(thread_id, cursor, clamped).await {
        Ok(page) => (
            false,
            json!({
                "thread_id": thread_id,
                "messages": page.messages,
                "has_more": page.has_more,
                "next_cursor": page.next_cursor,
            }),
        ),
        Err(e) => (true, json!({ "error": e.to_string() })),
    }
}

pub async fn search_messages(engine: &CoreEngine, query: &str, limit: usize) -> (bool, Value) {
    let clamped = limit.min(200);
    match engine.search_messages(query, clamped).await {
        Ok(hits) => (false, json!({ "query": query, "results": hits })),
        Err(e) => (true, json!({ "error": e.to_string() })),
    }
}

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

pub async fn replace_autoreply_rules(
    engine: &CoreEngine,
    rules: Vec<AutoReplyRule>,
) -> anyhow::Result<Vec<AutoReplyRule>> {
    engine.save_autoreply_rules(rules.clone()).await?;
    Ok(rules)
}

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
