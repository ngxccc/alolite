//! Local HTTP REST API and Model Context Protocol (MCP) JSON-RPC 2.0 server.
//!
//! Enables third-party tools, automation scripts, and AI agents (Claude Desktop, Cursor, MCP clients)
//! to query threads/messages, search local history, send messages, and configure auto-reply
//! rules over `127.0.0.1` or `stdio`, sharing a single [`CoreEngine`].

use crate::core::{AutoReplyRule, CoreEngine};
use crate::protocol::wire::{opt_str, WireData};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const DEFAULT_API_PORT: u16 = 17890;
const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 1024 * 1024;
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// MCP JSON-RPC 2.0 request envelope.
///
/// # Wire Response Example
/// ```json
/// { "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "zalo_list_threads" } }
/// ```
///
/// # Core Transformation
/// `id` is echoed back verbatim; a request without `id` is a notification and produces no response.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct McpRequestWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "method")]
    pub method: Option<Value>,
    #[serde(rename = "params")]
    pub params: Option<Value>,
}

impl McpRequestWireData {
    /// Request id, echoed into the response.
    pub fn id(&self) -> Option<Value> {
        self.id.clone()
    }

    /// Request method name (empty when absent).
    pub fn method(&self) -> &str {
        self.method.as_ref().and_then(Value::as_str).unwrap_or("")
    }

    /// Request params object (empty object when absent).
    pub fn params(&self) -> Value {
        self.params.clone().unwrap_or_else(|| json!({}))
    }
}

/// MCP `params` object for resource and tool-call requests.
///
/// # Wire Response Example
/// ```json
/// { "uri": "zalo://threads" }
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct McpParamsWireData {
    #[serde(rename = "uri")]
    pub uri: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "arguments")]
    pub arguments: Option<Value>,
}

impl McpParamsWireData {
    /// Resource URI (empty when absent).
    pub fn uri(&self) -> &str {
        self.uri.as_ref().and_then(Value::as_str).unwrap_or("")
    }

    /// Tool name for `tools/call` (empty when absent).
    pub fn tool_name(&self) -> &str {
        self.name.as_ref().and_then(Value::as_str).unwrap_or("")
    }

    /// Tool arguments object (empty object when absent).
    pub fn arguments(&self) -> Value {
        self.arguments.clone().unwrap_or_else(|| json!({}))
    }
}

/// Tool-call `arguments` object shared by every `zalo_*` MCP tool.
///
/// # Wire Response Example
/// ```json
/// { "thread_id": "1234567890", "limit": 50, "query": "hoá đơn" }
/// ```
///
/// # Core Transformation
/// Supplies the per-tool arguments; each accessor carries that tool's default and clamp so the
/// handlers stay free of ad-hoc coercion.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolArgsWireData {
    #[serde(rename = "limit")]
    pub limit: Option<Value>,
    #[serde(rename = "thread_id")]
    pub thread_id: Option<Value>,
    #[serde(rename = "query")]
    pub query: Option<Value>,
    #[serde(rename = "to_id")]
    pub to_id: Option<Value>,
    #[serde(rename = "text")]
    pub text: Option<Value>,
    #[serde(rename = "is_group")]
    pub is_group: Option<Value>,
    #[serde(rename = "action")]
    pub action: Option<Value>,
    #[serde(rename = "keyword")]
    pub keyword: Option<Value>,
    #[serde(rename = "reply_text")]
    pub reply_text: Option<Value>,
    #[serde(rename = "match_mode")]
    pub match_mode: Option<Value>,
}

impl ToolArgsWireData {
    /// `limit` clamped to `max`, defaulting to `default`.
    pub fn limit(&self, default: u64, max: u64) -> usize {
        self.limit
            .as_ref()
            .and_then(Value::as_u64)
            .unwrap_or(default)
            .min(max) as usize
    }

    /// Required `thread_id`.
    pub fn thread_id(&self) -> Option<&str> {
        opt_str(self.thread_id.as_ref())
    }

    /// Required search `query`.
    pub fn query(&self) -> Option<&str> {
        opt_str(self.query.as_ref())
    }

    /// Required send target.
    pub fn to_id(&self) -> Option<&str> {
        opt_str(self.to_id.as_ref())
    }

