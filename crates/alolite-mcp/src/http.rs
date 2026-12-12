use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::Instant;

use super::actions::McpBackend;
use super::rest::handle_rest_request_with_config;
use alolite_common::logger::{self, LogLevel};
use alolite_core::CoreEngine;

pub const DEFAULT_API_PORT: u16 = 17890;

const MAX_HTTP_CONNECTIONS: usize = 64;
const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 1024 * 1024;
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(5);
const HTTP_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
enum HttpReadError {
    EmptyOrClosed,
    HeaderTooLarge,
    PayloadTooLarge,
    MalformedContentLength,
    IncompleteBody,
    ReadTimeout,
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedHttpRequest {
    method: String,
    path: String,
    head: String,
    body: String,
}

async fn read_with_deadline<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut [u8],
    deadline: Instant,
) -> std::result::Result<usize, HttpReadError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(HttpReadError::ReadTimeout);
    }
    match tokio::time::timeout(remaining, reader.read(buf)).await {
        Ok(Ok(n)) => Ok(n),
        Ok(Err(_)) => Err(HttpReadError::EmptyOrClosed),
        Err(_) => Err(HttpReadError::ReadTimeout),
    }
}

async fn read_http_request<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> std::result::Result<ParsedHttpRequest, HttpReadError> {
    let deadline = Instant::now() + HTTP_READ_TIMEOUT;
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end;

    loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            if pos > MAX_HTTP_HEADER_BYTES {
                return Err(HttpReadError::HeaderTooLarge);
            }
            header_end = pos;
            break;
        }
        if raw.len() >= MAX_HTTP_HEADER_BYTES {
            return Err(HttpReadError::HeaderTooLarge);
        }
        let n = read_with_deadline(reader, &mut chunk, deadline).await?;
        if n == 0 {
            if raw.is_empty() {
                return Err(HttpReadError::EmptyOrClosed);
            }
            return Err(HttpReadError::IncompleteBody);
        }
        raw.extend_from_slice(&chunk[..n]);
    }

    let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let mut lines = head.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    let mut content_length: Option<usize> = None;
    for line in head.lines().skip(1) {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                if content_length.is_some() {
                    return Err(HttpReadError::MalformedContentLength);
                }
                #[allow(
                    clippy::map_err_ignore,
                    reason = "ParseIntError maps to fixed HttpReadError::MalformedContentLength"
                )]
                let parsed = val
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| HttpReadError::MalformedContentLength)?;
                if parsed > MAX_HTTP_BODY_BYTES {
                    return Err(HttpReadError::PayloadTooLarge);
                }
                content_length = Some(parsed);
            }
        }
    }
    let content_length = content_length.unwrap_or(0);

    let body_start = (header_end + 4).min(raw.len());
    let mut body_bytes = raw[body_start..].to_vec();
    while body_bytes.len() < content_length {
        let remaining = content_length - body_bytes.len();
        let to_read = remaining.min(chunk.len());
        let n = read_with_deadline(reader, &mut chunk[..to_read], deadline).await?;
        if n == 0 {
            return Err(HttpReadError::IncompleteBody);
        }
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

fn is_bearer_authorized(head: &str, expected: &str) -> bool {
    use subtle::ConstantTimeEq;

    let expected_bytes = expected.as_bytes();
    head.lines().any(|line| {
        let Some((name, val)) = line.split_once(':') else {
            return false;
        };
        if !name.trim().eq_ignore_ascii_case("authorization") {
            return false;
        }
        let Some(token) = val.trim().strip_prefix("Bearer ").map(str::trim) else {
            return false;
        };
        bool::from(token.as_bytes().ct_eq(expected_bytes))
    })
}

fn json_http_response(status_line: &str, body_str: &str) -> String {
    format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body_str.len(),
        body_str
    )
}

async fn write_http_reply<W: AsyncWrite + Unpin>(stream: &mut W, payload: &[u8]) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort HTTP reply; client may have closed socket or timed out"
    )]
    let _ = tokio::time::timeout(HTTP_WRITE_TIMEOUT, stream.write_all(payload)).await;
}

#[cfg(test)]
pub(super) async fn handle_http_connection<S, B>(
    stream: &mut S,
    backend: &B,
    expected_token: Option<&str>,
) where
    S: AsyncRead + AsyncWrite + Unpin,
    B: McpBackend + ?Sized,
{
    handle_http_connection_with_mode(stream, backend, expected_token, false).await;
}

