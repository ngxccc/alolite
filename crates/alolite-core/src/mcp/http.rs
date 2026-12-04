use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::rest::handle_rest_request;
use crate::core::CoreEngine;

pub const DEFAULT_API_PORT: u16 = 17890;

const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 1024 * 1024;
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(5);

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
                #[allow(
                    clippy::map_err_ignore,
                    reason = "ParseIntError maps to fixed HttpReadError::MalformedContentLength"
                )]
                let parsed = val
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| HttpReadError::MalformedContentLength)?;
                content_length = parsed;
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

fn json_http_response(status_line: &str, body_str: &str, include_cors: bool) -> String {
    if include_cors {
        format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_str.len(),
            body_str
        )
    } else {
        format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_str.len(),
            body_str
        )
    }
}

/// When `expected_token` is `Some`, non-`OPTIONS` requests require `Authorization: Bearer <token>`.
pub async fn serve_http_listener(
    listener: TcpListener,
    engine: Arc<CoreEngine>,
    expected_token: Option<String>,
) -> Result<()> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let eng = Arc::clone(&engine);
        let tok = expected_token.clone();
        tokio::spawn(async move {
            let req = match read_http_request(&mut stream).await {
                Ok(r) => r,
                Err(HttpReadError::PayloadTooLarge) => {
                    let body_str = json!({ "ok": false, "error": "Payload Too Large" }).to_string();
                    let resp = json_http_response("413 Payload Too Large", &body_str, false);
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort HTTP error reply; client may have closed socket"
                    )]
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                Err(HttpReadError::HeaderTooLarge | HttpReadError::MalformedContentLength) => {
                    let body_str = json!({ "ok": false, "error": "Bad Request" }).to_string();
                    let resp = json_http_response("400 Bad Request", &body_str, false);
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort HTTP error reply; client may have closed socket"
                    )]
                    let _ = stream.write_all(resp.as_bytes()).await;
                    return;
                }
                Err(HttpReadError::EmptyOrClosed) => return,
            };

            if req.method == "OPTIONS" {
                let cors = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nContent-Length: 0\r\n\r\n";
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort HTTP CORS reply; client may have closed socket"
                )]
                let _ = stream.write_all(cors.as_bytes()).await;
                return;
            }

            if let Some(ref expected) = tok {
                if !is_bearer_authorized(&req.head, expected) {
                    let body_str = json!({
                        "ok": false,
                        "error": "Unauthorized: invalid or missing Bearer token"
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                        body_str.len(),
                        body_str
                    );
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort HTTP 401 reply; client may have closed socket"
                    )]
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
            let resp = json_http_response(status_text, &body_str, true);
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort HTTP reply; client may have closed socket"
            )]
            let _ = stream.write_all(resp.as_bytes()).await;
        });
    }
}

pub async fn run_local_http_server(engine: Arc<CoreEngine>, port: u16) -> Result<()> {
    let bind_addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&bind_addr).await?;
    let expected_token = std::env::var("ALOLITE_API_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty());
    serve_http_listener(listener, engine, expected_token).await
}

#[cfg(test)]
mod tests {
    use super::*;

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
