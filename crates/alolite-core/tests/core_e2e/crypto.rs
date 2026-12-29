use serde_json::{json, Value};

/// Deterministic 16-byte `zpw_enk` AES-128-CBC key shared between the fake server and `Session`.
pub const TEST_ZPW_KEY: &[u8] = b"1234567890123456";

/// Encrypt an inner JSON payload into Zalo's standard `{"error_code":0,"data":"<base64>"}` envelope.
pub fn encrypt_envelope(inner: &Value) -> String {
    let encoded = alolite_protocol::crypto::encode_aes(TEST_ZPW_KEY, &inner.to_string())
        .expect("encrypt test envelope");
    json!({
        "error_code": 0,
        "data": encoded,
    })
    .to_string()
}

/// Build an unencrypted outer error envelope (e.g., auth expiry `600` or `-102`).
pub fn error_envelope(error_code: i64, error_message: &str) -> String {
    json!({
        "error_code": error_code,
        "error_message": error_message,
        "data": "",
    })
    .to_string()
}

/// Extract and AES-decrypt the `params` field from a form-encoded body or query string.
pub fn decrypt_params(form_or_query: &str) -> Option<Value> {
    let parsed = reqwest::Url::parse(&format!("http://localhost/?{form_or_query}")).ok()?;
    let enc = parsed
        .query_pairs()
        .find(|(k, _)| k == "params")
        .map(|(_, v)| v.into_owned())?;
    let plain = alolite_protocol::crypto::decode_aes(TEST_ZPW_KEY, &enc).ok()?;
    serde_json::from_str(&plain).ok()
}