    /// Required send body.
    pub fn text(&self) -> Option<&str> {
        opt_str(self.text.as_ref())
    }

    /// Whether the send target is a group (default `false`).
    pub fn is_group(&self) -> bool {
        self.is_group
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Auto-reply action, defaulting to `list`.
    pub fn action(&self) -> &str {
        opt_str(self.action.as_ref()).unwrap_or("list")
    }

    /// Trimmed `keyword` for `action = "add"`.
    pub fn keyword(&self) -> &str {
        match opt_str(self.keyword.as_ref()) {
            Some(k) => k.trim(),
            None => "",
        }
    }

    /// Trimmed `reply_text` for `action = "add"`.
    pub fn reply_text(&self) -> &str {
        match opt_str(self.reply_text.as_ref()) {
            Some(r) => r.trim(),
            None => "",
        }
    }

    /// Match mode, defaulting to `contains`.
    pub fn match_mode(&self) -> &str {
        opt_str(self.match_mode.as_ref()).unwrap_or("contains")
    }
}

/// Body of `POST /api/v1/autoreply`: the rule list to persist.
///
/// # Wire Response Example
/// ```json
/// { "rules": [ { "id": "rule_1", "keyword": "giá", "match_mode": "contains", "reply_text": "…" } ] }
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoReplyPayloadWireData {
    #[serde(rename = "rules")]
    pub rules: Option<Vec<Value>>,
}

impl AutoReplyPayloadWireData {
    /// Raw rule objects.
    pub fn rules(&self) -> &[Value] {
        self.rules.as_deref().unwrap_or_default()
    }
}

/// Handle a single MCP JSON-RPC 2.0 request object and return the JSON-RPC response (`None` for notifications).
pub async fn handle_mcp_request(engine: &CoreEngine, req: &Value) -> Option<Value> {
    let request = McpRequestWireData::from_value(req);
    let params = request.params();
    let params_wire = McpParamsWireData::from_value(&params);

    if request.id().is_none() || request.method().starts_with("notifications/") {
        return None;
    }
    let req_id = request.id().unwrap_or(Value::Null);

    let method = request.method();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": "2024-11-05",
                "serverInfo": {
                    "name": "alolite-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "listChanged": false }
                }
            }
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {}
        })),
        "resources/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "resources": [
                    {
                        "uri": "zalo://threads",
                        "name": "Danh sách hội thoại Zalo",
                        "mimeType": "application/json",
                        "description": "Danh sách tất cả cuộc trò chuyện cá nhân, nhóm và Cloud của tôi"
                    },
                    {
                        "uri": "zalo://autoreply",
                        "name": "Quy tắc trả lời tự động",
                        "mimeType": "application/json",
                        "description": "Cấu hình từ khóa tự động trả lời tin nhắn"
                    }
                ]
            }
        })),
        "resources/read" => {
            let uri = params_wire.uri();
            let content = match uri {
                "zalo://threads" => {
                    let threads = engine.list_threads(20).await;
                    serde_json::to_string_pretty(&threads).unwrap_or_else(|_| "[]".into())
                }
                "zalo://autoreply" => {
                    let rules = engine.autoreply_rules();
                    serde_json::to_string_pretty(&rules).unwrap_or_else(|_| "[]".into())
                }
                _ => json!({ "error": format!("Unknown resource URI: {uri}") }).to_string(),
            };
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "contents": [{
                        "uri": uri,
                        "mimeType": "application/json",
                        "text": content
                    }]
                }
            }))
        }
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "tools": [
                    {
                        "name": "zalo_status",
                        "description": "Kiểm tra trạng thái phiên đăng nhập AloLite và thống kê dữ liệu cục bộ",
                        "inputSchema": {
                            "type": "object",
                            "properties": {}
                        }
                    },
                    {
                        "name": "zalo_list_threads",
                        "description": "Liệt kê danh sách hội thoại (cá nhân, nhóm, Cloud của tôi)",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "limit": { "type": "integer", "description": "Số hội thoại tối đa (mặc định 50)" }
                            }
                        }
                    },
                    {
                        "name": "zalo_get_messages",
                        "description": "Đọc lịch sử tin nhắn của một hội thoại từ cơ sở dữ liệu cục bộ",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "thread_id": { "type": "string", "description": "ID hội thoại hoặc nhóm" },
                                "limit": { "type": "integer", "description": "Số tin nhắn gần nhất (mặc định 50)" }
                            },
                            "required": ["thread_id"]
                        }
                    },
                    {
                        "name": "zalo_search_messages",
                        "description": "Tìm kiếm tin nhắn theo từ khóa trên toàn bộ lịch sử lưu trữ",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "query": { "type": "string", "description": "Từ khóa cần tìm" },
                                "limit": { "type": "integer", "description": "Số kết quả tối đa (mặc định 50)" }
                            },
                            "required": ["query"]
                        }
                    },
                    {
                        "name": "zalo_send_message",
                        "description": "Gửi tin nhắn văn bản tới người dùng hoặc nhóm Zalo",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "to_id": { "type": "string", "description": "ID người nhận hoặc nhóm" },
                                "text": { "type": "string", "description": "Nội dung tin nhắn" },
                                "is_group": { "type": "boolean", "description": "true nếu gửi vào nhóm" }
                            },
                            "required": ["to_id", "text"]
                        }
                    },
                    {
                        "name": "zalo_configure_autoreply",
                        "description": "Xem hoặc thêm quy tắc tự động trả lời tin nhắn theo từ khóa",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "action": { "type": "string", "description": "'list', 'add', hoặc 'clear'" },
                                "keyword": { "type": "string", "description": "Từ khóa kích hoạt (khi action='add')" },
                                "reply_text": { "type": "string", "description": "Nội dung tự động trả lời (khi action='add')" },
                                "match_mode": { "type": "string", "description": "'contains', 'exact', hoặc 'prefix'" }
                            },
                            "required": ["action"]
                        }
                    }
                ]
            }
        })),
        "tools/call" => {
            let name = params_wire.tool_name();
            let args = params_wire.arguments();
            let (is_err, payload) = execute_tool_call(engine, name, &args).await;
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "isError": is_err,
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
                    }]
                }
            }))
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {method}")
            }
        })),
    }
}