pub(super) async fn handle_http_connection_with_mode<S, B>(
    stream: &mut S,
    backend: &B,
    expected_token: Option<&str>,
    read_only: bool,
) where
    S: AsyncRead + AsyncWrite + Unpin,
    B: McpBackend + ?Sized,
{
    let req = match read_http_request(stream).await {
        Ok(r) => r,
        Err(HttpReadError::PayloadTooLarge) => {
            let body_str = json!({ "ok": false, "error": "Payload Too Large" }).to_string();
            let resp = json_http_response("413 Payload Too Large", &body_str);
            write_http_reply(stream, resp.as_bytes()).await;
            return;
        }
        Err(
            HttpReadError::HeaderTooLarge
            | HttpReadError::MalformedContentLength
            | HttpReadError::IncompleteBody,
        ) => {
            let body_str = json!({ "ok": false, "error": "Bad Request" }).to_string();
            let resp = json_http_response("400 Bad Request", &body_str);
            write_http_reply(stream, resp.as_bytes()).await;
            return;
        }
        Err(HttpReadError::ReadTimeout) => {
            let body_str = json!({ "ok": false, "error": "Request Timeout" }).to_string();
            let resp = json_http_response("408 Request Timeout", &body_str);
            write_http_reply(stream, resp.as_bytes()).await;
            return;
        }
        Err(HttpReadError::EmptyOrClosed) => return,
    };

    if req.method == "OPTIONS" {
        let body_str = json!({ "ok": false, "error": "Method Not Allowed" }).to_string();
        let resp = format!(
            "HTTP/1.1 405 Method Not Allowed\r\nAllow: GET, POST, DELETE\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_str.len(),
            body_str
        );
        write_http_reply(stream, resp.as_bytes()).await;
        return;
    }

    if let Some(expected) = expected_token {
        if !is_bearer_authorized(&req.head, expected) {
            let body_str = json!({
                "ok": false,
                "error": "Unauthorized: invalid or missing Bearer token"
            })
            .to_string();
            let resp = json_http_response("401 Unauthorized", &body_str);
            write_http_reply(stream, resp.as_bytes()).await;
            return;
        }
    }

    let (status, json_val) =
        handle_rest_request_with_config(backend, &req.method, &req.path, &req.body, read_only)
            .await;
    let status_text = match status {
        200 => "200 OK",
        202 => "202 Accepted",
        400 => "400 Bad Request",
        403 => "403 Forbidden",
        404 => "404 Not Found",
        429 => "429 Too Many Requests",
        _ => "500 Internal Server Error",
    };
    let body_str = serde_json::to_string(&json_val).unwrap_or_else(|_| "{}".into());
    let resp = json_http_response(status_text, &body_str);
    write_http_reply(stream, resp.as_bytes()).await;
}

/// When `expected_token` is `Some`, non-`OPTIONS` requests require `Authorization: Bearer <token>`.
pub async fn serve_http_listener(
    listener: TcpListener,
    engine: Arc<CoreEngine>,
    expected_token: Option<String>,
) -> Result<()> {
    serve_http_listener_with_mode(listener, engine, expected_token, false).await
}

/// Like `serve_http_listener`, with optional `read_only` mode that rejects mutating REST/MCP actions.
pub async fn serve_http_listener_with_mode(
    listener: TcpListener,
    engine: Arc<CoreEngine>,
    expected_token: Option<String>,
    read_only: bool,
) -> Result<()> {
    let client_slots = Arc::new(Semaphore::new(MAX_HTTP_CONNECTIONS));
    let mut client_tasks = JoinSet::new();

    loop {
        tokio::select! {
            Some(_res) = client_tasks.join_next(), if !client_tasks.is_empty() => {}
            accepted = listener.accept() => {
                let (mut stream, _) = accepted?;
                let Ok(permit) = Arc::clone(&client_slots).try_acquire_owned() else {
                    logger::log_tag(
                        "ipc",
                        LogLevel::Warn,
                        "local HTTP client limit reached; dropping connection",
                    );
                    drop(stream);
                    continue;
                };
                let eng = Arc::clone(&engine);
                let tok = expected_token.clone();
                client_tasks.spawn(async move {
                    let _permit = permit;
                    handle_http_connection_with_mode(
                        &mut stream,
                        eng.as_ref(),
                        tok.as_deref(),
                        read_only,
                    )
                    .await;
                });
            }
        }
    }
}

fn generate_ephemeral_bearer_token() -> String {
    let mut bytes = [0u8; 32];
    #[allow(
        clippy::expect_used,
        reason = "OS CSPRNG failure is unrecoverable when minting local HTTP bearer token"
    )]
    getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable");
    alolite_common::hex_lower(&bytes)
}

fn resolve_local_http_token(env_token: Option<String>) -> String {
    match env_token.filter(|s| !s.trim().is_empty()) {
        Some(token) => token,
        None => {
            logger::log_tag(
                "ipc",
                LogLevel::Info,
                "ALOLITE_API_TOKEN not set; local HTTP API requires an ephemeral Bearer token",
            );
            generate_ephemeral_bearer_token()
        }
    }
}

