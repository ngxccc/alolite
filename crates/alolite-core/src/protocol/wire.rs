use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::clock::now_ms;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::session::{LoginInfo, Session};

pub fn require_login(s: &Session) -> Result<&LoginInfo> {
    s.login.as_ref().ok_or_else(|| {
        TypedCoreError::with_reason(
            CoreErrorCode::NotLoggedIn,
            CoreErrorReason::NotLoggedIn,
            "not logged in",
        )
        .into()
    })
}

pub fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut m = Map::with_capacity(pairs.len());
    for (k, v) in pairs {
        m.insert((*k).to_string(), v.clone());
    }
    Value::Object(m)
}

/// Unwraps `{"data": ...}` or nested `{"data": {"data": ...}}`.
pub fn unwrap_data(v: &Value) -> &Value {
    v.get("data")
        .and_then(|x| x.get("data").or(Some(x)))
        .unwrap_or(v)
}

pub fn pick_str(v: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        let Some(val) = v.get(*k) else {
            continue;
        };
        if let Some(s) = val.as_str() {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        } else if let Some(n) = val.as_i64() {
            return Some(n.to_string());
        } else if let Some(n) = val.as_u64() {
            return Some(n.to_string());
        }
    }
    None
}

pub fn val_i64(value: Option<&Value>) -> Option<i64> {
    value.and_then(|v| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok()))
}

pub fn val_u64(value: Option<&Value>) -> Option<u64> {
    value.and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
}

pub fn field_str(v: Option<&Value>) -> Option<String> {
    v.and_then(|v| {
        if let Some(s) = v.as_str() {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
        v.as_i64()
            .map(|n| n.to_string())
            .or_else(|| v.as_u64().map(|n| n.to_string()))
    })
}

/// Preserves `Some("")` vs absent `None` (no numeric fallback, unlike `field_str`).
pub fn opt_str(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str)
}

pub fn opt_text(v: Option<&Value>) -> &str {
    opt_str(v).unwrap_or("")
}

pub fn opt_string(v: Option<&Value>) -> Option<String> {
    opt_str(v).map(str::to_string)
}

/// Strict JSON number `u64`; use `val_u64` when the wire may stringify integers.
pub fn opt_u64(v: Option<&Value>) -> Option<u64> {
    v.and_then(Value::as_u64)
}

pub fn opt_url_str(v: Option<&Value>) -> Option<&str> {
    opt_str(v)
        .map(str::trim)
        .filter(|s| !s.is_empty() && (s.starts_with("http://") || s.starts_with("https://")))
}

pub fn opt_url(v: Option<&Value>) -> Option<String> {
    opt_url_str(v).map(str::to_string)
}

pub fn error_text(msg: &str) -> &str {
    if msg.is_empty() {
        "unknown"
    } else {
        msg
    }
}

/// Fails with a typed [`SessionError`] if either the outer or nested `data` envelope has a non-zero `error_code`.
pub fn check_envelope_error(resp: &Value) -> Result<()> {
    let outer = ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = outer.code_opt() {
        if code != 0 {
            return Err(crate::protocol::session::SessionError::new(
                code,
                error_text(outer.message()),
            )
            .into());
        }
    }
    if let Some(inner_val) = resp.get("data") {
        let inner = ErrorEnvelopeWireData::parse(inner_val);
        if let Some(code) = inner.code_opt() {
            if code != 0 {
                return Err(crate::protocol::session::SessionError::new(
                    code,
                    error_text(inner.message()),
                )
                .into());
            }
        }
    }
    Ok(())
}

/// Never-failing wire deserialization; malformed payloads degrade to `Default`.
pub trait WireData: Sized + Default + serde::de::DeserializeOwned {
    fn from_value(v: &Value) -> Self {
        Self::deserialize(v).unwrap_or_default()
    }
}

impl<T> WireData for T where T: Sized + Default + serde::de::DeserializeOwned {}

/// Trimmed non-empty identifier (`String` != `"0"` or positive `u64`).
pub fn wire_identity(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) if !s.trim().is_empty() && s.trim() != "0" => Some(s.trim().to_string()),
        Value::Number(n) => n.as_u64().filter(|id| *id > 0).map(|id| id.to_string()),
        _ => None,
    }
}

pub fn val_bool(value: Option<&Value>) -> Option<bool> {
    let v = value?;
    if let Some(b) = v.as_bool() {
        return Some(b);
    }
    if let Some(n) = v.as_i64() {
        return Some(n != 0);
    }
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
            return Some(true);
        }
        if trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
            return Some(false);
        }
    }
    None
}

pub fn is_group_flag(v: &Value) -> bool {
    val_bool(v.get("isGroup")).unwrap_or(false)
}

pub fn strip_group_prefix(thread_id: &str) -> &str {
    thread_id
        .trim_start_matches("group_")
        .trim_start_matches('g')
        .trim_start_matches('G')
}

pub fn ensure_ok_code(dec: &Value, context: &str) -> Result<()> {
    let code = val_i64(dec.get("error_code")).unwrap_or(0);
    if code != 0 {
        let msg = dec
            .get("error_message")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        bail!("{context}: error_code={code} ({msg})");
    }
    Ok(())
}

pub fn domain_or<'a>(slot: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = slot.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        fallback.trim_end_matches('/')
    } else {
        trimmed
    }
}