async fn execute_tool_call(engine: &CoreEngine, name: &str, args: &Value) -> (bool, Value) {
    let tool_args = ToolArgsWireData::from_value(args);
    match name {
        "zalo_status" => {
            let st = engine.status().await;
            (
                false,
                json!({
                    "ok": true,
                    "app": st.app,
                    "version": st.version,
                    "logged_in": st.logged_in,
                    "uin": st.uin,
                    "display_name": st.display_name,
                    "threads_in_db": st.threads_in_db,
                }),
            )
        }
        "zalo_list_threads" => {
            let limit = tool_args.limit(50, 500);
            let threads = engine.list_threads(5).await;
            let items: Vec<Value> = threads
                .into_iter()
                .take(limit)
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
            (false, json!({ "threads": items }))
        }
        "zalo_get_messages" => {
            let Some(tid) = tool_args.thread_id() else {
                return (
                    true,
                    json!({ "error": "Missing required argument: thread_id" }),
                );
            };
            let limit = tool_args.limit(50, 500);
            match engine.get_messages(tid, limit).await {
                Ok(msgs) => (false, json!({ "thread_id": tid, "messages": msgs })),
                Err(e) => (true, json!({ "error": e.to_string() })),
            }
        }
        "zalo_search_messages" => {
            let Some(q) = tool_args.query() else {
                return (true, json!({ "error": "Missing required argument: query" }));
            };
            let limit = tool_args.limit(50, 200);
            match engine.search_messages(q, limit).await {
                Ok(hits) => (false, json!({ "query": q, "results": hits })),
                Err(e) => (true, json!({ "error": e.to_string() })),
            }
        }
        "zalo_send_message" => {
            let Some(to_id) = tool_args.to_id() else {
                return (true, json!({ "error": "Missing required argument: to_id" }));
            };
            let Some(text) = tool_args.text() else {
                return (true, json!({ "error": "Missing required argument: text" }));
            };
            let is_group = tool_args.is_group();
            match engine.send_text(to_id, text, is_group).await {
                Ok(receipt) => (
                    !receipt.is_ok(),
                    json!({ "ok": receipt.is_ok(), "to_id": to_id, "receipt": receipt }),
                ),
                Err(e) => (true, json!({ "error": e.to_string() })),
            }
        }
        "zalo_configure_autoreply" => {
            let action = tool_args.action();
            let mut rules = engine.autoreply_rules();
            match action {
                "list" => (false, json!({ "rules": rules })),
                "clear" => {
                    rules.clear();
                    if let Err(e) = engine.save_autoreply_rules(rules.clone()).await {
                        return (true, json!({ "error": e.to_string() }));
                    }
                    (false, json!({ "ok": true, "rules": rules }))
                }
                "add" => {
                    let kw = tool_args.keyword();
                    let reply = tool_args.reply_text();
                    if kw.is_empty() || reply.is_empty() {
                        return (
                            true,
                            json!({ "error": "Cần cung cấp cả keyword và reply_text" }),
                        );
                    }
                    let mode = tool_args.match_mode().to_string();
                    let rule = AutoReplyRule {
                        id: format!("rule_{}", rules.len() + 1),
                        keyword: kw.to_string(),
                        match_mode: mode,
                        reply_text: reply.to_string(),
                        enabled: true,
                        scope: "all".into(),
                    };
                    rules.push(rule);
                    if let Err(e) = engine.save_autoreply_rules(rules.clone()).await {
                        return (true, json!({ "error": e.to_string() }));
                    }
                    (false, json!({ "ok": true, "rules": rules }))
                }
                _ => (
                    true,
                    json!({ "error": format!("Unsupported action: {action}") }),
                ),
            }
        }
        _ => (true, json!({ "error": format!("Unknown tool: {name}") })),
    }
}

