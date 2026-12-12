use std::sync::Arc;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::actions::{self, McpBackend};
use alolite_core::CoreEngine;
use alolite_protocol::wire::{opt_str, val_i64, WireData};
use alolite_storage::MessageCursor;

pub(super) const MAX_IPC_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Notifications (requests without `id`) produce no response.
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
    pub fn id(&self) -> Option<Value> {
        self.id.clone()
    }

    pub fn method(&self) -> &str {
        self.method.as_ref().and_then(Value::as_str).unwrap_or("")
    }

    pub fn params(&self) -> Value {
        self.params.clone().unwrap_or_else(|| json!({}))
    }
}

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
    pub fn uri(&self) -> &str {
        self.uri.as_ref().and_then(Value::as_str).unwrap_or("")
    }

    pub fn tool_name(&self) -> &str {
        self.name.as_ref().and_then(Value::as_str).unwrap_or("")
    }

    pub fn arguments(&self) -> Value {
        self.arguments.clone().unwrap_or_else(|| json!({}))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolArgsWireData {
    #[serde(rename = "limit")]
    pub limit: Option<Value>,
    #[serde(rename = "thread_id")]
    pub thread_id: Option<Value>,
    #[serde(rename = "before_ts")]
    pub before_ts: Option<Value>,
    #[serde(rename = "before_msg_id")]
    pub before_msg_id: Option<Value>,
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
    pub fn limit(&self, default: u64, max: u64) -> usize {
        self.limit
            .as_ref()
            .and_then(Value::as_u64)
            .unwrap_or(default)
            .min(max) as usize
    }

    pub fn thread_id(&self) -> Option<&str> {
        opt_str(self.thread_id.as_ref())
    }

    pub fn message_cursor(&self) -> Option<MessageCursor> {
        let before_ts = val_i64(self.before_ts.as_ref())?;
        let before_msg_id = opt_str(self.before_msg_id.as_ref())
            .filter(|id| !id.is_empty())
            .map(str::to_string);
        Some(MessageCursor {
            before_ts,
            before_msg_id,
        })
    }

    pub fn query(&self) -> Option<&str> {
        opt_str(self.query.as_ref())
    }

    pub fn to_id(&self) -> Option<&str> {
        opt_str(self.to_id.as_ref())
    }

    pub fn text(&self) -> Option<&str> {
        opt_str(self.text.as_ref())
    }

    pub fn is_group(&self) -> bool {
        self.is_group
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn action(&self) -> &str {
        opt_str(self.action.as_ref()).unwrap_or("list")
    }

    pub fn keyword(&self) -> &str {
        match opt_str(self.keyword.as_ref()) {
            Some(k) => k.trim(),
            None => "",
        }
    }

    pub fn reply_text(&self) -> &str {
        match opt_str(self.reply_text.as_ref()) {
            Some(r) => r.trim(),
            None => "",
        }
    }

    pub fn match_mode(&self) -> &str {
        opt_str(self.match_mode.as_ref()).unwrap_or("contains")
    }
}

pub(super) fn is_mutating_tool(name: &str) -> bool {
    matches!(name, "zalo_send_message" | "zalo_configure_autoreply")
}

pub(super) enum ReadOnlyLineDecision {
    Forward,
    BlockWithResponse(String),
    BlockSilently,
}

/// Checks whether a newline-delimited JSON-RPC request should be blocked locally in `--read-only` mode.
pub(super) fn check_read_only_line(line: &str) -> ReadOnlyLineDecision {
    let Ok(val) = serde_json::from_str::<Value>(line.trim()) else {
        return ReadOnlyLineDecision::Forward;
    };
    let request = McpRequestWireData::from_value(&val);
    if request.method() != "tools/call" {
        return ReadOnlyLineDecision::Forward;
    }
    let params = request.params();
    let params_wire = McpParamsWireData::from_value(&params);
    let tool_name = params_wire.tool_name();
    if !is_mutating_tool(tool_name) {
        return ReadOnlyLineDecision::Forward;
    }
    let Some(req_id) = request.id() else {
        return ReadOnlyLineDecision::BlockSilently;
    };
    let payload = json!({
        "error": format!("Tool '{tool_name}' is disabled in read-only mode")
    });
    let resp = json!({
        "jsonrpc": "2.0",
        "id": req_id,
        "result": {
            "isError": true,
            "content": [{
                "type": "text",
                "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
            }]
        }
    });
    let mut out = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into());
    out.push('\n');
    ReadOnlyLineDecision::BlockWithResponse(out)
}

/// Returns `None` for JSON-RPC notifications.
pub async fn handle_mcp_request(engine: &CoreEngine, req: &Value) -> Option<Value> {
    handle_mcp_request_with_config(engine, req, false).await
}

/// Returns `None` for JSON-RPC notifications. When `read_only` is `true`, mutating tools are rejected.
pub async fn handle_mcp_request_with_config(
    engine: &CoreEngine,
    req: &Value,
    read_only: bool,
) -> Option<Value> {
    handle_mcp_request_with_mode(engine, req, read_only).await
}

#[cfg(test)]
pub(super) async fn handle_mcp_request_with<B: McpBackend + ?Sized>(
    backend: &B,
    req: &Value,
) -> Option<Value> {
    handle_mcp_request_with_mode(backend, req, false).await
}

pub(super) async fn handle_mcp_request_with_mode<B: McpBackend + ?Sized>(
    backend: &B,
    req: &Value,
    read_only: bool,
) -> Option<Value> {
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
            let content = actions::read_resource(backend, uri).await;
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
                        "annotations": {
                            "readOnlyHint": true,
                            "destructiveHint": false,
                            "idempotentHint": true,
                            "openWorldHint": false
                        },
                        "inputSchema": {
                            "type": "object",
                            "properties": {}
                        }
                    },
                    {
                        "name": "zalo_list_threads",
                        "description": "Liệt kê danh sách hội thoại (cá nhân, nhóm, Cloud của tôi)",
                        "annotations": {
                            "readOnlyHint": true,
                            "destructiveHint": false,
                            "idempotentHint": true,
                            "openWorldHint": false
                        },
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
                        "annotations": {
                            "readOnlyHint": true,
                            "destructiveHint": false,
                            "idempotentHint": true,
                            "openWorldHint": false
                        },
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "thread_id": { "type": "string", "description": "ID hội thoại hoặc nhóm" },
                                "limit": { "type": "integer", "description": "Số tin nhắn gần nhất (mặc định 50)" },
                                "before_ts": { "type": "integer", "description": "Cursor timestamp (ms) để tải tin nhắn cũ hơn" },
                                "before_msg_id": { "type": "string", "description": "Cursor msg_id đi kèm before_ts để tách các tin cùng timestamp" }
                            },
                            "required": ["thread_id"]
                        }
                    },
                    {
                        "name": "zalo_search_messages",
                        "description": "Tìm kiếm tin nhắn theo từ khóa trên toàn bộ lịch sử lưu trữ",
                        "annotations": {
                            "readOnlyHint": true,
                            "destructiveHint": false,
                            "idempotentHint": true,
                            "openWorldHint": false
                        },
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
                        "annotations": {
                            "readOnlyHint": false,
                            "destructiveHint": false,
                            "idempotentHint": false,
                            "openWorldHint": true
                        },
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
                        "annotations": {
                            "readOnlyHint": false,
                            "destructiveHint": true,
                            "idempotentHint": false,
                            "openWorldHint": false
                        },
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
            let (is_err, payload) = execute_tool_call(backend, name, &args, read_only).await;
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

async fn execute_tool_call<B: McpBackend + ?Sized>(
    backend: &B,
    name: &str,
    args: &Value,
    read_only: bool,
) -> (bool, Value) {
    if read_only && is_mutating_tool(name) {
        return (
            true,
            actions::ActionError::Forbidden(format!("Tool '{name}' is disabled in read-only mode"))
                .into_mcp_payload(),
        );
    }
    let tool_args = ToolArgsWireData::from_value(args);
    let result = match name {
        "zalo_status" => Ok(actions::status(backend).await),
        "zalo_list_threads" => {
            let limit = tool_args.limit(50, 500);
            Ok(actions::list_threads(backend, limit).await)
        }
        "zalo_get_messages" => match actions::require_arg(tool_args.thread_id(), "thread_id") {
            Ok(tid) => {
                let limit = tool_args.limit(50, 500);
                let cursor = tool_args.message_cursor();
                actions::get_messages(backend, tid, cursor, limit).await
            }
            Err(err) => Err(err),
        },
        "zalo_search_messages" => match actions::require_arg(tool_args.query(), "query") {
            Ok(q) => {
                let limit = tool_args.limit(50, 200);
                actions::search_messages(backend, q, limit).await
            }
            Err(err) => Err(err),
        },
        "zalo_send_message" => match (
            actions::require_arg(tool_args.to_id(), "to_id"),
            actions::require_arg(tool_args.text(), "text"),
        ) {
            (Ok(to_id), Ok(text)) => {
                actions::send_message(backend, to_id, text, tool_args.is_group()).await
            }
            (Err(err), _) | (_, Err(err)) => Err(err),
        },
        "zalo_configure_autoreply" => {
            actions::configure_autoreply(
                backend,
                tool_args.action(),
                tool_args.keyword(),
                tool_args.reply_text(),
                tool_args.match_mode(),
            )
            .await
        }
        _ => Err(actions::ActionError::InvalidInput(format!(
            "Unknown tool: {name}"
        ))),
    };

    match result {
        Ok(payload) => (false, payload),
        Err(err) => (true, err.into_mcp_payload()),
    }
}

pub(super) fn expects_jsonrpc_response(line: &str) -> bool {
    let Ok(val) = serde_json::from_str::<Value>(line.trim()) else {
        return true;
    };
    let req = McpRequestWireData::from_value(&val);
    !(req.id().is_none() || req.method().starts_with("notifications/"))
}

// Cancel-safe when the caller preserves `raw` across `tokio::select!` iterations.
pub(super) async fn read_bounded_line_raw<R>(
    reader: &mut R,
    raw: &mut Vec<u8>,
    buf: &mut String,
    max_bytes: usize,
) -> Result<usize>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    use tokio::io::{AsyncBufReadExt, AsyncReadExt};

    // Read raw bytes first so a length cutoff mid-codepoint reports size overflow rather than UTF-8 error.
    let remaining = max_bytes.saturating_sub(raw.len()) as u64 + 1;
    let mut limited = reader.take(remaining);
    let n = limited.read_until(b'\n', raw).await?;
    if raw.len() > max_bytes {
        raw.clear();
        anyhow::bail!("IPC line exceeded maximum length of {max_bytes} bytes");
    }
    if n == 0 && raw.is_empty() {
        return Ok(0);
    }
    let bytes = std::mem::take(raw);
    let len = bytes.len();
    let text = String::from_utf8(bytes).context("IPC line contained invalid UTF-8")?;
    buf.push_str(&text);
    Ok(len)
}

