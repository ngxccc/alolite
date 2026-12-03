use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::clock::now_ms;
use crate::protocol::session::{LoginInfo, Session};

pub fn require_login(s: &Session) -> Result<&LoginInfo> {
    s.login
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("chưa đăng nhập"))
}

pub fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut m = Map::new();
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
        if let Some(s) = v.get(*k).and_then(Value::as_str) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
        if let Some(n) = v.get(*k).and_then(Value::as_i64) {
            return Some(n.to_string());
        }
        if let Some(n) = v.get(*k).and_then(Value::as_u64) {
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

/// Never-failing wire deserialization; malformed payloads degrade to `Default`.
pub trait WireData: Sized + Default + serde::de::DeserializeOwned {
    fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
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

pub fn is_group_flag(v: &Value) -> bool {
    v.get("isGroup")
        .and_then(|g| {
            g.as_bool()
                .or_else(|| g.as_i64().map(|n| n != 0))
                .or_else(|| {
                    g.as_str()
                        .map(|s| s == "1" || s.eq_ignore_ascii_case("true"))
                })
        })
        .unwrap_or(false)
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
    let mut out = Vec::new();
    if let Some(arr) = data_node.get("controls").and_then(Value::as_array) {
        for item in arr {
            out.push(item.get("content").unwrap_or(item));
        }
    } else if let Some(arr) = data_node.as_array() {
        for item in arr {
            if let Some(sub) = item.get("controls").and_then(Value::as_array) {
                for s in sub {
                    out.push(s.get("content").unwrap_or(s));
                }
            } else {
                out.push(item.get("content").unwrap_or(item));
            }
        }
    } else {
        out.push(data_node.get("content").unwrap_or(data_node));
    }
    out
}

pub fn parse_control_data(raw: Option<&Value>) -> Value {
    match raw {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    }
}

pub fn strip_vn_diacritics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for raw in s.chars() {
        for c in raw.to_lowercase() {
            let mapped = match c {
                'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ'
                | 'ắ' | 'ặ' | 'ẳ' | 'ẵ' => 'a',
                'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => {
                    'e'
                }
                'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' => 'i',
                'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ'
                | 'ớ' | 'ợ' | 'ở' | 'ỡ' => 'o',
                'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => {
                    'u'
                }
                'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
                'đ' => 'd',
                '\u{a0}' => ' ',
                other => other,
            };
            out.push(mapped);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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
        serde_json::from_value(resp.clone()).unwrap_or_default()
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
