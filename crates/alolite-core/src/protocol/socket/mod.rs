mod codec;
mod engine;
mod transport;

use serde_json::{json, Value};

use crate::clock::now_ms;
use crate::protocol::registry::ws;
use crate::session::Session;

pub use engine::{WsConfig, WsEvent, WsQueueState};
pub use transport::{spawn, spawn_cancellable};

pub(super) fn trace_enabled(trace_env: bool) -> bool {
    trace_env || crate::logger::log_enabled("ws", crate::logger::LogLevel::Trace)
}

macro_rules! ws_trace {
    ($trace_env:expr, $($arg:tt)*) => {
        if $crate::protocol::socket::trace_enabled($trace_env) {
            $crate::logger::emit_tag(
                "ws",
                $crate::logger::LogLevel::Trace,
                &format!($($arg)*),
            );
        }
    };
}
pub(super) use ws_trace;

pub fn send_ws_frame(
    s: &Session,
    cmd: u16,
    sub_cmd: u8,
    version: u8,
    data: Option<&Value>,
) -> bool {
    let frame = codec::encode_frame(cmd, sub_cmd, version, data);
    let guard = s.ws_outbound.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref tx) = *guard {
        return tx.send(frame).is_ok();
    }
    false
}

pub fn send_mobile_wakeup(s: &Session, sync_id: &str) -> bool {
    let req_id = format!("req_592_{}", now_ms());
    let body = json!({
        "reqId": req_id,
        "syncId": sync_id,
        "toDevice": 0
    });
    send_ws_frame(s, ws::SYNC_REQUEST_MOBILE_WAKE_UP, 0, 1, Some(&body))
}

pub fn send_sync_message_ws_request(s: &Session, payload: &Value) -> bool {
    let req_id = format!("req_590_{}", now_ms());
    let body = json!({
        "reqId": req_id,
        "data": payload
    });
    send_ws_frame(s, ws::SYNC_MESSAGE_REQUEST, 0, 1, Some(&body))
}
