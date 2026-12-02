//! Integration tests for `alolite_core::mcp` HTTP transport/auth, REST routing, and MCP JSON-RPC 2.0 round-trips.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use alolite_core::mcp::{handle_mcp_request, handle_rest_request, serve_http_listener};
use alolite_core::session::Session;
use alolite_core::storage::{self, MessageStore};
use alolite_core::{AppPaths, CallAudioMode, CoreEngine};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("{prefix}-{}-{nonce}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn build_test_engine_with_message(dir: &Path) -> Arc<CoreEngine> {
    let paths = AppPaths::new(dir);
    let db_path = dir.join("test_history.db");
    let db_str = db_path.to_string_lossy().into_owned();

    {
        let mut store = MessageStore::open(&db_str).unwrap();
        store
            .upsert_thread(&storage::StoredThread {
                thread_id: "t_mcp".into(),
                name: "Alice".into(),
                is_group: false,
                last_ts: 1_700_000_000_000,
            })
            .unwrap();
        store
            .upsert_message(&storage::StoredMessage {
                msg_id: "m_mcp_1".into(),
                thread_id: "t_mcp".into(),
                sender_id: "u1".into(),
                sender_name: "Alice".into(),
                text: "Tích hợp MCP và REST API thành công".into(),
                msg_type: "chat.text".into(),
                ts: 1_700_000_000_000,
                is_outgoing: false,
                raw_json: String::new(),
            })
            .unwrap();
    }

    let session = Session::new(paths.clone(), false, false, false).unwrap();
    CoreEngine::builder(session)
        .paths(paths)
        .db_path(db_str)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build()
}

async fn send_raw_http(addr: std::net::SocketAddr, raw_req: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(raw_req.as_bytes()).await.unwrap();
    stream.shutdown().await.unwrap();

    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let resp = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    (status, head.to_string(), body.to_string())
}

#[tokio::test]
async fn http_server_enforces_bearer_auth_and_roundtrips_rest_and_mcp() {
    let dir = TempDir::new("alolite-mcp-http");
    let engine = build_test_engine_with_message(dir.path());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_task = tokio::spawn(serve_http_listener(
        listener,
        Arc::clone(&engine),
        Some("secret-token".into()),
    ));

    // CORS preflight succeeds without auth.
    let (status, head, _) = send_raw_http(
        addr,
        "OPTIONS /api/v1/status HTTP/1.1\r\nHost: localhost\r\n\r\n",
    )
    .await;
    assert_eq!(status, 204);
    assert!(head.contains("Access-Control-Allow-Origin: *"));

    // Missing Bearer token is rejected with 401.
    let (status, _, body) = send_raw_http(
        addr,
        "GET /api/v1/status HTTP/1.1\r\nHost: localhost\r\n\r\n",
    )
    .await;
    assert_eq!(status, 401);
    let err_json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(err_json["ok"], false);

    // Authorized GET /api/v1/status returns engine status.
    let (status, _, body) = send_raw_http(
        addr,
        "GET /api/v1/status HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer secret-token\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    let status_json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(status_json["ok"], true);
    assert_eq!(status_json["app"], "alolite");
    assert_eq!(status_json["threads_in_db"], 1);

    // Authorized POST /api/v1/mcp JSON-RPC request & notification.
    let mcp_req = json!({
        "jsonrpc": "2.0",
        "id": 42,
        "method": "tools/call",
        "params": {
            "name": "zalo_search_messages",
            "arguments": { "query": "MCP", "limit": 10 }
        }
    })
    .to_string();
    let raw_mcp = format!(
        "POST /api/v1/mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer secret-token\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        mcp_req.len(),
        mcp_req
    );
    let (status, _, body) = send_raw_http(addr, &raw_mcp).await;
    assert_eq!(status, 200);
    let mcp_resp: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(mcp_resp["id"], 42);
    assert_eq!(mcp_resp["result"]["isError"], false);
    let text = mcp_resp["result"]["content"][0]["text"].as_str().unwrap();
    let inner: Value = serde_json::from_str(text).unwrap();
    assert_eq!(inner["results"].as_array().unwrap().len(), 1);

    // Notification returns 202 Accepted.
    let notif = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string();
    let raw_notif = format!(
        "POST /api/v1/mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer secret-token\r\nContent-Length: {}\r\n\r\n{}",
        notif.len(),
        notif
    );
    let (status, _, _) = send_raw_http(addr, &raw_notif).await;
    assert_eq!(status, 202);

    server_task.abort();
}

#[tokio::test]
async fn rest_and_mcp_autoreply_endpoints_keep_monotonic_ids_after_deletions() {
    let dir = TempDir::new("alolite-mcp-autoreply");
    let engine = build_test_engine_with_message(dir.path());

    // Add two rules via MCP tools/call.
    for (id, kw, reply) in [(1, "giá", "100k"), (2, "ship", "free")] {
        let resp = handle_mcp_request(
            &engine,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {
                    "name": "zalo_configure_autoreply",
                    "arguments": { "action": "add", "keyword": kw, "reply_text": reply }
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(resp["result"]["isError"], false);
    }

    // Delete rule_2 via REST POST /api/v1/autoreply with explicit rules list.
    let (status, val) = handle_rest_request(&engine, "GET", "/api/v1/autoreply", "").await;
    assert_eq!(status, 200);
    let first_rule = val["rules"][0].clone();
    let replace_body = json!({ "rules": [first_rule] }).to_string();
    let (status, _) =
        handle_rest_request(&engine, "POST", "/api/v1/autoreply", &replace_body).await;
    assert_eq!(status, 200);

    // Adding another rule via REST action='add' must allocate rule_3, never rule_2.
    let add_body = json!({
        "action": "add",
        "keyword": "hello",
        "reply_text": "xin chào",
        "match_mode": "prefix"
    })
    .to_string();
    let (status, add_val) =
        handle_rest_request(&engine, "POST", "/api/v1/autoreply", &add_body).await;
    assert_eq!(status, 200);
    let ids: Vec<&str> = add_val["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["rule_1", "rule_3"]);

    // Clearing via MCP then adding again allocates rule_4.
    let clear_resp = handle_mcp_request(
        &engine,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "zalo_configure_autoreply",
                "arguments": { "action": "clear" }
            }
        }),
    )
    .await
    .unwrap();
    assert_eq!(clear_resp["result"]["isError"], false);

    let add_after_clear = handle_mcp_request(
        &engine,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "zalo_configure_autoreply",
                "arguments": { "action": "add", "keyword": "ping", "reply_text": "pong" }
            }
        }),
    )
    .await
    .unwrap();
    let text = add_after_clear["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let parsed: Value = serde_json::from_str(text).unwrap();
    assert_eq!(parsed["rules"][0]["id"], "rule_4");
}

