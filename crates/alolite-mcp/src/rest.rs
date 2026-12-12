use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{json, Value};

use super::actions::{self, McpBackend};
use super::jsonrpc::handle_mcp_request_with_mode;
use alolite_core::core::{AutoReplyRule, CoreEngine};
use alolite_protocol::wire::opt_str;
use alolite_storage::MessageCursor;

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

fn action_to_rest(res: actions::ActionResult) -> (u16, Value) {
    match res {
        Ok(val) => (200, val),
        Err(err) => err.into_rest_response(),
    }
}

pub async fn handle_rest_request(
    engine: &CoreEngine,
    method: &str,
    path_and_query: &str,
    body: &str,
) -> (u16, Value) {
    handle_rest_request_with_mode(engine, method, path_and_query, body, false).await
}

pub async fn handle_rest_request_with_mode(
    engine: &CoreEngine,
    method: &str,
    path_and_query: &str,
    body: &str,
    read_only: bool,
) -> (u16, Value) {
    handle_rest_request_with_config(engine, method, path_and_query, body, read_only).await
}

#[cfg(test)]
pub(super) async fn handle_rest_request_with<B: McpBackend + ?Sized>(
    backend: &B,
    method: &str,
    path_and_query: &str,
    body: &str,
) -> (u16, Value) {
    handle_rest_request_with_config(backend, method, path_and_query, body, false).await
}

