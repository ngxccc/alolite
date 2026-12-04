use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{json, Value};

use super::actions;
use super::jsonrpc::handle_mcp_request;
use crate::core::{AutoReplyRule, CoreEngine};
use crate::protocol::wire::opt_str;
use crate::storage::MessageCursor;

fn parse_json_body<T: serde::de::DeserializeOwned + Default>(
    body: &str,
) -> Result<T, (u16, Value)> {
    if body.trim().is_empty() {
        return Ok(T::default());
    }
    serde_json::from_str::<T>(body).map_err(|e| {
        (
            400,
            json!({
                "ok": false,
                "error": format!("Invalid JSON: {e}")
            }),
        )
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SendMessageBodyWireData {
    to_id: Option<Value>,
    text: Option<Value>,
    is_group: Option<Value>,
}

impl SendMessageBodyWireData {
    fn to_id(&self) -> Option<&str> {
        opt_str(self.to_id.as_ref())
    }

    fn text(&self) -> Option<&str> {
        opt_str(self.text.as_ref())
    }

    fn is_group(&self) -> bool {
        self.is_group
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AutoReplyRestWireData {
    rules: Option<Vec<Value>>,
    action: Option<Value>,
    keyword: Option<Value>,
    reply_text: Option<Value>,
    match_mode: Option<Value>,
}

impl AutoReplyRestWireData {
    fn action(&self) -> &str {
        opt_str(self.action.as_ref()).unwrap_or("list")
    }

    fn keyword(&self) -> &str {
        opt_str(self.keyword.as_ref()).map(str::trim).unwrap_or("")
    }

    fn reply_text(&self) -> &str {
        opt_str(self.reply_text.as_ref())
            .map(str::trim)
            .unwrap_or("")
    }

    fn match_mode(&self) -> &str {
        opt_str(self.match_mode.as_ref()).unwrap_or("contains")
    }
}

pub async fn handle_rest_request(
    engine: &CoreEngine,
    method: &str,
    path_and_query: &str,
    body: &str,
) -> (u16, Value) {
    let (path, query_str) = path_and_query
        .split_once('?')
        .unwrap_or((path_and_query, ""));
    let query_params: HashMap<String, String> = query_str
        .split('&')
        .filter(|s| !s.is_empty())
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((url_decode(k), url_decode(v)))
        })
        .collect();

    match (method, path) {
        ("GET", "/api/v1/status") | ("GET", "/health") => (200, actions::status(engine).await),
        ("GET", "/api/v1/threads") => {
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100);
            (200, actions::list_threads(engine, limit).await)
        }
        ("GET", p) if p.starts_with("/api/v1/threads/") && p.ends_with("/messages") => {
            let tid = p
                .trim_start_matches("/api/v1/threads/")
                .trim_end_matches("/messages")
                .trim_matches('/');
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100);
            let cursor = query_params
                .get("before_ts")
                .and_then(|s| s.parse::<i64>().ok())
                .map(|before_ts| MessageCursor {
                    before_ts,
                    before_msg_id: query_params
                        .get("before_msg_id")
                        .filter(|id| !id.is_empty())
                        .cloned(),
                });
            let (err, val) = actions::get_messages(engine, tid, cursor, limit).await;
            (if err { 400 } else { 200 }, val)
        }
        ("GET", "/api/v1/search") => {
            let q = query_params.get("q").map(String::as_str).unwrap_or("");
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            let (err, val) = actions::search_messages(engine, q, limit).await;
            (if err { 400 } else { 200 }, val)
        }
        ("POST", "/api/v1/messages/send") => {
            let args: SendMessageBodyWireData = match parse_json_body(body) {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let Some(to_id) = args.to_id() else {
                return (400, json!({ "error": "Missing required argument: to_id" }));
            };
            let Some(text) = args.text() else {
                return (400, json!({ "error": "Missing required argument: text" }));
            };
            let (err, val) = actions::send_message(engine, to_id, text, args.is_group()).await;
            (if err { 400 } else { 200 }, val)
        }
        ("GET", "/api/v1/autoreply") => (
            200,
            json!({ "ok": true, "rules": engine.autoreply_rules() }),
        ),
        ("POST", "/api/v1/autoreply") => {
            let payload: AutoReplyRestWireData = match parse_json_body(body) {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            if let Some(raw_rules) = payload.rules {
                let rules: Vec<AutoReplyRule> = raw_rules
                    .into_iter()
                    .filter_map(|v| serde_json::from_value(v).ok())
                    .collect();
                match actions::replace_autoreply_rules(engine, rules).await {
                    Ok(saved) => (200, json!({ "ok": true, "rules": saved })),
                    Err(e) => (500, json!({ "ok": false, "error": e.to_string() })),
                }
            } else {
                let (err, val) = actions::configure_autoreply(
                    engine,
                    payload.action(),
                    payload.keyword(),
                    payload.reply_text(),
                    payload.match_mode(),
                )
                .await;
                (if err { 400 } else { 200 }, val)
            }
        }
        ("GET", "/api/v1/export") => (200, actions::export_snapshot(engine).await),
        ("POST", "/api/v1/mcp") => match serde_json::from_str::<Value>(body) {
            Ok(req) => match handle_mcp_request(engine, &req).await {
                Some(resp) => (200, resp),
                None => (202, json!({ "ok": true })),
            },
            Err(e) => (
                400,
                json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Invalid JSON: {e}") }
                }),
            ),
        },
        _ => (
            404,
            json!({
                "ok": false,
                "error": format!("Endpoint not found: {method} {path}"),
                "available_endpoints": [
                    "GET /api/v1/status",
                    "GET /api/v1/threads",
                    "GET /api/v1/threads/{id}/messages",
                    "GET /api/v1/search?q=<keyword>",
                    "POST /api/v1/messages/send",
                    "GET /api/v1/autoreply",
                    "POST /api/v1/autoreply",
                    "GET /api/v1/export",
                    "POST /api/v1/mcp"
                ]
            }),
        ),
    }
}

fn url_decode(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'+' {
            bytes.push(b' ');
            i += 1;
        } else if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(hex) = std::str::from_utf8(&raw[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    bytes.push(val);
                    i += 3;
                    continue;
                }
            }
            bytes.push(raw[i]);
            i += 1;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