pub(super) async fn read_bounded_line<R>(
    reader: &mut R,
    buf: &mut String,
    max_bytes: usize,
) -> Result<usize>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    let mut raw = Vec::new();
    read_bounded_line_raw(reader, &mut raw, buf, max_bytes).await
}

pub(super) fn read_bounded_line_sync<R>(
    reader: &mut R,
    buf: &mut String,
    max_bytes: usize,
) -> Result<usize>
where
    R: std::io::BufRead,
{
    use std::io::{BufRead, Read};

    let mut raw = Vec::new();
    let mut limited = reader.by_ref().take(max_bytes as u64 + 1);
    let n = limited.read_until(b'\n', &mut raw)?;
    if n > max_bytes {
        anyhow::bail!("IPC line exceeded maximum length of {max_bytes} bytes");
    }
    let text = String::from_utf8(raw).context("IPC line contained invalid UTF-8")?;
    buf.push_str(&text);
    Ok(n)
}

async fn process_mcp_line<B: McpBackend + ?Sized>(
    backend: &B,
    line: &str,
    read_only: bool,
) -> Result<Option<String>> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let resp = match serde_json::from_str::<Value>(trimmed) {
        Ok(req) => handle_mcp_request_with_mode(backend, &req, read_only).await,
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

pub async fn serve_mcp_io<R, W>(engine: Arc<CoreEngine>, reader: R, writer: W) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    serve_mcp_io_with_mode(engine, reader, writer, false).await
}