/// Run the MCP JSON-RPC 2.0 server over `stdin`/`stdout` (`alolite-mcp`).
pub async fn run_mcp_stdio_server(engine: Arc<CoreEngine>) -> Result<()> {
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();

    for line_res in stdin.lock().lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => handle_mcp_request(&engine, &req).await,
            Err(e) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": {
                    "code": -32700,
                    "message": format!("Parse error: {e}")
                }
            })),
        };
        if let Some(r) = resp {
            let mut out = serde_json::to_string(&r)?;
            out.push('\n');
            stdout.write_all(out.as_bytes())?;
            stdout.flush()?;
        }
    }
    Ok(())
}

/// Handle a REST API request and return `(status_code, json_body)`.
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
        ("GET", "/api/v1/status") | ("GET", "/health") => {
            let (_, val) = execute_tool_call(engine, "zalo_status", &json!({})).await;
            (200, val)
        }
        ("GET", "/api/v1/threads") => {
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(100);
            let (_, val) =
                execute_tool_call(engine, "zalo_list_threads", &json!({ "limit": limit })).await;
            (200, val)
        }
        ("GET", p) if p.starts_with("/api/v1/threads/") && p.ends_with("/messages") => {
            let tid = p
                .trim_start_matches("/api/v1/threads/")
                .trim_end_matches("/messages")
                .trim_matches('/');
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(100);
            let (err, val) = execute_tool_call(
                engine,
                "zalo_get_messages",
                &json!({ "thread_id": tid, "limit": limit }),
            )
            .await;
            (if err { 400 } else { 200 }, val)
        }
        ("GET", "/api/v1/search") => {
            let q = query_params.get("q").cloned().unwrap_or_default();
            let limit = query_params
                .get("limit")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(50);
            let (err, val) = execute_tool_call(
                engine,
                "zalo_search_messages",
                &json!({ "query": q, "limit": limit }),
            )
            .await;
            (if err { 400 } else { 200 }, val)
        }
        ("POST", "/api/v1/messages/send") => {
            let payload: Value = serde_json::from_str(body).unwrap_or_else(|_| json!({}));
            let (err, val) = execute_tool_call(engine, "zalo_send_message", &payload).await;
            (if err { 400 } else { 200 }, val)
        }
        ("GET", "/api/v1/autoreply") => (
            200,
            json!({ "ok": true, "rules": engine.autoreply_rules() }),
        ),
        ("POST", "/api/v1/autoreply") => {
            let payload: Value = serde_json::from_str(body).unwrap_or_else(|_| json!({}));
            let rules_payload = AutoReplyPayloadWireData::from_value(&payload);
            if rules_payload.rules.is_some() {
                let rules: Vec<AutoReplyRule> = rules_payload
                    .rules()
                    .iter()
                    .filter_map(|v| serde_json::from_value(v.clone()).ok())
                    .collect();
                match engine.save_autoreply_rules(rules.clone()).await {
                    Ok(()) => (200, json!({ "ok": true, "rules": rules })),
                    Err(e) => (500, json!({ "ok": false, "error": e.to_string() })),
                }
            } else {
                let (err, val) =
                    execute_tool_call(engine, "zalo_configure_autoreply", &payload).await;
                (if err { 400 } else { 200 }, val)
            }
        }
        ("GET", "/api/v1/export") => {
            let threads = engine.list_threads(1000).await;
            let autoreply = engine.autoreply_rules();
            (
                200,
                json!({
                    "ok": true,
                    "exported_at": crate::clock::unix_now(),
                    "version": env!("CARGO_PKG_VERSION"),
                    "threads": threads,
                    "autoreply_rules": autoreply,
                }),
            )
        }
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