pub async fn run_local_http_server(engine: Arc<CoreEngine>, port: u16) -> Result<()> {
    let bind_addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&bind_addr).await?;
    let expected_token = resolve_local_http_token(std::env::var("ALOLITE_API_TOKEN").ok());
    let read_only = super::cli::read_only_from_env();
    serve_http_listener_with_mode(listener, engine, Some(expected_token), read_only).await
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "unit tests assert on deterministic in-memory duplex streams"
)]
mod tests {
    use super::super::actions::test_support::FakeBackend;
    use super::*;

    async fn exchange_duplex(
        raw_req: &str,
        backend: &FakeBackend,
        token: Option<&str>,
    ) -> (u16, String, String) {
        let (mut client, mut server) = tokio::io::duplex(8192);
        let req_bytes = raw_req.as_bytes().to_vec();
        let writer = tokio::spawn(async move {
            client.write_all(&req_bytes).await.unwrap();
            client.shutdown().await.unwrap();
            let mut buf = Vec::new();
            client.read_to_end(&mut buf).await.unwrap();
            String::from_utf8_lossy(&buf).into_owned()
        });
        handle_http_connection(&mut server, backend, token).await;
        drop(server);
        let resp = writer.await.unwrap();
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
    async fn read_http_request_handles_large_split_body_and_rejects_oversized() {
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
    async fn read_http_request_rejects_duplicate_content_length_and_incomplete_body() {
        let dup_cl =
            b"POST /api/v1/mcp HTTP/1.1\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\n{}";
        let mut cursor = std::io::Cursor::new(dup_cl.as_slice());
        assert_eq!(
            read_http_request(&mut cursor).await,
            Err(HttpReadError::MalformedContentLength)
        );

        let short_body = b"POST /api/v1/mcp HTTP/1.1\r\nContent-Length: 10\r\n\r\n{}";
        let mut cursor = std::io::Cursor::new(short_body.as_slice());
        assert_eq!(
            read_http_request(&mut cursor).await,
            Err(HttpReadError::IncompleteBody)
        );

        let truncated_head = b"GET /api/v1/status HTTP/1.1\r\nHost: localhost";
        let mut cursor = std::io::Cursor::new(truncated_head.as_slice());
        assert_eq!(
            read_http_request(&mut cursor).await,
            Err(HttpReadError::IncompleteBody)
        );
    }

    #[tokio::test]
    async fn handle_http_connection_serves_cors_auth_and_error_codes_over_duplex() {
        let backend = FakeBackend::default();

        let (status, head, _) = exchange_duplex(
            "GET /api/v1/status HTTP/1.1\r\nHost: localhost\r\n\r\n",
            &backend,
            Some("secret"),
        )
        .await;
        assert_eq!(status, 401);
        assert!(head.contains("Connection: close"));
        assert!(!head.contains("Access-Control-Allow-Origin"));

        let (status, head, body) = exchange_duplex(
            "GET /api/v1/status HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer secret\r\n\r\n",
            &backend,
            Some("secret"),
        )
        .await;
        assert_eq!(status, 200);
        assert!(!head.contains("Access-Control-Allow-Origin"));
        let val: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(val["ok"], true);
        assert_eq!(val["uin"], "u_test");

        let (status, _, _) = exchange_duplex(
            "POST /api/v1/mcp HTTP/1.1\r\nContent-Length: 50\r\n\r\npartial",
            &backend,
            None,
        )
        .await;
        assert_eq!(status, 400);
    }

    #[tokio::test]
    async fn handle_http_connection_rejects_options_without_cors_headers() {
        let backend = FakeBackend::default();
        let (status, head, _) = exchange_duplex(
            "OPTIONS /api/v1/status HTTP/1.1\r\nHost: localhost\r\n\r\n",
            &backend,
            Some("secret"),
        )
        .await;
        assert_eq!(status, 405);
        assert!(!head.contains("Access-Control-Allow-Origin"));
    }

    #[test]
    fn resolve_local_http_token_generates_ephemeral_token_when_unset() {
        assert_eq!(
            resolve_local_http_token(Some("custom-tok".to_string())),
            "custom-tok"
        );
        let generated_a = resolve_local_http_token(None);
        let generated_b = resolve_local_http_token(Some("   ".to_string()));
        assert_eq!(generated_a.len(), 64);
        assert_eq!(generated_b.len(), 64);
        assert_ne!(generated_a, generated_b);
    }

    #[test]
    fn bearer_auth_matches_case_insensitive_header() {
        assert!(is_bearer_authorized(
            "Host: localhost\r\nauthorization: Bearer tok-123",
            "tok-123"
        ));
        assert!(!is_bearer_authorized(
            "Host: localhost\r\nAuthorization: Bearer wrong",
            "tok-123"
        ));
        assert!(!is_bearer_authorized(
            "Host: localhost\r\nAuthorization: Bearer tok-124",
            "tok-123"
        ));
        assert!(!is_bearer_authorized(
            "Host: localhost\r\nAuthorization: tok-123",
            "tok-123"
        ));
        assert!(!is_bearer_authorized("Host: localhost", "tok-123"));
    }
}
