//! Model Context Protocol (MCP) JSON-RPC 2.0 router and `stdio` server loop.

use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::actions;
use crate::core::CoreEngine;
use crate::protocol::wire::{opt_str, WireData};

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
        "zalo_status" => (false, actions::status(engine).await),
        "zalo_list_threads" => {
            let limit = tool_args.limit(50, 500);
            (false, actions::list_threads(engine, limit).await)
        }
        "zalo_get_messages" => {
            let Some(tid) = tool_args.thread_id() else {
                return (
                    true,
                    json!({ "error": "Missing required argument: thread_id" }),
                );
            };
            let limit = tool_args.limit(50, 500);
            actions::get_messages(engine, tid, limit).await
        }
        "zalo_search_messages" => {
            let Some(q) = tool_args.query() else {
                return (true, json!({ "error": "Missing required argument: query" }));
            };
            let limit = tool_args.limit(50, 200);
            actions::search_messages(engine, q, limit).await
        }
        "zalo_send_message" => {
            let Some(to_id) = tool_args.to_id() else {
                return (true, json!({ "error": "Missing required argument: to_id" }));
            };
            let Some(text) = tool_args.text() else {
                return (true, json!({ "error": "Missing required argument: text" }));
            };
            let is_group = tool_args.is_group();
            actions::send_message(engine, to_id, text, is_group).await
        }
        "zalo_configure_autoreply" => {
            actions::configure_autoreply(
                engine,
                tool_args.action(),
                tool_args.keyword(),
                tool_args.reply_text(),
                tool_args.match_mode(),
            )
            .await
        }
        _ => (true, json!({ "error": format!("Unknown tool: {name}") })),
    }
}

async fn process_mcp_line(engine: &CoreEngine, line: &str) -> Result<Option<String>> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let resp = match serde_json::from_str::<Value>(trimmed) {
        Ok(req) => handle_mcp_request(engine, &req).await,
        Err(e) => Some(json!({
            "jsonrpc": "2.0",
            "id": null,
            "error": {
                "code": -32700,
                "message": format!("Parse error: {e}")
            }
        })),
    };
    let Some(r) = resp else {
        return Ok(None);
    };
    let mut out = serde_json::to_string(&r)?;
    out.push('\n');
    Ok(Some(out))
}

/// Serve MCP JSON-RPC 2.0 requests over arbitrary Tokio async streams.
///
/// # Errors
/// Returns an error if reading from `reader` or writing/flushing `writer` fails.
pub async fn serve_mcp_io<R, W>(engine: Arc<CoreEngine>, reader: R, mut writer: W) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let mut lines = BufReader::new(reader);
    let mut buf = String::new();
    loop {
        buf.clear();
        if lines.read_line(&mut buf).await? == 0 {
            break;
        }
        if let Some(out) = process_mcp_line(&engine, &buf).await? {
            writer.write_all(out.as_bytes()).await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

/// Run the MCP JSON-RPC 2.0 server over `stdin`/`stdout` (`alolite-mcp`).
///
/// Blocking `stdin`/`stdout` calls run inside `tokio::task::spawn_blocking` so Tokio
/// worker threads never block (`INV-3`).
///
/// # Errors
/// Returns an error if reading `stdin` or writing/flushing `stdout` fails.
pub async fn run_mcp_stdio_server(engine: Arc<CoreEngine>) -> Result<()> {
    loop {
        let line_opt = tokio::task::spawn_blocking(|| -> std::io::Result<Option<String>> {
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line)? == 0 {
                Ok(None)
            } else {
                Ok(Some(line))
            }
        })
        .await??;

        let Some(line) = line_opt else {
            break;
        };

        if let Some(out) = process_mcp_line(&engine, &line).await? {
            tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                use std::io::Write;
                let mut stdout = std::io::stdout().lock();
                stdout.write_all(out.as_bytes())?;
                stdout.flush()
            })
            .await??;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::data_dir::AppPaths;
    use crate::core::CallAudioMode;
    use crate::protocol::Session;

    #[tokio::test]
    async fn serve_mcp_io_handles_requests_parse_errors_and_eof_over_async_streams() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = tempfile::tempdir().unwrap();
        let session = Session::new(AppPaths::new(dir.path()), false, false, false).unwrap();
        let engine = CoreEngine::builder(session)
            .db_path(":memory:")
            .call_audio_mode(CallAudioMode::Null)
            .persist_settings(false)
            .build();

        let (mut in_tx, in_rx) = tokio::io::duplex(4096);
        let (out_tx, mut out_rx) = tokio::io::duplex(4096);

        let server = tokio::spawn(serve_mcp_io(engine, in_rx, out_tx));
        in_tx
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n{bad-json\n")
            .await
            .unwrap();
        in_tx.shutdown().await.unwrap();

        server.await.unwrap().unwrap();
        let mut resp_bytes = Vec::new();
        out_rx.read_to_end(&mut resp_bytes).await.unwrap();
        let resp_text = String::from_utf8(resp_bytes).unwrap();
        let lines: Vec<Value> = resp_text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[1]["error"]["code"], -32700);
    }
}
