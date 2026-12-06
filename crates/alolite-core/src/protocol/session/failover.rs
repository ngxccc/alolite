use std::future::Future;

use anyhow::Result;
use serde_json::Value;

use super::status::SessionError;
use super::Session;

impl Session {
    /// True only for transport failures or HTTP 404; never fails over on typed [`SessionError`]s.
    pub fn should_failover_candidate(err: &anyhow::Error) -> bool {
        if err.downcast_ref::<SessionError>().is_some() {
            return false;
        }
        if err.downcast_ref::<reqwest::Error>().is_some() {
            return true;
        }
        let msg = err.to_string();
        msg.starts_with("HTTP 404")
            || msg.contains("HTTP 404 ")
            || msg.contains("connection refused")
            || msg.contains("timed out")
            || msg.contains("dns error")
    }

    pub async fn request_with_candidates<F, Fut>(
        &self,
        endpoint: &str,
        path_and_query: &str,
        mut send_fn: F,
    ) -> Result<Value>
    where
        F: FnMut(String) -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        let candidates = self.domains.candidates(endpoint);
        let suffix = if path_and_query.starts_with('/') {
            path_and_query.to_string()
        } else {
            format!("/{path_and_query}")
        };
        let mut last_err: Option<anyhow::Error> = None;
        for host in candidates {
            let url = format!("{host}{suffix}");
            match send_fn(url).await {
                Ok(val) => {
                    self.domains.remember_winner(endpoint, &host);
                    return Ok(val);
                }
                Err(e) => {
                    if !Self::should_failover_candidate(&e) {
                        return Err(e);
                    }
                    crate::logger::log_error(
                        &format!("session::failover::{endpoint}"),
                        &format!("host {host} failed ({e}), trying next candidate"),
                    );
                    last_err = Some(e);
                }
            }
        }
        Err(last_err
            .unwrap_or_else(|| anyhow::anyhow!("no host candidates for endpoint {endpoint}")))
    }

    pub async fn get_endpoint(&self, endpoint: &str, path_and_query: &str) -> Result<Value> {
        self.request_with_candidates(endpoint, path_and_query, |url| async move {
            self.get(&url).await
        })
        .await
    }

    pub async fn post_endpoint_form(
        &self,
        endpoint: &str,
        path_and_query: &str,
        body: String,
    ) -> Result<Value> {
        self.request_with_candidates(endpoint, path_and_query, |url| {
            let b = body.clone();
            async move { self.post_form(&url, b).await }
        })
        .await
    }

    pub async fn post_endpoint_empty(&self, endpoint: &str, path_and_query: &str) -> Result<Value> {
        self.request_with_candidates(endpoint, path_and_query, |url| async move {
            self.post_empty(&url).await
        })
        .await
    }

    /// Execute an authenticated `GET` against a [`crate::protocol::registry::CommandSpec`] (`INV-1`).
    pub async fn api_get(
        &self,
        spec: crate::protocol::registry::CommandSpec,
        params: Option<&Value>,
    ) -> Result<Value> {
        self.api_get_with_query(spec, params, "").await
    }

    /// Execute an authenticated `GET` against a [`crate::protocol::registry::CommandSpec`] with trailing query flags (`INV-1`).
    pub async fn api_get_with_query(
        &self,
        spec: crate::protocol::registry::CommandSpec,
        params: Option<&Value>,
        extra_query: &str,
    ) -> Result<Value> {
        let mut pq = spec.query_path(self, params)?;
        let trimmed = extra_query.trim_start_matches('&');
        if !trimmed.is_empty() {
            pq.push('&');
            pq.push_str(trimmed);
        }
        let resp = self.get_endpoint(spec.domain.service_key(), &pq).await?;
        Ok(self.maybe_decrypt(resp, self.session_key_bytes()).await)
    }

    /// `GET` via [`crate::protocol::registry::CommandSpec`], falling back to unencrypted `params=` when no AES key is present.
    pub async fn api_get_with_plain_fallback(
        &self,
        spec: crate::protocol::registry::CommandSpec,
        params: Option<&Value>,
        log_scope: &str,
    ) -> Result<Value> {
        let pq = match params {
            Some(v) => match self.encoded_params(v) {
                Ok(enc) => format!("{}?{}&params={enc}", spec.path, self.common_params()),
                Err(e) => {
                    crate::logger::log_error(log_scope, &e.to_string());
                    format!(
                        "{}?{}&{}",
                        spec.path,
                        self.common_params(),
                        Self::plain_params(v)
                    )
                }
            },
            None => format!("{}?{}", spec.path, self.common_params()),
        };
        let resp = self.get_endpoint(spec.domain.service_key(), &pq).await?;
        Ok(self.maybe_decrypt(resp, self.session_key_bytes()).await)
    }

    /// Execute an authenticated `POST` against a [`crate::protocol::registry::CommandSpec`] (`INV-1`).
    pub async fn api_post(
        &self,
        spec: crate::protocol::registry::CommandSpec,
        params: Option<&Value>,
    ) -> Result<Value> {
        let (pq, form) = spec.post_parts(self, params)?;
        let resp = self
            .post_endpoint_form(spec.domain.service_key(), &pq, form)
            .await?;
        Ok(self.maybe_decrypt(resp, self.session_key_bytes()).await)
    }

    /// Execute an authenticated `POST` with AES-encrypted `params` in the query string and an empty body (`INV-1`).
    pub async fn api_post_query(
        &self,
        spec: crate::protocol::registry::CommandSpec,
        params: Option<&Value>,
    ) -> Result<Value> {
        let pq = spec.query_path(self, params)?;
        let resp = self
            .post_endpoint_empty(spec.domain.service_key(), &pq)
            .await?;
        Ok(self.maybe_decrypt(resp, self.session_key_bytes()).await)
    }

    pub async fn api_get_id(&self, command_id: u32, params: Option<&Value>) -> Result<Value> {
        let spec = crate::protocol::registry::lookup_command(command_id)
            .ok_or_else(|| anyhow::anyhow!("unknown Zalo HTTP commandId: {command_id}"))?;
        self.api_get(spec, params).await
    }

    pub async fn api_post_id(&self, command_id: u32, params: Option<&Value>) -> Result<Value> {
        let spec = crate::protocol::registry::lookup_command(command_id)
            .ok_or_else(|| anyhow::anyhow!("unknown Zalo HTTP commandId: {command_id}"))?;
        self.api_post(spec, params).await
    }

    /// Execute an authenticated multipart `POST` with AES-encrypted `params` in the query string (`INV-1`, `INV-2`).
    pub async fn api_post_multipart(
        &self,
        spec: crate::protocol::registry::CommandSpec,
        params: Option<&Value>,
        field_name: &str,
        file_name: &str,
        mime_type: &str,
        file_bytes: &[u8],
    ) -> Result<Value> {
        let pq = spec.query_path(self, params)?;
        let resp = self
            .request_with_candidates(spec.domain.service_key(), &pq, |url| async move {
                self.post_multipart(&url, field_name, file_name, mime_type, file_bytes)
                    .await
            })
            .await?;
        let decrypted = self.maybe_decrypt(resp, self.session_key_bytes()).await;
        crate::protocol::wire::check_envelope_error(&decrypted)?;
        Ok(decrypted)
    }
}
