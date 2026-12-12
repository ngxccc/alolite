use anyhow::Result;
use serde_json::Value;

use super::privacy::{truncate, urlencode};
use super::{Session, ZPW_TYPE, ZPW_VER};
use crate::crypto;

impl Session {
    pub fn common_params(&self) -> String {
        format!("zpw_ver={ZPW_VER}&zpw_type={ZPW_TYPE}")
    }

    pub fn session_key_bytes(&self) -> &[u8] {
        self.secret_key.as_deref().unwrap_or(&[])
    }

    /// Encrypt and URL-encode `v` as `params` (`INV-1`).
    pub fn encoded_params(&self, v: &Value) -> Result<String> {
        let key = self
            .secret_key
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("no session key yet (pre-login)"))?;
        let b64 = crypto::encode_aes(key, &v.to_string())?;
        Ok(urlencode(&b64))
    }

    pub fn plain_params(v: &Value) -> String {
        format!("params={}", urlencode(&v.to_string()))
    }

    /// Decrypts base64 AES `data` payloads when a session key is present, returning `v` otherwise.
    pub async fn maybe_decrypt(&self, v: Value, key: &[u8]) -> Value {
        let Some(data) = v.get("data") else {
            return v;
        };
        let Some(b64) = data.as_str() else {
            return v;
        };
        if b64.is_empty() || b64.starts_with('{') || key.is_empty() {
            return v;
        }
        match crate::crypto::decode_aes(key, b64) {
            Ok(pt) => match serde_json::from_str::<Value>(&pt) {
                Ok(inner) => {
                    let err_code = inner.get("error_code").and_then(Value::as_i64).unwrap_or(0);
                    if err_code != 0 {
                        alolite_common::logger::log_tag(
                            "crypto",
                            alolite_common::logger::LogLevel::Debug,
                            &format!(
                                "data decrypted ({} bytes): {}",
                                pt.len(),
                                truncate(&pt, 240)
                            ),
                        );
                    } else {
                        alolite_common::logger::log_tag(
                            "crypto",
                            alolite_common::logger::LogLevel::Debug,
                            &format!("data decrypted ({} bytes)", pt.len()),
                        );
                    }
                    inner
                }
                Err(e) => {
                    alolite_common::logger::log_tag(
                        "crypto",
                        alolite_common::logger::LogLevel::Warn,
                        &format!("data decrypted but not JSON: {e} / {}", truncate(&pt, 200)),
                    );
                    v
                }
            },
            Err(e) => {
                alolite_common::logger::log_tag(
                    "crypto",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("data decrypt failed: {e}"),
                );
                v
            }
        }
    }
}
