//! Pure WebSocket protocol state machine (auth, ping, pull cursors, frame dispatch).

use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::fmt;
use std::time::Duration;
use zeroize::Zeroizing;

use super::codec::{decode_frame, decrypt_payload, encode_frame};
use super::ws_trace;
use crate::registry::ws;
use crate::session::truncate;
use crate::wire::{error_text, ErrorEnvelopeWireData, WireData};

mod queue;
#[cfg(test)]
mod tests;
mod wire;

pub(super) use queue::QueueCursorStore;
pub use queue::WsQueueState;
pub use wire::WsEvent;

use wire::{
    encode_pull_frame, AuthDataWireData, HasMsgDataWireData, PullPayloadDataWireData,
    SocketFrameWireData,
};

const DEFAULT_PING_SECS: u64 = 15;
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 15;
const DEFAULT_SEND_TIMEOUT_SECS: u64 = 10;
const DEFAULT_INITIAL_BACKOFF_SECS: u64 = 2;
const DEFAULT_MAX_BACKOFF_SECS: u64 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsConfig {
    pub ws_url_override: Option<String>,
    pub force_voip_queue: bool,
    pub ping_interval: Duration,
    pub connect_timeout: Duration,
    pub send_timeout: Duration,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for WsConfig {
    fn default() -> Self {
        Self {
            ws_url_override: None,
            force_voip_queue: false,
            ping_interval: Duration::from_secs(DEFAULT_PING_SECS),
            connect_timeout: Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS),
            send_timeout: Duration::from_secs(DEFAULT_SEND_TIMEOUT_SECS),
            initial_backoff: Duration::from_secs(DEFAULT_INITIAL_BACKOFF_SECS),
            max_backoff: Duration::from_secs(DEFAULT_MAX_BACKOFF_SECS),
        }
    }
}

impl WsConfig {
    /// Captures process environment overrides (`ZCALL_WS`, `ZCALL_WS_FORCE_VOIP`) once.
    pub fn from_env() -> Self {
        Self {
            ws_url_override: std::env::var("ZCALL_WS").ok().filter(|s| !s.is_empty()),
            force_voip_queue: std::env::var("ZCALL_WS_FORCE_VOIP").ok().as_deref() == Some("1"),
            ..Self::default()
        }
    }
}

#[derive(Debug)]
pub(super) struct WsSend {
    pub frame: Vec<u8>,
    pub fatal_on_error: bool,
    pub trace_label: Option<Cow<'static, str>>,
}

#[derive(Debug)]
pub(super) struct WsFrameOutcome {
    pub event: Option<WsEvent>,
    pub emit_before_sends: bool,
    pub sends: Vec<WsSend>,
}

impl WsFrameOutcome {
    fn empty() -> Self {
        Self {
            event: None,
            emit_before_sends: false,
            sends: Vec::new(),
        }
    }
}

pub(super) struct WsProtocolEngine {
    config: WsConfig,
    cipher_key: Option<Zeroizing<Vec<u8>>>,
    authed: bool,
    req_id: u64,
}

impl fmt::Debug for WsProtocolEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WsProtocolEngine")
            .field("config", &self.config)
            .field(
                "cipher_key",
                &self.cipher_key.as_ref().map(|_| "<redacted>"),
            )
            .field("authed", &self.authed)
            .field("req_id", &self.req_id)
            .finish()
    }
}

impl WsProtocolEngine {
    pub(super) fn new(config: WsConfig) -> Self {
        Self {
            config,
            cipher_key: None,
            authed: false,
            req_id: 0,
        }
    }

    pub(super) fn config(&self) -> &WsConfig {
        &self.config
    }

    pub(super) fn is_authed(&self) -> bool {
        self.authed
    }

    fn next_req_id(&mut self) -> String {
        let id = format!("req_{}", self.req_id);
        self.req_id += 1;
        id
    }

    pub(super) fn build_ws_url(
        &self,
        domains_ws: &[String],
        common_params: &str,
        endpoint_idx: usize,
        now_ms: u64,
    ) -> String {
        let base = self
            .config
            .ws_url_override
            .clone()
            .or_else(|| {
                if domains_ws.is_empty() {
                    None
                } else {
                    Some(domains_ws[endpoint_idx % domains_ws.len()].clone())
                }
            })
            .unwrap_or_else(|| crate::endpoints::WS_DEFAULT.to_string());
        // The server's `zlpws` front end answers `501 Not Implemented` to a request line with an
        // empty path (`GET ?zpw_ver=...`), so always send an explicit `/`.
        let (host, query) = match base.split_once('?') {
            Some((h, q)) => (h, Some(q)),
            None => (base.as_str(), None),
        };
        let after_scheme = host.split_once("://").map(|(_, rest)| rest).unwrap_or(host);
        let has_path = after_scheme.contains('/');
        let mut url = format!("{host}{}", if has_path { "" } else { "/" });
        let extra = format!("{common_params}&t={now_ms}");
        url.push('?');
        if let Some(q) = query {
            url.push_str(q);
            url.push('&');
        }
        url.push_str(&extra);
        url
    }

    pub(super) fn on_ping_tick(&self, now_ms: u64) -> Option<Vec<u8>> {
        if !self.authed {
            return None;
        }
        let body = json!({ "eventId": now_ms });
        Some(encode_frame(
            ws::PING,
            ws::SUB_KEEP_CONNECTION,
            1,
            Some(&body),
        ))
    }