#[derive(Debug, PartialEq, Eq)]
enum HttpReadError {
    EmptyOrClosed,
    HeaderTooLarge,
    PayloadTooLarge,
    MalformedContentLength,
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedHttpRequest {
    method: String,
    path: String,
    head: String,
    body: String,
}

async fn read_http_request<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> std::result::Result<ParsedHttpRequest, HttpReadError> {
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end;

    loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos;
            break;
        }
        if raw.len() >= MAX_HTTP_HEADER_BYTES {
            return Err(HttpReadError::HeaderTooLarge);
        }
        let n = match tokio::time::timeout(HTTP_READ_TIMEOUT, reader.read(&mut chunk)).await {
            Ok(Ok(n)) => n,
            _ => return Err(HttpReadError::EmptyOrClosed),
        };
        if n == 0 {
            if raw.is_empty() {
                return Err(HttpReadError::EmptyOrClosed);
            }
            header_end = raw.len();
            break;
        }
        raw.extend_from_slice(&chunk[..n]);
    }

    let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let mut lines = head.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    let mut content_length: usize = 0;
    for line in head.lines().skip(1) {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                content_length = val
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| HttpReadError::MalformedContentLength)?;
                if content_length > MAX_HTTP_BODY_BYTES {
                    return Err(HttpReadError::PayloadTooLarge);
                }
            }
        }
    }

    let body_start = (header_end + 4).min(raw.len());
    let mut body_bytes = raw[body_start..].to_vec();
    while body_bytes.len() < content_length {
        let remaining = content_length - body_bytes.len();
        let to_read = remaining.min(chunk.len());
        let n = match tokio::time::timeout(HTTP_READ_TIMEOUT, reader.read(&mut chunk[..to_read]))
            .await
        {
            Ok(Ok(n)) if n > 0 => n,
            _ => break,
        };
        body_bytes.extend_from_slice(&chunk[..n]);
    }
    body_bytes.truncate(content_length);
    let body = String::from_utf8_lossy(&body_bytes).into_owned();

    Ok(ParsedHttpRequest {
        method,
        path,
        head,
        body,
    })
}