pub async fn serve_mcp_io_with_mode<R, W>(
    engine: Arc<CoreEngine>,
    reader: R,
    writer: W,
    read_only: bool,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    serve_mcp_io_with_config(engine.as_ref(), reader, writer, read_only).await
}

#[cfg(test)]
pub(super) async fn serve_mcp_io_with<B, R, W>(backend: &B, reader: R, writer: W) -> Result<()>
where
    B: McpBackend + ?Sized,
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    serve_mcp_io_with_config(backend, reader, writer, false).await
}

async fn serve_mcp_io_with_config<B, R, W>(
    backend: &B,
    reader: R,
    mut writer: W,
    read_only: bool,
) -> Result<()>
where
    B: McpBackend + ?Sized,
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncWriteExt, BufReader};

    let mut lines = BufReader::new(reader);
    let mut buf = String::new();
    loop {
        buf.clear();
        if read_bounded_line(&mut lines, &mut buf, MAX_IPC_LINE_BYTES).await? == 0 {
            break;
        }
        if let Some(out) = process_mcp_line(backend, &buf, read_only).await? {
            writer.write_all(out.as_bytes()).await?;
            writer.flush().await?;
        }
    }
    Ok(())
}

/// Blocking `stdin`/`stdout` I/O runs inside `spawn_blocking` (`INV-3`).
pub async fn run_mcp_stdio_server(engine: Arc<CoreEngine>) -> Result<()> {
    run_mcp_stdio_server_with_mode(engine, false).await
}

