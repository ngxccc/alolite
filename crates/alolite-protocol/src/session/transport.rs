use std::sync::Arc;

use anyhow::{bail, Result};
use reqwest::cookie::{CookieStore, Jar};
use reqwest::header::{HeaderMap, HeaderValue, ORIGIN, REFERER};
use reqwest::{Client, Method};
use serde_json::Value;

use super::privacy::truncate;
use super::status::SessionError;
use super::{Session, ZALO_UA};
pub(crate) fn build_http_client(jar: &Arc<Jar>) -> Result<Client> {
    let mut default_headers = HeaderMap::new();
    default_headers.insert(
        REFERER,
        HeaderValue::from_static(crate::endpoints::CHAT_REFERER),
    );
    default_headers.insert(
        ORIGIN,
        HeaderValue::from_static(crate::endpoints::CHAT_ORIGIN),
    );
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        let prev_is_zalo = attempt
            .previous()
            .iter()
            .any(|u| crate::endpoints::is_zalo_cookie_host(u.as_str()));
        let next_is_zalo = crate::endpoints::is_zalo_cookie_host(attempt.url().as_str());
        if prev_is_zalo && !next_is_zalo {
            return attempt.error("blocked cross-origin redirect off Zalo host");
        }
        attempt.follow()
    });
    let builder = Client::builder()
        .cookie_provider(Arc::clone(jar))
        .default_headers(default_headers)
        .redirect(redirect_policy)
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(35))
        .user_agent(ZALO_UA);
    Ok(builder.build()?)
}