    pub(super) fn on_outbound_frame(&self, frame: Vec<u8>) -> Option<Vec<u8>> {
        if self.authed {
            Some(frame)
        } else {
            ws_trace!("drop outbound ws frame before auth");
            None
        }
    }

    pub(super) fn on_binary_frame(
        &mut self,
        buf: &[u8],
        queue_store: &impl QueueCursorStore,
    ) -> Result<WsFrameOutcome> {
        let Some((version, cmd, sub_cmd, envelope)) = decode_frame(buf) else {
            ws_trace!("<- undecodable {} bytes", buf.len());
            return Ok(WsFrameOutcome::empty());
        };

        let frame = SocketFrameWireData::from_value(&envelope);
        let encrypt = frame.encrypt();
        let err = frame.error_code();
        if cmd == ws::AUTHEN {
            ws_trace!(
                "<- v{version} cmd={cmd} sub={sub_cmd} enc={encrypt} err={err:?} <auth-redacted>"
            );
            return self.handle_authen(version, cmd, sub_cmd, &frame, encrypt, queue_store);
        }

        ws_trace!(
            "<- v{version} cmd={cmd} sub={sub_cmd} enc={encrypt} err={err:?} {}",
            truncate(&envelope.to_string(), 200)
        );

        let payload = if encrypt == 0 {
            envelope
        } else {
            match frame.raw_data_opt() {
                Some(d) => {
                    decrypt_payload(self.cipher_key.as_deref().map(Vec::as_slice), encrypt, d)
                        .ok()
                        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                        .unwrap_or(envelope)
                }
                None => envelope,
            }
        };

        let payload_frame = SocketFrameWireData::from_value(&payload);
        let payload_data = payload_frame.data_value();
        let mut sends = Vec::new();
        let trace_on = super::trace_enabled();

        if cmd == ws::HAS_MSG {
            if let Some((qid, ids)) = payload_data
                .map(HasMsgDataWireData::from_value)
                .and_then(HasMsgDataWireData::into_parts)
            {
                let id = self.next_req_id();
                let get_req = json!({
                    "queueId": qid,
                    "ids": ids,
                    "lastId": "1",
                    "reqId": id,
                });
                let trace_label = trace_on.then(|| Cow::Owned(format!("-> get_msg 570_0 {id}")));
                sends.push(WsSend {
                    frame: encode_frame(ws::GET_MSG, 0, 1, Some(&get_req)),
                    fatal_on_error: false,
                    trace_label,
                });
            }
        }

        if let Some(pull_data) = payload_data.map(PullPayloadDataWireData::from_value) {
            if pull_data.has_more() {
                let qkey = format!("{cmd}_{sub_cmd}");
                let (last_id, pre_ids) = pull_data.next_pull_cursor(&qkey);
                let id = self.next_req_id();
                let trace_label = trace_on.then(|| Cow::Owned(format!("-> pull next {qkey} {id}")));
                sends.push(WsSend {
                    frame: encode_pull_frame(cmd, sub_cmd, false, &id, last_id, pre_ids),
                    fatal_on_error: false,
                    trace_label,
                });
            }
        }

        let ws_cursor_snapshot = queue_store.update_from_payload(cmd, sub_cmd, &payload);
        Ok(WsFrameOutcome {
            event: Some(WsEvent {
                cmd,
                sub_cmd,
                version,
                payload,
                ws_cursor_snapshot,
            }),
            emit_before_sends: false,
            sends,
        })
    }

    fn handle_authen(
        &mut self,
        version: u8,
        cmd: u16,
        sub_cmd: u8,
        frame: &SocketFrameWireData,
        encrypt: u8,
        queue_store: &impl QueueCursorStore,
    ) -> Result<WsFrameOutcome> {
        if let Some(key) = frame.cipher_key() {
            let decoded = Zeroizing::new(B64.decode(key)?);
            ws_trace!("cipher key {} bytes", decoded.len());
            self.cipher_key = Some(decoded);
        }
        let plain = decrypt_payload(
            self.cipher_key.as_deref().map(Vec::as_slice),
            encrypt,
            frame.raw_data(),
        )?;
        let auth: Value = serde_json::from_slice(&plain)?;
        let env = ErrorEnvelopeWireData::parse(&auth);
        if env.code_opt() != Some(0) {
            return Err(anyhow!(
                "ws auth rejected (error_code={:?}, message={})",
                env.code_opt(),
                error_text(env.message())
            ));
        }

        let auth_data = SocketFrameWireData::from_value(&auth)
            .data_value()
            .map(AuthDataWireData::from_value)
            .unwrap_or_default();
        let queues = auth_data.queues(self.config.force_voip_queue);
        ws_trace!("auth ok error_code=0 queues={}", queues.len());
        self.authed = true;

        let cursors = queue_store.cursors_for(&queues);
        let trace_on = super::trace_enabled();
        let mut sends = Vec::with_capacity(queues.len());
        for ((qcmd, qsub), (last_id, pre_ids)) in queues.into_iter().zip(cursors) {
            let id = self.next_req_id();
            let trace_label = trace_on
                .then(|| Cow::Owned(format!("-> pull {qcmd}_{qsub} {id} lastId={last_id}")));
            sends.push(WsSend {
                frame: encode_pull_frame(qcmd, qsub, true, &id, last_id, pre_ids),
                fatal_on_error: true,
                trace_label,
            });
        }

        Ok(WsFrameOutcome {
            event: Some(WsEvent {
                cmd,
                sub_cmd,
                version,
                payload: auth,
                ws_cursor_snapshot: None,
            }),
            emit_before_sends: true,
            sends,
        })
    }
}