pub(super) async fn handle_rest_request_with_config<B: McpBackend + ?Sized>(
    backend: &B,
    method: &str,
    path_and_query: &str,
    body: &str,
    read_only: bool,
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
        ("GET", "/api/v1/status") | ("GET", "/health") => (200, actions::status(backend).await),
        ("GET", "/api/v1/threads") => {
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100);
            (200, actions::list_threads(backend, limit).await)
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
            action_to_rest(actions::get_messages(backend, tid, cursor, limit).await)
        }
        ("GET", "/api/v1/search") => {
            let q = query_params.get("q").map(String::as_str).unwrap_or("");
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50);
            action_to_rest(actions::search_messages(backend, q, limit).await)
        }
        ("POST", "/api/v1/messages/send") => {
            if read_only {
                return actions::ActionError::Forbidden(
                    "Write operation disabled in read-only mode".into(),
                )
                .into_rest_response();
            }
            let args: SendMessageBodyWireData = match parse_json_body(body) {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let to_id = match actions::require_arg(args.to_id(), "to_id") {
                Ok(v) => v,
                Err(err) => return err.into_rest_response(),
            };
            let text = match actions::require_arg(args.text(), "text") {
                Ok(v) => v,
                Err(err) => return err.into_rest_response(),
            };
            action_to_rest(actions::send_message(backend, to_id, text, args.is_group()).await)
        }
        ("GET", "/api/v1/autoreply") => (200, actions::list_autoreply_rules(backend)),
        ("POST", "/api/v1/autoreply") => {
            if read_only {
                return actions::ActionError::Forbidden(
                    "Write operation disabled in read-only mode".into(),
                )
                .into_rest_response();
            }
            let payload: AutoReplyRestWireData = match parse_json_body(body) {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            if let Some(raw_rules) = payload.rules {
                let rules: Vec<AutoReplyRule> = raw_rules
                    .into_iter()
                    .filter_map(|v| serde_json::from_value(v).ok())
                    .collect();
                if let Err(err) = actions::check_replace_autoreply_rules_guard(rules.len()) {
                    return err.into_rest_response();
                }
                match actions::replace_autoreply_rules(backend, rules).await {
                    Ok(saved) => (200, json!({ "ok": true, "rules": saved })),
                    Err(e) => (500, json!({ "ok": false, "error": e.to_string() })),
                }
            } else {
                action_to_rest(
                    actions::configure_autoreply(
                        backend,
                        payload.action(),
                        payload.keyword(),
                        payload.reply_text(),
                        payload.match_mode(),
                    )
                    .await,
                )
            }
        }
        ("GET", "/api/v1/export") => (200, actions::export_snapshot(backend).await),
        ("POST", "/api/v1/mcp") => match serde_json::from_str::<Value>(body) {
            Ok(req) => match handle_mcp_request_with_mode(backend, &req, read_only).await {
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

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "unit tests assert on deterministic in-memory FakeBackend responses"
)]
mod tests {
    use super::super::actions::test_support::FakeBackend;
    use super::*;

    #[tokio::test]
    async fn rest_routes_decode_queries_and_preserve_error_statuses() {
        let backend = FakeBackend {
            fail_save_rules: Some("disk full".into()),
            ..Default::default()
        };

        let (status, search) =
            handle_rest_request_with(&backend, "GET", "/api/v1/search?q=Hello+MCP", "").await;
        assert_eq!(status, 200);
        assert_eq!(search["results"].as_array().unwrap().len(), 1);

        let (status, rules) =
            handle_rest_request_with(&backend, "GET", "/api/v1/autoreply", "").await;
        assert_eq!(status, 200);
        assert_eq!(rules["ok"], true);
        assert!(rules["rules"].is_array());

        let (status, save_err) =
            handle_rest_request_with(&backend, "POST", "/api/v1/autoreply", r#"{"rules":[]}"#)
                .await;
        assert_eq!(status, 500);
        assert_eq!(save_err["ok"], false);
        assert!(save_err["error"].as_str().unwrap().contains("disk full"));

        let (status, missing_arg) = handle_rest_request_with(
            &backend,
            "POST",
            "/api/v1/messages/send",
            r#"{"to_id":"u1"}"#,
        )
        .await;
        assert_eq!(status, 400);
        assert_eq!(missing_arg["error"], "Missing required argument: text");
    }

    #[tokio::test]
    async fn rest_read_only_mode_blocks_mutating_endpoints_and_mcp_tools() {
        let backend = FakeBackend::default();

        let (status, _) =
            handle_rest_request_with_config(&backend, "GET", "/api/v1/status", "", true).await;
        assert_eq!(status, 200);

        let (status, send_resp) = handle_rest_request_with_config(
            &backend,
            "POST",
            "/api/v1/messages/send",
            r#"{"to_id":"u1","text":"hi"}"#,
            true,
        )
        .await;
        assert_eq!(status, 403);
        assert!(send_resp["error"]
            .as_str()
            .unwrap()
            .contains("read-only mode"));

        let (status, ar_resp) = handle_rest_request_with_config(
            &backend,
            "POST",
            "/api/v1/autoreply",
            r#"{"rules":[]}"#,
            true,
        )
        .await;
        assert_eq!(status, 403);
        assert!(ar_resp["error"]
            .as_str()
            .unwrap()
            .contains("read-only mode"));

        let (status, mcp_resp) = handle_rest_request_with_config(
            &backend,
            "POST",
            "/api/v1/mcp",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"zalo_send_message","arguments":{"to_id":"u1","text":"hi"}}}"#,
            true,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(mcp_resp["result"]["isError"], true);
    }

    #[tokio::test]
    async fn rest_autoreply_replace_rejects_excessive_rule_count() {
        let backend = FakeBackend::default();
        let rules: Vec<Value> = (0..=actions::MAX_AUTOREPLY_RULES)
            .map(|i| {
                json!({
                    "id": format!("r_{i}"),
                    "keyword": format!("kw_{i}"),
                    "match_mode": "contains",
                    "reply_text": "ok",
                    "enabled": true,
                    "scope": "all"
                })
            })
            .collect();
        let body = json!({ "rules": rules }).to_string();
        let (status, resp) =
            handle_rest_request_with_config(&backend, "POST", "/api/v1/autoreply", &body, false)
                .await;
        assert_eq!(status, 400);
        assert!(resp["error"].as_str().unwrap().contains("max 50 rules"));
    }
}