/// Spawn the local HTTP REST & MCP server on `127.0.0.1:<port>`.
pub async fn run_local_http_server(engine: Arc<CoreEngine>, port: u16) -> Result<()> {
    let bind_addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&bind_addr).await?;
    let expected_token = std::env::var("ALOLITE_API_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty());

    loop {
        let (mut stream, _) = listener.accept().await?;
        let eng = Arc::clone(&engine);
        let tok = expected_token.clone();
        tokio::spawn(async move {
            let req = match read_http_request(&mut stream).await {
                Ok(r) => r,
                Err(HttpReadError::PayloadTooLarge) => {
                    let body_str = json!({ "ok": false, "error": "Payload Too Large" }).to_string();
                    let resp = format!(
                        "HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body_str.len(),
                        body_str
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                Err(HttpReadError::HeaderTooLarge | HttpReadError::MalformedContentLength) => {
                    let body_str = json!({ "ok": false, "error": "Bad Request" }).to_string();
                    let resp = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body_str.len(),
                        body_str
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                Err(HttpReadError::EmptyOrClosed) => return,
            };

            if req.method == "OPTIONS" {
                let cors = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nContent-Length: 0\r\n\r\n";
                let _ = stream.write_all(cors.as_bytes()).await;
                return;
            }

            if let Some(ref expected) = tok {
                let authorized = req.head.lines().any(|line| {
                    let lower = line.to_ascii_lowercase();
                    if lower.starts_with("authorization:") {
                        let val = line[14..].trim().trim_start_matches("Bearer ").trim();
                        val == expected
                    } else {
                        false
                    }
                });
                if !authorized {
                    let body_str = json!({ "ok": false, "error": "Unauthorized: invalid or missing Bearer token" }).to_string();
                    let resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                        body_str.len(),
                        body_str
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
            }

            let (status, json_val) =
                handle_rest_request(&eng, &req.method, &req.path, &req.body).await;
            let status_text = match status {
                200 => "200 OK",
                202 => "202 Accepted",
                400 => "400 Bad Request",
                404 => "404 Not Found",
                _ => "500 Internal Server Error",
            };
            let body_str = serde_json::to_string(&json_val).unwrap_or_else(|_| "{}".into());
            let resp = format!(
                "HTTP/1.1 {status_text}\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body_str.len(),
                body_str
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        });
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
mod tests {
    use super::*;
    use crate::protocol::Session;
    use crate::storage::{self, MessageStore};

    #[tokio::test]
    async fn read_http_request_handles_large_split_body_and_rejects_oversized() {
        use tokio::io::AsyncWriteExt;

        let large_body = "x".repeat(80 * 1024);
        let req_bytes = format!(
            "POST /api/v1/mcp HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
            large_body.len(),
            large_body
        );
        let (mut client, mut server) = tokio::io::duplex(4096);
        let write_task = tokio::spawn(async move {
            for chunk in req_bytes.as_bytes().chunks(1024) {
                client.write_all(chunk).await.unwrap();
            }
            client.shutdown().await.unwrap();
        });
        let parsed = read_http_request(&mut server).await.unwrap();
        write_task.await.unwrap();
        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.path, "/api/v1/mcp");
        assert_eq!(parsed.body.len(), 80 * 1024);

        let oversized_req = format!(
            "POST /api/v1/mcp HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            MAX_HTTP_BODY_BYTES + 1
        );
        let mut cursor = std::io::Cursor::new(oversized_req.into_bytes());
        assert_eq!(
            read_http_request(&mut cursor).await,
            Err(HttpReadError::PayloadTooLarge)
        );
    }

    #[tokio::test]
    async fn mcp_and_rest_handlers_expose_tools_and_search() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_file = std::env::temp_dir().join(format!("alolite-mcp-test-{nonce}.db"));
        let db_path = db_file.to_str().unwrap();

        {
            let mut store = MessageStore::open(db_path).unwrap();
            store
                .upsert_message(&storage::StoredMessage {
                    msg_id: "m_mcp_1".into(),
                    thread_id: "t_mcp".into(),
                    sender_id: "u1".into(),
                    sender_name: "Alice".into(),
                    text: "Tích hợp MCP và REST API thành công".into(),
                    msg_type: "chat.text".into(),
                    ts: 123456,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }

        let session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
            false,
        )
        .unwrap();
        let engine = CoreEngine::headless(session, db_path);

        let init_resp = handle_mcp_request(
            &engine,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await
        .unwrap();
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "alolite-mcp");

        let tools_resp = handle_mcp_request(
            &engine,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        )
        .await
        .unwrap();
        let tools = tools_resp["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "zalo_search_messages"));
        assert!(!tools.iter().any(|t| t["name"] == "zalo_schedule_message"));

        let (status, search_val) =
            handle_rest_request(&engine, "GET", "/api/v1/search?q=MCP", "").await;
        assert_eq!(status, 200);
        assert_eq!(search_val["results"].as_array().unwrap().len(), 1);

        let _ = std::fs::remove_file(&db_file);
    }
}