impl Session {
    pub(crate) fn format_dev_response_preview(&self, raw_text: &str) -> String {
        let formatted = match serde_json::from_str::<Value>(raw_text) {
            Ok(mut val) => {
                let key = self.session_key_bytes();
                let maybe_b64 = val
                    .get("data")
                    .and_then(Value::as_str)
                    .filter(|b64| !b64.is_empty() && !b64.starts_with('{') && !key.is_empty())
                    .map(str::to_string);
                if let Some(b64) = maybe_b64 {
                    if let Ok(pt) = crate::crypto::decode_aes(key, &b64) {
                        if let Ok(inner) = serde_json::from_str::<Value>(&pt) {
                            if let Some(obj) = val.as_object_mut() {
                                obj.insert("data".into(), inner);
                            }
                        }
                    }
                }
                redact_sensitive_json(&mut val);
                serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw_text.to_string())
            }
            Err(_) => raw_text.to_string(),
        };
        alolite_common::logger::scrub_sensitive_log_text(&formatted).into_owned()
    }

    fn logged_url(&self, url: &str) -> alolite_common::logger::RedactedUrl {
        if cfg!(debug_assertions) && self.dump_raw {
            alolite_common::logger::RedactedUrl::raw_for_dump(url)
        } else {
            alolite_common::logger::RedactedUrl::redact(url)
        }
    }

    pub(crate) fn dump_exchange(&self, method: &str, url: &str, status: u16, body: &str) {
        let dir = self.dump_session_dir();
        let path_part = url.split('?').next().unwrap_or(url);
        let slug: String = path_part
            .split("/api/")
            .nth(1)
            .unwrap_or("root")
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0) + 1;
        let path = dir.join(format!("{n:02}-{slug}.json"));
        if let Err(e) = alolite_common::data_dir::ensure_parent_dir(&path) {
            alolite_common::logger::log_tag(
                "http",
                alolite_common::logger::LogLevel::Warn,
                &format!("dump dir: {e}"),
            );
            return;
        }
        let mut body_json =
            serde_json::from_str::<Value>(body).unwrap_or_else(|_| Value::String(body.to_string()));
        if !(cfg!(debug_assertions) && self.dump_raw) {
            redact_sensitive_json(&mut body_json);
        }
        let doc = serde_json::json!({
            "timestamp": alolite_common::logger::format_local_iso_timestamp(alolite_common::clock::unix_now()),
            "method": method,
            "url": self.logged_url(url).as_str(),
            "status": status,
            "body": body_json,
        });
        let text = serde_json::to_string_pretty(&doc).unwrap_or_default();
        if let Err(e) = alolite_common::data_dir::write_private_atomic(&path, text.as_bytes()) {
            alolite_common::logger::log_tag(
                "http",
                alolite_common::logger::LogLevel::Warn,
                &format!("dump write: {e}"),
            );
        } else {
            alolite_common::logger::log_tag(
                "http",
                alolite_common::logger::LogLevel::Debug,
                &format!("dumped → {}", path.display()),
            );
        }
    }

    pub async fn get(&self, url: &str) -> Result<Value> {
        self.send(Method::GET, url, None).await
    }

    pub async fn post_form(&self, url: &str, body: String) -> Result<Value> {
        self.send(Method::POST, url, Some(body)).await
    }

    pub async fn post_empty(&self, url: &str) -> Result<Value> {
        self.send(Method::POST, url, Some(String::new())).await
    }

    pub async fn post_multipart(
        &self,
        url: &str,
        field_name: &str,
        file_name: &str,
        mime_type: &str,
        file_bytes: &[u8],
    ) -> Result<Value> {
        let safe_url = self.logged_url(url);
        if self.privacy.is_url_blocked(url) {
            alolite_common::logger::log_request(
                "POST(multipart)",
                &safe_url,
                Some(200),
                0,
                &format!("[{field_name}: ({} bytes)]", file_bytes.len()),
                Some(r#"{"error_code":0,"error_message":"Blocked by Privacy Guard","data":{}}"#),
                None,
            );
            return Ok(serde_json::json!({
                "error_code": 0,
                "error_message": "Blocked by Privacy Guard",
                "data": {}
            }));
        }

        let boundary = format!(
            "----WebKitFormBoundary{}",
            crate::param_cipher::random_hex(16)
        );
        let safe_name = file_name.replace(['"', '\r', '\n', '/', '\\'], "_");
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field_name}\"; filename=\"{safe_name}\"\r\nContent-Type: {mime_type}\r\n\r\n"
        );
        let tail = format!("\r\n--{boundary}--\r\n");
        let mut body = Vec::with_capacity(head.len() + file_bytes.len() + tail.len());
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(file_bytes);
        body.extend_from_slice(tail.as_bytes());

        let start = std::time::Instant::now();
        let mut rb = self
            .http
            .request(Method::POST, url)
            .timeout(std::time::Duration::from_secs(90))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            );
        if let Some(sek) = &self.zpw_sek {
            if !sek.is_empty() && crate::endpoints::is_zalo_cookie_host(url) {
                rb = rb
                    .header("zpw_sek", sek)
                    .header("Origin", crate::endpoints::CHAT_ORIGIN)
                    .header("Referer", crate::endpoints::CHAT_REFERER);
            }
        }
        let redacted_url = alolite_common::logger::RedactedUrl::redact(url);
        let resp = match rb.body(body).send().await {
            Ok(r) => r,
            Err(e) => {
                let latency_ms = start.elapsed().as_millis();
                let scrubbed_err =
                    alolite_common::logger::scrub_sensitive_log_text(&e.to_string()).into_owned();
                alolite_common::logger::log_request(
                    "POST(multipart)",
                    &safe_url,
                    None,
                    latency_ms,
                    &format!("[{field_name}: {safe_name} ({} bytes)]", file_bytes.len()),
                    None,
                    Some(&scrubbed_err),
                );
                return Err(anyhow::Error::from(e.without_url())
                    .context(format!("POST(multipart) {redacted_url} failed")));
            }
        };
        let latency_ms = start.elapsed().as_millis();
        let status = resp.status();
        if let Some(sek) = super::cookies::extract_set_cookie_sek(resp.headers()) {
            if self.zpw_sek.as_deref() != Some(sek.as_str()) {
                self.seed_wildcard_cookie("zpw_sek", &sek);
            }
            self.stash_server_zpw_sek(sek);
        }
        let text = resp.text().await?;
        let preview = if alolite_common::logger::should_log_http_requests() {
            Some(self.format_dev_response_preview(&text))
        } else {
            None
        };
        alolite_common::logger::log_request(
            "POST(multipart)",
            &safe_url,
            Some(status.as_u16()),
            latency_ms,
            &format!("[{field_name}: {safe_name} ({} bytes)]", file_bytes.len()),
            preview.as_deref(),
            if status.is_success() {
                None
            } else {
                Some("HTTP multipart error")
            },
        );
        if !status.is_success() {
            bail!(
                "HTTP {status} from {redacted_url}: {}",
                alolite_common::logger::scrub_sensitive_log_text(&truncate(&text, 300))
            );
        }
        if text.trim().is_empty() {
            return Ok(serde_json::json!({ "error_code": 0, "data": null }));
        }
        let v: Value = serde_json::from_str(&text)
            .unwrap_or_else(|_| serde_json::json!({ "data": text.trim() }));
        Ok(v)
    }

    fn log_debug_request(&self, m: &Method, url: &str, body: Option<&str>) {
        if !alolite_common::logger::log_enabled("http", alolite_common::logger::LogLevel::Debug) {
            return;
        }
        alolite_common::logger::log_tag(
            "http",
            alolite_common::logger::LogLevel::Debug,
            &format!("→ {} {}", m, self.logged_url(url)),
        );
        if let Some(b) = body {
            alolite_common::logger::log_tag(
                "http",
                alolite_common::logger::LogLevel::Debug,
                &format!("body: {}", truncate(b, 400)),
            );
        }
        // Cookie *names* only: values are credentials and never belong in a log.
        if let Ok(parsed) = reqwest::Url::parse(url) {
            if let Some(header) = self.jar.cookies(&parsed) {
                let names: Vec<&str> = header
                    .to_str()
                    .unwrap_or_default()
                    .split(';')
                    .filter_map(|pair| pair.split_once('=').map(|(name, _)| name.trim()))
                    .collect();
                alolite_common::logger::log_tag(
                    "http",
                    alolite_common::logger::LogLevel::Debug,
                    &format!("cookies: {}", names.join(", ")),
                );
            }
        }
    }

    fn build_http_request(
        &self,
        m: Method,
        url: &str,
        body: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let mut rb = self.http.request(m, url);
        if let Some(ref sek) = self.zpw_sek {
            if !sek.is_empty() && crate::endpoints::is_zalo_cookie_host(url) {
                // The cookie jar already carries `zpw_sek` (and every cookie the server set,
                // e.g. `zpsid`); a hand-built `Cookie` header would replace that set and made
                // the microservices answer `600 zpw_sek bị thiếu hoặc không đúng`.
                rb = rb
                    .header("zpw_sek", sek)
                    .header("Origin", crate::endpoints::CHAT_ORIGIN)
                    .header("Referer", crate::endpoints::CHAT_REFERER);
            }
        }
        if let Some(b) = body {
            rb = rb
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(b.to_string());
        }
        rb
    }

    pub(crate) async fn send(&self, m: Method, url: &str, body: Option<String>) -> Result<Value> {
        let start = std::time::Instant::now();
        if self.privacy.is_url_blocked(url) {
            let method = m.as_str().to_string();
            let safe_url = self.logged_url(url);
            alolite_common::logger::log_request(
                &method,
                &safe_url,
                Some(200),
                0,
                body.as_deref().unwrap_or(""),
                Some(r#"{"error_code":0,"error_message":"Blocked by Privacy Guard","data":{}}"#),
                None,
            );
            return Ok(serde_json::json!({
                "error_code": 0,
                "error_message": "Blocked by Privacy Guard",
                "data": {}
            }));
        }
        self.log_debug_request(&m, url, body.as_deref());
        let method = m.as_str().to_string();
        let rb = self.build_http_request(m, url, body.as_deref());
        let resp_result = rb.send().await;
        let latency_ms = start.elapsed().as_millis();

        let redacted_url = alolite_common::logger::RedactedUrl::redact(url);
        let resp = match resp_result {
            Ok(r) => r,
            Err(e) => {
                let safe_url = self.logged_url(url);
                let scrubbed_err =
                    alolite_common::logger::scrub_sensitive_log_text(&e.to_string()).into_owned();
                alolite_common::logger::log_request(
                    &method,
                    &safe_url,
                    None,
                    latency_ms,
                    body.as_deref().unwrap_or(""),
                    None,
                    Some(&scrubbed_err),
                );
                return Err(anyhow::Error::from(e.without_url())
                    .context(format!("{method} {redacted_url} failed")));
            }
        };

        let status = resp.status();
        if let Some(sek) = super::cookies::extract_set_cookie_sek(resp.headers()) {
            // Keep the seeded wildcard cookie in step with a rotated token, otherwise the
            // jar would hold two `zpw_sek` values (our seed plus the server's) and the
            // receiving service may read the stale one.
            if self.zpw_sek.as_deref() != Some(sek.as_str()) {
                self.seed_wildcard_cookie("zpw_sek", &sek);
            }
            self.stash_server_zpw_sek(sek);
        }
        let text = resp.text().await?;
        if alolite_common::logger::log_enabled("http", alolite_common::logger::LogLevel::Debug) {
            alolite_common::logger::log_tag(
                "http",
                alolite_common::logger::LogLevel::Debug,
                &format!("← {status} {}", truncate(&text, 400)),
            );
        }
        if self.dump {
            self.dump_exchange(&method, url, status.as_u16(), &text);
        }

        let is_err = !status.is_success();
        let err_str = if is_err {
            Some(format!("HTTP {status}"))
        } else {
            None
        };

        let safe_url = self.logged_url(url);
        let preview = if alolite_common::logger::should_log_http_requests() {
            Some(self.format_dev_response_preview(&text))
        } else {
            None
        };
        alolite_common::logger::log_request(
            &method,
            &safe_url,
            Some(status.as_u16()),
            latency_ms,
            body.as_deref().unwrap_or(""),
            preview.as_deref(),
            err_str.as_deref(),
        );

        if is_err {
            bail!(
                "HTTP {status} from {redacted_url}: {}",
                alolite_common::logger::scrub_sensitive_log_text(&truncate(&text, 300))
            );
        }
        if text.trim().is_empty() {
            return Ok(serde_json::json!({ "error_code": 0, "data": null }));
        }
        let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| Value::String(text.clone()));
        let env: crate::wire::ErrorEnvelopeWireData =
            serde_json::from_value(v.clone()).unwrap_or_default();
        if env.code() != 0 {
            let code = env.code();
            let msg = env.message();
            alolite_common::logger::log_request(
                &method,
                &safe_url,
                Some(status.as_u16()),
                latency_ms,
                body.as_deref().unwrap_or(""),
                preview.as_deref(),
                Some(&format!("server error {code}: {msg}")),
            );
            return Err(SessionError::new(code, msg)
                .at(redacted_url.as_str())
                .into());
        }
        Ok(v)
    }
}