/// Falls back to `CHAT_SEND_FALLBACK` when `domains.chat` holds a long-polling or legacy host.
pub fn chat_send_host(s: &Session) -> &str {
    if s.domains.chat.contains("-msg-chat.")
        || s.domains.chat.contains("tt-chat2-wpa")
        || s.domains.chat.trim().is_empty()
    {
        crate::endpoints::CHAT_SEND_FALLBACK
    } else {
        s.domains.chat.trim_end_matches('/')
    }
}

pub fn iter_control_items(data_node: &Value) -> Vec<&Value> {
    if let Some(arr) = data_node.get("controls").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            out.push(item.get("content").unwrap_or(item));
        }
        return out;
    }
    if let Some(arr) = data_node.as_array() {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            if let Some(sub) = item.get("controls").and_then(Value::as_array) {
                out.reserve(sub.len());
                for s in sub {
                    out.push(s.get("content").unwrap_or(s));
                }
            } else {
                out.push(item.get("content").unwrap_or(item));
            }
        }
        return out;
    }
    vec![data_node.get("content").unwrap_or(data_node)]
}

pub fn parse_control_data(raw: Option<&Value>) -> Value {
    match raw {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    }
}

static LAST_CLIENT_MESSAGE_ID: AtomicU64 = AtomicU64::new(0);

/// Allocates a strictly monotonic ms `clientId` so same-tick sends never collide (`INV-4`).
pub fn next_client_message_id() -> u64 {
    let now = now_ms();
    let mut current = LAST_CLIENT_MESSAGE_ID.load(Ordering::Relaxed);
    loop {
        let next = now.max(current.saturating_add(1));
        match LAST_CLIENT_MESSAGE_ID.compare_exchange_weak(
            current,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return next,
            Err(actual) => current = actual,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ZaloWireEnvelope<T> {
    pub error_code: i64,
    pub error_message: String,
    #[serde(default)]
    pub data: Option<T>,
}

/// Never-failing view of `{ error_code, error_message }` before domain-specific parsing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ErrorEnvelopeWireData {
    pub error_code: Option<Value>,
    pub error_message: Option<Value>,
}

impl ErrorEnvelopeWireData {
    pub fn parse(resp: &Value) -> Self {
        Self::from_value(resp)
    }

    pub fn code_opt(&self) -> Option<i64> {
        self.error_code.as_ref().and_then(Value::as_i64)
    }

    /// Missing or non-numeric values mean success (`0`).
    pub fn code(&self) -> i64 {
        self.error_code
            .as_ref()
            .and_then(Value::as_i64)
            .unwrap_or(0)
    }

    pub fn message(&self) -> &str {
        self.error_message
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or("")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SendMessageReceipt {
    pub msg_id: String,
    pub error_code: Option<i64>,
    pub error_message: Option<String>,
}

impl SendMessageReceipt {
    pub fn from_wire(resp: &Value) -> Self {
        let msg_id = resp
            .get("data")
            .and_then(|d| pick_str(d, &["msgId", "msg_id"]))
            .unwrap_or_default();
        let error_code = val_i64(resp.get("error_code")).filter(|c| *c != 0);
        let error_message = resp
            .get("error_message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Self {
            msg_id,
            error_code,
            error_message,
        }
    }

    pub fn is_ok(&self) -> bool {
        self.error_code.is_none()
    }

    pub fn err_code(&self) -> Option<i64> {
        self.error_code
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionAck {
    pub error_code: Option<i64>,
    pub error_message: Option<String>,
}
impl ActionAck {
    pub fn ok() -> Self {
        Self::default()
    }

    pub fn from_wire(resp: &Value) -> Self {
        let error_code = resp
            .get("error_code")
            .and_then(Value::as_i64)
            .filter(|c| *c != 0);
        let error_message = resp
            .get("error_message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Self {
            error_code,
            error_message,
        }
    }

    pub fn is_ok(&self) -> bool {
        self.error_code.is_none()
    }

    pub fn err_code(&self) -> Option<i64> {
        self.error_code
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unwrap_data_and_mixed_numeric_coercions_handle_zalo_wire_shapes() {
        let nested = json!({"error_code": 0, "data": {"data": {"count": "42", "ts": -5}}});
        let inner = unwrap_data(&nested);
        assert_eq!(val_u64(inner.get("count")), Some(42));
        assert_eq!(val_i64(inner.get("ts")), Some(-5));
        assert_eq!(strip_group_prefix("group_12345"), "12345");
        assert_eq!(strip_group_prefix("g999"), "999");
        assert!(is_group_flag(&json!({"isGroup": 1})));
        assert!(is_group_flag(&json!({"isGroup": true})));
        assert!(is_group_flag(&json!({"isGroup": "true"})));
        assert!(!is_group_flag(&json!({"isGroup": 0})));
    }

    #[test]
    fn request_ids_are_strictly_monotonic_within_same_clock_tick() {
        let a = next_client_message_id();
        let b = next_client_message_id();
        let c = next_client_message_id();
        assert!(a < b && b < c);
    }

    #[test]
    fn typed_receipts_normalize_nonzero_error_codes_and_numeric_msg_ids() {
        let ok_num = json!({"error_code": 0, "data": {"msgId": 987654321_u64}});
        let r = SendMessageReceipt::from_wire(&ok_num);
        assert!(r.is_ok());
        assert_eq!(r.msg_id, "987654321");
        assert_eq!(r.err_code(), None);

        let err_ack = json!({"error_code": 18022, "error_message": "Invalid Signature"});
        let ack = ActionAck::from_wire(&err_ack);
        assert!(!ack.is_ok());
        assert_eq!(ack.err_code(), Some(18022));
        assert_eq!(ack.error_message.as_deref(), Some("Invalid Signature"));
    }
}