#[tokio::test]
async fn rest_endpoints_and_mcp_resources_preserve_wire_contracts() {
    let dir = TempDir::new("alolite-mcp-contracts");
    let engine = build_test_engine_with_message(dir.path());

    // REST: /health, /api/v1/threads, /api/v1/threads/{id}/messages, /api/v1/export, 404.
    let (status, health) = handle_rest_request(&engine, "GET", "/health", "").await;
    assert_eq!(status, 200);
    assert_eq!(health["ok"], true);

    let (status, threads) =
        handle_rest_request(&engine, "GET", "/api/v1/threads?limit=10", "").await;
    assert_eq!(status, 200);
    assert_eq!(threads["threads"].as_array().unwrap().len(), 1);
    assert_eq!(threads["threads"][0]["id"], "t_mcp");

    let (status, msgs) = handle_rest_request(
        &engine,
        "GET",
        "/api/v1/threads/t_mcp/messages?limit=10",
        "",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(msgs["thread_id"], "t_mcp");
    assert_eq!(msgs["messages"].as_array().unwrap().len(), 1);

    let (status, export) = handle_rest_request(&engine, "GET", "/api/v1/export", "").await;
    assert_eq!(status, 200);
    assert_eq!(export["ok"], true);
    assert_eq!(export["threads"].as_array().unwrap().len(), 1);

    let (status, missing) = handle_rest_request(&engine, "GET", "/api/v1/nonexistent", "").await;
    assert_eq!(status, 404);
    assert_eq!(missing["ok"], false);

    // MCP: resources/list, resources/read, ping, unknown method.
    let res_list = handle_mcp_request(
        &engine,
        &json!({ "jsonrpc": "2.0", "id": 10, "method": "resources/list" }),
    )
    .await
    .unwrap();
    assert_eq!(res_list["result"]["resources"].as_array().unwrap().len(), 2);

    let res_read = handle_mcp_request(
        &engine,
        &json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "resources/read",
            "params": { "uri": "zalo://threads" }
        }),
    )
    .await
    .unwrap();
    assert!(res_read["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("t_mcp"));

    let unknown = handle_mcp_request(
        &engine,
        &json!({ "jsonrpc": "2.0", "id": 12, "method": "unknown/method" }),
    )
    .await
    .unwrap();
    assert_eq!(unknown["error"]["code"], -32601);
}

#[tokio::test]
async fn rest_rejects_malformed_non_empty_json_with_400_and_allows_empty_body() {
    let dir = TempDir::new("alolite-mcp-json");
    let engine = build_test_engine_with_message(dir.path());

    let (status, send_err) =
        handle_rest_request(&engine, "POST", "/api/v1/messages/send", "{not-json").await;
    assert_eq!(status, 400);
    assert!(send_err["error"]
        .as_str()
        .unwrap_or("")
        .contains("Invalid JSON"));

    let (status, auto_err) =
        handle_rest_request(&engine, "POST", "/api/v1/autoreply", "{not-json").await;
    assert_eq!(status, 400);
    assert!(auto_err["error"]
        .as_str()
        .unwrap_or("")
        .contains("Invalid JSON"));

    let (status, auto_empty) =
        handle_rest_request(&engine, "POST", "/api/v1/autoreply", "   ").await;
    assert_eq!(status, 200);
    assert!(auto_empty["rules"].is_array());
}