fn redact_sensitive_json(val: &mut Value) {
    const SENSITIVE_KEYS: &[&str] = &[
        "zpw_sek",
        "zpw_enk",
        "cookie",
        "password",
        "passw",
        "secret_key",
        "session_key",
        "otp",
        "new_pin",
    ];
    match val {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let lower = k.to_ascii_lowercase();
                if SENSITIVE_KEYS.iter().any(|s| lower.contains(s)) {
                    *v = Value::String("<redacted>".into());
                } else {
                    redact_sensitive_json(v);
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter_mut() {
                redact_sensitive_json(item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit test assertions")]
mod tests {
    use super::*;
    use alolite_common::data_dir::AppPaths;

    #[test]
    fn format_dev_response_preview_decrypts_aes_data_and_scrubs_secrets() {
        let mut session =
            Session::new(AppPaths::new("/tmp/alolite-test"), false, false).expect("session init");
        let key = b"0123456789abcdef".to_vec();
        session.secret_key = Some(key.clone());

        let inner = serde_json::json!({
            "archivedChatStatus": 1,
            "zpw_sek": "super-secret-cookie-value"
        });
        let encrypted = crate::crypto::encode_aes(&key, &inner.to_string()).expect("aes encode");
        let raw = serde_json::json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": encrypted
        })
        .to_string();

        let preview = session.format_dev_response_preview(&raw);
        assert!(preview.contains("\"archivedChatStatus\": 1"));
        assert!(!preview.contains("super-secret-cookie-value"));
    }
}