/// Blocking `stdin`/`stdout` I/O runs inside `spawn_blocking` (`INV-3`).
/// When `read_only` is `true`, mutating MCP tools are rejected.
pub async fn run_mcp_stdio_server_with_mode(
    engine: Arc<CoreEngine>,
    read_only: bool,
) -> Result<()> {
    loop {
        let line_opt = tokio::task::spawn_blocking(|| -> Result<Option<String>> {
            let mut stdin = std::io::stdin().lock();
            let mut line = String::new();
            if read_bounded_line_sync(&mut stdin, &mut line, MAX_IPC_LINE_BYTES)? == 0 {
                Ok(None)
            } else {
                Ok(Some(line))
            }
        })
        .await??;

        let Some(line) = line_opt else {
            break;
        };

        if let Some(out) = process_mcp_line(engine.as_ref(), &line, read_only).await? {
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
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests assert on deterministic in-memory fixtures"
)]
mod tests {
    use super::super::actions::test_support::FakeBackend;
    use super::*;

    #[tokio::test]
    async fn serve_mcp_io_handles_requests_parse_errors_and_eof_over_async_streams() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let backend = Arc::new(FakeBackend::default());
        let (mut in_tx, in_rx) = tokio::io::duplex(4096);
        let (out_tx, mut out_rx) = tokio::io::duplex(4096);

        let backend_task = Arc::clone(&backend);
        let server =
            tokio::spawn(
                async move { serve_mcp_io_with(backend_task.as_ref(), in_rx, out_tx).await },
            );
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

    #[tokio::test]
    async fn read_bounded_line_rejects_oversized_multibyte_utf8_with_length_error() {
        use tokio::io::BufReader;

        // "á" is 2 UTF-8 bytes; 17 copies = 34 bytes so byte 33 splits mid-character.
        let payload = "á".repeat(17);
        let mut reader = BufReader::new(payload.as_bytes());
        let mut out = String::new();
        let err = read_bounded_line(&mut reader, &mut out, 32)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("exceeded maximum length"));

        let mut sync_reader = std::io::Cursor::new(payload.as_bytes());
        let mut sync_out = String::new();
        let sync_err = read_bounded_line_sync(&mut sync_reader, &mut sync_out, 32).unwrap_err();
        assert!(sync_err.to_string().contains("exceeded maximum length"));
    }

    #[tokio::test]
    async fn expects_jsonrpc_response_matches_handle_mcp_request_notification_rules() {
        let backend = FakeBackend::default();
        for (line, expected) in [
            (
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                false,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"notifications/cancelled"}"#,
                false,
            ),
            (r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, false),
            (r#"{"jsonrpc":"2.0","id":7,"method":"initialize"}"#, true),
        ] {
            assert_eq!(expects_jsonrpc_response(line), expected, "line={line}");
            let parsed: Value = serde_json::from_str(line).unwrap();
            assert_eq!(
                handle_mcp_request_with(&backend, &parsed).await.is_some(),
                expected,
                "handler mismatch for line={line}"
            );
        }
        assert!(expects_jsonrpc_response("{malformed-json"));
    }

    #[tokio::test]
    async fn handle_mcp_request_with_dispatches_tools_resources_and_errors() {
        let backend = FakeBackend::default();

        let missing_tid = handle_mcp_request_with(
            &backend,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "zalo_get_messages", "arguments": {} }
            }),
        )
        .await
        .unwrap();
        assert_eq!(missing_tid["result"]["isError"], true);
        assert!(missing_tid["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Missing required argument: thread_id"));

        let res_unknown = handle_mcp_request_with(
            &backend,
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "resources/read",
                "params": { "uri": "zalo://missing" }
            }),
        )
        .await
        .unwrap();
        assert!(res_unknown["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Unknown resource URI: zalo://missing"));

        let notif_with_id = handle_mcp_request_with(
            &backend,
            &json!({ "jsonrpc": "2.0", "id": 3, "method": "notifications/initialized" }),
        )
        .await;
        assert!(notif_with_id.is_none());
    }

    #[tokio::test]
    async fn tools_list_includes_standard_annotations_and_read_only_blocks_mutations() {
        let backend = FakeBackend::default();

        let list_resp = handle_mcp_request_with_mode(
            &backend,
            &json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/list" }),
            true,
        )
        .await
        .unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        for tool in tools {
            let ann = &tool["annotations"];
            assert!(ann["readOnlyHint"].is_boolean());
            assert!(ann["destructiveHint"].is_boolean());
            assert!(ann["idempotentHint"].is_boolean());
            assert!(ann["openWorldHint"].is_boolean());
            let name = tool["name"].as_str().unwrap();
            assert_eq!(
                ann["readOnlyHint"].as_bool().unwrap(),
                !is_mutating_tool(name)
            );
        }

        // Read-only tools still succeed in read_only mode.
        let status_resp = handle_mcp_request_with_mode(
            &backend,
            &json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": { "name": "zalo_status", "arguments": {} }
            }),
            true,
        )
        .await
        .unwrap();
        assert_eq!(status_resp["result"]["isError"], false);

        // Mutating tools are rejected in read_only mode.
        for (id, tool_name, args) in [
            (
                12,
                "zalo_send_message",
                json!({ "to_id": "u_1", "text": "hi" }),
            ),
            (
                13,
                "zalo_configure_autoreply",
                json!({ "action": "add", "keyword": "hi", "reply_text": "hello" }),
            ),
        ] {
            let resp = handle_mcp_request_with_mode(
                &backend,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "method": "tools/call",
                    "params": { "name": tool_name, "arguments": args }
                }),
                true,
            )
            .await
            .unwrap();
            assert_eq!(resp["result"]["isError"], true);
            assert!(resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("disabled in read-only mode"));
        }
    }
}
