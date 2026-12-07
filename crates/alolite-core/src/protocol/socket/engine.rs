use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex as StdMutex;
use std::time::Duration;
use zeroize::Zeroizing;

use super::codec::{decode_frame, decrypt_payload, encode_frame};
use super::ws_trace;
use crate::protocol::messaging::polling::state::QueueStatusEntryWireData;
use crate::protocol::messaging::polling::QueueCursor;
use crate::protocol::registry::ws;
use crate::protocol::wire::{error_text, field_str, ErrorEnvelopeWireData, WireData};
use crate::session::truncate;

const DEFAULT_PING_SECS: u64 = 15;
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 15;
const DEFAULT_SEND_TIMEOUT_SECS: u64 = 10;
const DEFAULT_INITIAL_BACKOFF_SECS: u64 = 2;
const DEFAULT_MAX_BACKOFF_SECS: u64 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsConfig {
    pub ws_url_override: Option<String>,
    pub force_voip_queue: bool,
    pub trace_env: bool,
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
            trace_env: false,
            ping_interval: Duration::from_secs(DEFAULT_PING_SECS),
            connect_timeout: Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS),
            send_timeout: Duration::from_secs(DEFAULT_SEND_TIMEOUT_SECS),
            initial_backoff: Duration::from_secs(DEFAULT_INITIAL_BACKOFF_SECS),
            max_backoff: Duration::from_secs(DEFAULT_MAX_BACKOFF_SECS),
        }
    }
}

impl WsConfig {
    /// Captures process environment overrides (`ZCALL_WS`, `ZCALL_WS_FORCE_VOIP`, `ZCALL_WS_TRACE`) once.
    pub fn from_env() -> Self {
        Self {
            ws_url_override: std::env::var("ZCALL_WS").ok().filter(|s| !s.is_empty()),
            force_voip_queue: std::env::var("ZCALL_WS_FORCE_VOIP").ok().as_deref() == Some("1"),
            trace_env: std::env::var("ZCALL_WS_TRACE").ok().as_deref() == Some("1"),
            ..Self::default()
        }
    }
}

/// Persisted per-queue offline pull cursors keyed by `"{cmd}_{sub_cmd}"`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct WsQueueState {
    #[serde(default)]
    pub queues: BTreeMap<String, QueueCursor>,
}

impl WsQueueState {
    /// Returns `(lastId, preIds)` for a pull frame, defaulting to `(1, [])` when `last_id <= 1`.
    pub fn cursor_for(&self, cmd: u16, sub_cmd: u8) -> (Value, Value) {
        let qkey = format!("{cmd}_{sub_cmd}");
        if let Some(entry) = self.queues.get(&qkey) {
            if entry.last_id.parse::<u128>().unwrap_or(0) > 1 {
                return (Value::String(entry.last_id.clone()), json!(entry.ids));
            }
        }
        (json!(1), json!([]))
    }

    fn advance_queue(
        &mut self,
        qkey: &str,
        new_last_id: Option<&str>,
        new_ids: Option<&[Value]>,
    ) -> bool {
        let entry = self
            .queues
            .entry(qkey.to_string())
            .or_insert_with(|| QueueCursor {
                last_id: "1".into(),
                ids: Vec::new(),
            });
        let mut changed = false;

        if let Some(lid) = new_last_id {
            let new_num = lid.parse::<u128>().unwrap_or(0);
            let cur_num = entry.last_id.parse::<u128>().unwrap_or(0);
            if new_num > 1 && new_num > cur_num {
                entry.last_id = lid.to_string();
                changed = true;
            }
        }

        if let Some(ids_arr) = new_ids {
            if !ids_arr.is_empty() {
                let max_lid = if entry.last_id.parse::<u128>().unwrap_or(0) > 1 {
                    entry.last_id.parse::<u128>().unwrap_or(u128::MAX)
                } else {
                    u128::MAX
                };
                let mut parsed: Vec<String> = ids_arr
                    .iter()
                    .filter_map(|v| match v {
                        Value::String(s) if !s.is_empty() => Some(s.clone()),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                    .filter(|s| s.parse::<u128>().map(|n| n <= max_lid).unwrap_or(true))
                    .collect();
                if !parsed.is_empty() {
                    parsed.sort_by_key(|s| std::cmp::Reverse(s.parse::<u128>().unwrap_or(0)));
                    parsed.dedup();
                    parsed.truncate(10);
                    parsed.reverse();
                    if entry.ids != parsed {
                        entry.ids = parsed;
                        changed = true;
                    }
                }
            }
        }

        changed
    }

    pub fn update_from_payload(&mut self, cmd: u16, sub_cmd: u8, payload: &Value) -> bool {
        let data_node = unwrap_object_data(payload);
        let wire = PullPayloadDataWireData::from_value(data_node);
        let qkey_self = format!("{cmd}_{sub_cmd}");

        if let Some(reset_id) = wire.reset_last_action_id() {
            if reset_id.parse::<u128>().unwrap_or(0) > 1 {
                let entry = self.queues.entry(qkey_self).or_insert_with(|| QueueCursor {
                    last_id: "1".into(),
                    ids: Vec::new(),
                });
                if entry.last_id != reset_id || !entry.ids.is_empty() {
                    entry.last_id = reset_id;
                    entry.ids.clear();
                    return true;
                }
                return false;
            }
        }

        let mut changed = false;
        if let Some(qs) = wire.queue_status_map() {
            for (qkey, qval) in qs {
                let entry = QueueStatusEntryWireData::from_value(qval);
                let lid = entry.last_id();
                let ids = entry.ids();
                if self.advance_queue(qkey, lid.as_deref(), Some(ids)) {
                    changed = true;
                }
            }
        }

        let is_pull_queue = !matches!(
            cmd,
            ws::AUTHEN | ws::PING | ws::PING_ACTIVE | ws::PUSH_MSG_1_1 | ws::PUSH_MSG_GROUP
        );
        if is_pull_queue {
            if let Some(lai) = wire.last_action_id_str() {
                if self.advance_queue(&qkey_self, Some(&lai), None) {
                    changed = true;
                }
            }
        }

        changed
    }
}

#[derive(Debug, Clone)]
pub struct WsEvent {
    pub cmd: u16,
    pub sub_cmd: u8,
    pub version: u8,
    /// Decrypted body when possible, otherwise the raw envelope.
    pub payload: Value,
    pub ws_cursor_snapshot: Option<WsQueueState>,
}

impl WsEvent {
    pub fn is_voip_ish(&self) -> bool {
        matches!(
            self.cmd,
            ws::CTRL_PUSH_CTRL | ws::CTRL_ACTION | ws::CTRL_PULL_CTRL | ws::CTRL_PULL_VOIP
        )
    }

    pub fn is_chat_ish(&self) -> bool {
        matches!(
            self.cmd,
            ws::PUSH_MSG_1_1
                | ws::PUSH_MSG_GROUP
                | ws::PULL_MSG_1_1
                | ws::PULL_MSG_GROUP
                | ws::PULL_MSG_LEGACY_513
                | ws::E2EE_RECEIVE_GROUP_OFFLINE
                | ws::E2EE_VERIFY_MSG_515
                | ws::E2EE_SESSION_OFFLINE_WEB
                | ws::E2EE_OFFLINE_ACK_ONE_ONE
                | ws::PUSH_MISS_MSG
                | ws::GET_MSG
                | ws::CLEAR_UNREADS_1_1
                | ws::CLEAR_UNREADS_GROUP
        )
    }

    pub fn is_reaction_push(&self) -> bool {
        matches!(self.cmd, ws::CTRL_PUSH_REACT | ws::CTRL_PUSH_CLEAR_REACT)
    }

    pub fn is_reaction_event(&self) -> bool {
        matches!(
            self.cmd,
            ws::CTRL_PUSH_REACT
                | ws::CTRL_PUSH_CLEAR_REACT
                | ws::CTRL_PULL_REACT
                | ws::CTRL_PULL_REACT_BIG_GR
        )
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

pub(super) trait QueueCursorStore {
    fn cursors_for(&self, queues: &[(u16, u8)]) -> Vec<(Value, Value)>;
    fn update_from_payload(&self, cmd: u16, sub_cmd: u8, payload: &Value) -> Option<WsQueueState>;
}

impl QueueCursorStore for StdMutex<WsQueueState> {
    fn cursors_for(&self, queues: &[(u16, u8)]) -> Vec<(Value, Value)> {
        let st = self.lock().unwrap_or_else(|e| e.into_inner());
        queues
            .iter()
            .map(|&(cmd, sub_cmd)| st.cursor_for(cmd, sub_cmd))
            .collect()
    }

    fn update_from_payload(&self, cmd: u16, sub_cmd: u8, payload: &Value) -> Option<WsQueueState> {
        let mut st = self.lock().unwrap_or_else(|e| e.into_inner());
        st.update_from_payload(cmd, sub_cmd, payload)
            .then(|| st.clone())
    }
}

// Preserves outer queueStatus/lastActionId when an inner `data.data` field is a string or array.
fn unwrap_object_data(payload: &Value) -> &Value {
    let mut node = payload.get("data").unwrap_or(payload);
    if let Some(inner) = node.get("data").filter(|v| v.is_object()) {
        node = inner;
    }
    node
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct QueueEntryWireData {
    #[serde(rename = "cmd")]
    cmd: Option<Value>,
    #[serde(rename = "subCmd")]
    sub_cmd: Option<Value>,
}

impl QueueEntryWireData {
    fn pair(&self) -> Option<(u16, u8)> {
        let cmd = self.cmd.as_ref().and_then(Value::as_u64)?;
        let sub = self.sub_cmd.as_ref().and_then(Value::as_u64).unwrap_or(0);
        Some((cmd as u16, sub as u8))
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct SocketFrameWireData {
    #[serde(rename = "encrypt")]
    encrypt: Option<Value>,
    #[serde(rename = "error_code")]
    error_code: Option<Value>,
    #[serde(rename = "key")]
    key: Option<Value>,
    #[serde(rename = "data")]
    data: Option<Value>,
}

impl fmt::Debug for SocketFrameWireData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SocketFrameWireData")
            .field("encrypt", &self.encrypt)
            .field("error_code", &self.error_code)
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .field("data_present", &self.data.is_some())
            .finish()
    }
}

impl SocketFrameWireData {
    fn encrypt(&self) -> u8 {
        self.encrypt.as_ref().and_then(Value::as_u64).unwrap_or(0) as u8
    }

    fn error_code(&self) -> Option<i64> {
        self.error_code.as_ref().and_then(Value::as_i64)
    }

    fn cipher_key(&self) -> Option<&str> {
        self.key
            .as_ref()
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty())
    }

    fn raw_data(&self) -> &str {
        self.raw_data_opt().unwrap_or_default()
    }

    fn raw_data_opt(&self) -> Option<&str> {
        self.data.as_ref().and_then(Value::as_str)
    }

    fn data_value(&self) -> Option<&Value> {
        self.data.as_ref().filter(|v| !v.is_string())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct AuthDataWireData {
    #[serde(rename = "ctrl_qCmds")]
    ctrl_q_cmds: Option<Value>,
    #[serde(rename = "qCmds")]
    q_cmds: Option<Value>,
}

impl AuthDataWireData {
    // Pulling a queue not owned by this shard (e.g. `604_0`) closes the socket with `3002 NOT_FOUND_WORKER`,
    // so only pull server-listed queues unless `force_voip_queue` asks for `604_0`.
    fn queues(&self, force_voip_queue: bool) -> Vec<(u16, u8)> {
        let mut out: Vec<(u16, u8)> = Vec::new();
        for field in [&self.ctrl_q_cmds, &self.q_cmds] {
            if let Some(arr) = field.as_ref().and_then(Value::as_array) {
                for item in arr {
                    if let Some(pair) = QueueEntryWireData::from_value(item).pair() {
                        if !out.contains(&pair) {
                            out.push(pair);
                        }
                    }
                }
            }
        }
        if force_voip_queue && !out.iter().any(|(c, _)| *c == ws::CTRL_PULL_VOIP) {
            out.push((ws::CTRL_PULL_VOIP, 0));
        }
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct HasMsgDataWireData {
    #[serde(rename = "queueId")]
    queue_id: Option<Value>,
    #[serde(rename = "ids")]
    ids: Option<Value>,
}

impl HasMsgDataWireData {
    fn into_parts(self) -> Option<(Value, Value)> {
        Some((self.queue_id?, self.ids?))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PullPayloadDataWireData {
    #[serde(rename = "more")]
    more: Option<Value>,
    #[serde(rename = "lastActionId")]
    last_action_id: Option<Value>,
    #[serde(rename = "resetLastActionId")]
    reset_last_action_id: Option<Value>,
    #[serde(rename = "queueStatus")]
    queue_status: Option<Value>,
}

impl PullPayloadDataWireData {
    fn has_more(&self) -> bool {
        self.more.as_ref().and_then(Value::as_i64) == Some(1)
    }

    fn reset_last_action_id(&self) -> Option<String> {
        field_str(self.reset_last_action_id.as_ref())
    }

    fn last_action_id_str(&self) -> Option<String> {
        field_str(self.last_action_id.as_ref())
    }

    fn queue_status_map(&self) -> Option<&serde_json::Map<String, Value>> {
        self.queue_status.as_ref().and_then(Value::as_object)
    }

    fn next_pull_cursor(&self, qkey: &str) -> (Value, Value) {
        let queue_entry = self.queue_status_map().and_then(|qs| qs.get(qkey));
        let last_id = self
            .last_action_id
            .as_ref()
            .or_else(|| queue_entry.and_then(|e| e.get("lastId")))
            .cloned()
            .unwrap_or_else(|| json!(1));
        let pre_ids = queue_entry
            .and_then(|e| e.get("ids"))
            .cloned()
            .unwrap_or_else(|| json!([]));
        (last_id, pre_ids)
    }
}

fn encode_pull_frame(
    cmd: u16,
    sub_cmd: u8,
    first: bool,
    req_id: &str,
    last_id: Value,
    pre_ids: Value,
) -> Vec<u8> {
    let data = json!({
        "first": first,
        "reqId": req_id,
        "lastId": last_id,
        "preIds": pre_ids,
    });
    encode_frame(cmd, sub_cmd, 1, Some(&data))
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
            ws_trace!(self.config.trace_env, "drop outbound ws frame before auth");
            None
        }
    }

    pub(super) fn on_binary_frame(
        &mut self,
        buf: &[u8],
        queue_store: &impl QueueCursorStore,
    ) -> Result<WsFrameOutcome> {
        let Some((version, cmd, sub_cmd, envelope)) = decode_frame(buf) else {
            ws_trace!(self.config.trace_env, "<- undecodable {} bytes", buf.len());
            return Ok(WsFrameOutcome::empty());
        };

        let frame = SocketFrameWireData::from_value(&envelope);
        let encrypt = frame.encrypt();
        let err = frame.error_code();
        if cmd == ws::AUTHEN {
            ws_trace!(
                self.config.trace_env,
                "<- v{version} cmd={cmd} sub={sub_cmd} enc={encrypt} err={err:?} <auth-redacted>"
            );
            return self.handle_authen(version, cmd, sub_cmd, &frame, encrypt, queue_store);
        }

        ws_trace!(
            self.config.trace_env,
            "<- v{version} cmd={cmd} sub={sub_cmd} enc={encrypt} err={err:?} {}",
            truncate(&envelope.to_string(), 200)
        );

        let payload = if encrypt == 0 {
            envelope
        } else {
            match frame.raw_data_opt() {
                Some(d) => decrypt_payload(
                    self.cipher_key.as_deref().map(Vec::as_slice),
                    encrypt,
                    d,
                    self.config.trace_env,
                )
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .unwrap_or(envelope),
                None => envelope,
            }
        };

        let payload_frame = SocketFrameWireData::from_value(&payload);
        let payload_data = payload_frame.data_value();
        let mut sends = Vec::new();
        let trace_on = super::trace_enabled(self.config.trace_env);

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
            ws_trace!(self.config.trace_env, "cipher key {} bytes", decoded.len());
            self.cipher_key = Some(decoded);
        }
        let plain = decrypt_payload(
            self.cipher_key.as_deref().map(Vec::as_slice),
            encrypt,
            frame.raw_data(),
            self.config.trace_env,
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
        ws_trace!(
            self.config.trace_env,
            "auth ok error_code=0 queues={}",
            queues.len()
        );
        self.authed = true;

        let cursors = queue_store.cursors_for(&queues);
        let trace_on = super::trace_enabled(self.config.trace_env);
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

#[cfg(test)]
mod tests {
    use super::super::codec::encrypt_gcm_test_blob;
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn make_encrypted_frame(
        cmd: u16,
        sub_cmd: u8,
        key: &[u8],
        encrypt: u8,
        inner_json: &Value,
        include_key_in_envelope: bool,
    ) -> Vec<u8> {
        let plain = serde_json::to_vec(inner_json).unwrap();
        let bytes = if encrypt == 2 {
            let mut gz = GzEncoder::new(Vec::new(), Compression::default());
            gz.write_all(&plain).unwrap();
            gz.finish().unwrap()
        } else {
            plain
        };
        let cipher_b64 = encrypt_gcm_test_blob(key, [0x01; 16], [0x02; 16], &bytes);
        let mut env = json!({
            "encrypt": encrypt,
            "error_code": 0,
            "data": cipher_b64,
        });
        if include_key_in_envelope {
            env["key"] = Value::String(B64.encode(key));
        }
        encode_frame(cmd, sub_cmd, 1, Some(&env))
    }

    #[test]
    fn auth_queues_follow_server_lists_and_force_voip_flag_when_configured() {
        let auth = AuthDataWireData::from_value(&json!({
            "ctrl_qCmds": [
                { "cmd": 610, "subCmd": 1 },
                { "cmd": 610, "subCmd": 1 },
                { "cmd": 603, "subCmd": 1 }
            ],
            "qCmds": [{ "cmd": 511, "subCmd": 1 }]
        }));
        assert_eq!(auth.queues(false), vec![(610, 1), (603, 1), (511, 1)]);
        assert_eq!(
            auth.queues(true),
            vec![(610, 1), (603, 1), (511, 1), (ws::CTRL_PULL_VOIP, 0)]
        );

        let empty = AuthDataWireData::from_value(&json!({}));
        assert!(empty.queues(false).is_empty());
        assert_eq!(empty.queues(true), vec![(ws::CTRL_PULL_VOIP, 0)]);
    }

    #[test]
    fn ws_queue_state_tracks_monotonic_cursors_and_caps_ids() {
        let mut st = WsQueueState::default();
        assert_eq!(st.cursor_for(510, 1), (json!(1), json!([])));

        let pull_510 = json!({
            "error_code": 0,
            "data": {
                "lastActionId": "8399086511016",
                "queueStatus": {
                    "510_1": {
                        "lastId": "8399086511016",
                        "ids": ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"]
                    }
                }
            }
        });
        assert!(st.update_from_payload(510, 1, &pull_510));
        assert!(!st.update_from_payload(510, 1, &pull_510));
        let (lid, pids) = st.cursor_for(510, 1);
        assert_eq!(lid, json!("8399086511016"));
        assert_eq!(
            pids,
            json!(["3", "4", "5", "6", "7", "8", "9", "10", "11", "12"])
        );

        let sentinel = json!({
            "error_code": 0,
            "data": {
                "lastActionId": "1",
                "queueStatus": { "510_1": { "lastId": "1", "ids": [] } }
            }
        });
        assert!(!st.update_from_payload(510, 1, &sentinel));
        assert_eq!(st.cursor_for(510, 1).0, json!("8399086511016"));

        let push_501 = json!({
            "error_code": 0,
            "data": {
                "lastActionId": "9999999999999",
                "queueStatus": {
                    "510_0": { "lastId": "8399086511999", "ids": ["8399086511999"] },
                    "510_1": { "lastId": "8399086511999", "ids": ["8399086511999"] }
                }
            }
        });
        assert!(st.update_from_payload(501, 0, &push_501));
        assert_eq!(st.cursor_for(510, 1).0, json!("8399086511999"));
        assert!(!st.queues.contains_key("501_0"));

        let frame = encode_pull_frame(
            510,
            1,
            true,
            "req_0",
            json!("8399086511999"),
            json!(["8399086511999"]),
        );
        let (_, cmd, sub, decoded) = decode_frame(&frame).unwrap();
        assert_eq!((cmd, sub), (510, 1));
        assert_eq!(decoded["first"], json!(true));
        assert_eq!(decoded["lastId"], json!("8399086511999"));
        assert_eq!(decoded["preIds"], json!(["8399086511999"]));
    }

    #[test]
    fn authen_installs_cipher_key_and_fans_out_pull_frames_when_ok() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());
        {
            let mut st = store.lock().unwrap();
            st.queues.insert(
                "510_1".into(),
                QueueCursor {
                    last_id: "9001".into(),
                    ids: vec!["9000".into(), "9001".into()],
                },
            );
        }

        let key = [0x5Au8; 32];
        let auth_body = json!({
            "error_code": 0,
            "data": {
                "ctrl_qCmds": [{ "cmd": 603, "subCmd": 1 }],
                "qCmds": [{ "cmd": 510, "subCmd": 1 }]
            }
        });
        let raw = make_encrypted_frame(ws::AUTHEN, 1, &key, 2, &auth_body, true);
        let outcome = engine.on_binary_frame(&raw, &store).unwrap();

        assert!(engine.is_authed());
        assert!(outcome.emit_before_sends);
        assert_eq!(outcome.event.as_ref().unwrap().cmd, ws::AUTHEN);
        assert_eq!(outcome.sends.len(), 2);
        assert!(outcome.sends.iter().all(|s| s.fatal_on_error));

        let (_, c0, s0, b0) = decode_frame(&outcome.sends[0].frame).unwrap();
        assert_eq!((c0, s0), (603, 1));
        assert_eq!(b0["reqId"], json!("req_0"));
        assert_eq!(b0["first"], json!(true));
        assert_eq!(b0["lastId"], json!(1));

        let (_, c1, s1, b1) = decode_frame(&outcome.sends[1].frame).unwrap();
        assert_eq!((c1, s1), (510, 1));
        assert_eq!(b1["reqId"], json!("req_1"));
        assert_eq!(b1["first"], json!(true));
        assert_eq!(b1["lastId"], json!("9001"));
        assert_eq!(b1["preIds"], json!(["9000", "9001"]));

        let dbg_str = format!("{engine:?}");
        assert!(dbg_str.contains("<redacted>"));
        assert!(!dbg_str.contains("90, 90, 90"));
    }

    #[test]
    fn authen_fails_closed_without_leaking_body_when_error_or_missing_code() {
        let store = StdMutex::new(WsQueueState::default());

        for body in [
            json!({ "error_code": 600, "error_message": "expired", "secret_token": "DO_NOT_LEAK" }),
            json!({ "secret_token": "DO_NOT_LEAK" }),
        ] {
            let mut engine = WsProtocolEngine::new(WsConfig::default());
            let env = json!({ "encrypt": 0, "data": body.to_string() });
            let raw = encode_frame(ws::AUTHEN, 1, 1, Some(&env));
            let err = engine
                .on_binary_frame(&raw, &store)
                .unwrap_err()
                .to_string();
            assert!(!engine.is_authed());
            assert!(!err.contains("DO_NOT_LEAK"), "leaked raw auth body: {err}");
        }
    }

    #[test]
    fn ping_and_outbound_frames_are_suppressed_before_authen() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());

        assert!(engine.on_ping_tick(12345).is_none());
        assert!(engine.on_outbound_frame(vec![1, 2, 3, 4]).is_none());

        let auth_env = json!({
            "encrypt": 0,
            "data": json!({ "error_code": 0, "data": {} }).to_string()
        });
        let raw = encode_frame(ws::AUTHEN, 1, 1, Some(&auth_env));
        engine.on_binary_frame(&raw, &store).unwrap();

        let ping = engine.on_ping_tick(12345).expect("ping after auth");
        let (_, cmd, sub, body) = decode_frame(&ping).unwrap();
        assert_eq!((cmd, sub), (ws::PING, ws::SUB_KEEP_CONNECTION));
        assert_eq!(body["eventId"], json!(12345));
        assert_eq!(
            engine.on_outbound_frame(vec![1, 2, 3, 4]),
            Some(vec![1, 2, 3, 4])
        );
    }

    #[test]
    fn has_msg_emits_nonfatal_get_msg_followup_before_event() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());

        let frame = encode_frame(
            ws::HAS_MSG,
            0,
            1,
            Some(&json!({
                "encrypt": 0,
                "data": { "queueId": "q-1", "ids": ["m1", "m2"] }
            })),
        );
        let outcome = engine.on_binary_frame(&frame, &store).unwrap();
        assert!(!outcome.emit_before_sends);
        assert_eq!(outcome.event.as_ref().unwrap().cmd, ws::HAS_MSG);
        assert_eq!(outcome.sends.len(), 1);
        assert!(!outcome.sends[0].fatal_on_error);

        let (_, cmd, sub, body) = decode_frame(&outcome.sends[0].frame).unwrap();
        assert_eq!((cmd, sub), (ws::GET_MSG, 0));
        assert_eq!(body["queueId"], json!("q-1"));
        assert_eq!(body["ids"], json!(["m1", "m2"]));
        assert_eq!(body["lastId"], json!("1"));
        assert_eq!(body["reqId"], json!("req_0"));
    }

    #[test]
    fn has_msg_skips_get_msg_when_fields_missing() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());

        let frame = encode_frame(
            ws::HAS_MSG,
            0,
            1,
            Some(&json!({ "encrypt": 0, "data": { "queueId": "q-1" } })),
        );
        let outcome = engine.on_binary_frame(&frame, &store).unwrap();
        assert!(outcome.sends.is_empty());
        assert_eq!(outcome.event.as_ref().unwrap().cmd, ws::HAS_MSG);
    }

    #[test]
    fn pull_response_with_more_one_emits_next_page_using_queue_status_fallback() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());

        let frame = encode_frame(
            ws::PULL_MSG_1_1,
            1,
            1,
            Some(&json!({
                "encrypt": 0,
                "data": {
                    "more": 1,
                    "queueStatus": {
                        "510_1": {
                            "lastId": "777",
                            "ids": ["775", "776", "777"]
                        }
                    }
                }
            })),
        );
        let outcome = engine.on_binary_frame(&frame, &store).unwrap();
        assert!(!outcome.emit_before_sends);
        assert_eq!(outcome.sends.len(), 1);
        assert!(!outcome.sends[0].fatal_on_error);

        let (_, cmd, sub, body) = decode_frame(&outcome.sends[0].frame).unwrap();
        assert_eq!((cmd, sub), (ws::PULL_MSG_1_1, 1));
        assert_eq!(body["first"], json!(false));
        assert_eq!(body["lastId"], json!("777"));
        assert_eq!(body["preIds"], json!(["775", "776", "777"]));

        let snap = outcome.event.unwrap().ws_cursor_snapshot.unwrap();
        assert_eq!(snap.cursor_for(510, 1).0, json!("777"));
    }

    #[test]
    fn encrypted_push_frame_decrypts_with_installed_key_and_falls_back_on_corrupt_data() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());
        let key = [0xABu8; 32];

        let auth_raw = make_encrypted_frame(
            ws::AUTHEN,
            1,
            &key,
            2,
            &json!({ "error_code": 0, "data": {} }),
            true,
        );
        engine.on_binary_frame(&auth_raw, &store).unwrap();

        let push_raw = make_encrypted_frame(
            ws::PUSH_MSG_1_1,
            0,
            &key,
            3,
            &json!({ "error_code": 0, "data": { "msgs": [{ "msgId": "m-42" }] } }),
            false,
        );
        let ok_outcome = engine.on_binary_frame(&push_raw, &store).unwrap();
        assert_eq!(
            ok_outcome.event.unwrap().payload["data"]["msgs"][0]["msgId"],
            json!("m-42")
        );

        let corrupt = encode_frame(
            ws::PUSH_MSG_1_1,
            0,
            1,
            Some(&json!({ "encrypt": 2, "data": "not-valid-base64!!!" })),
        );
        let fb_outcome = engine.on_binary_frame(&corrupt, &store).unwrap();
        assert_eq!(fb_outcome.event.unwrap().payload["encrypt"], json!(2));
    }

    #[test]
    fn undecodable_binary_frame_is_skipped_without_error() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());

        let outcome = engine.on_binary_frame(&[1, 2], &store).unwrap();
        assert!(outcome.event.is_none());
        assert!(outcome.sends.is_empty());
    }

    #[test]
    fn queue_state_reset_last_action_id_clears_pre_ids_and_emits_snapshot() {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let store = StdMutex::new(WsQueueState::default());
        {
            let mut st = store.lock().unwrap();
            st.queues.insert(
                "510_1".into(),
                QueueCursor {
                    last_id: "500".into(),
                    ids: vec!["499".into(), "500".into()],
                },
            );
        }

        let frame = encode_frame(
            ws::PULL_MSG_1_1,
            1,
            1,
            Some(&json!({
                "encrypt": 0,
                "data": { "resetLastActionId": "800" }
            })),
        );
        let outcome = engine.on_binary_frame(&frame, &store).unwrap();
        let snap = outcome.event.unwrap().ws_cursor_snapshot.unwrap();
        assert_eq!(snap.cursor_for(510, 1), (json!("800"), json!([])));
    }

    #[test]
    fn build_ws_url_inserts_root_slash_and_honors_override_and_rotation() {
        let engine = WsProtocolEngine::new(WsConfig::default());
        let domains = vec![
            "wss://ws1.example.test".to_string(),
            "wss://ws2.example.test/ws?foo=bar".to_string(),
        ];
        assert_eq!(
            engine.build_ws_url(&domains, "zpw_ver=694&zpw_type=30", 0, 100),
            "wss://ws1.example.test/?zpw_ver=694&zpw_type=30&t=100"
        );
        assert_eq!(
            engine.build_ws_url(&domains, "zpw_ver=694&zpw_type=30", 1, 200),
            "wss://ws2.example.test/ws?foo=bar&zpw_ver=694&zpw_type=30&t=200"
        );

        let override_engine = WsProtocolEngine::new(WsConfig {
            ws_url_override: Some("wss://override.example.test".into()),
            ..WsConfig::default()
        });
        assert_eq!(
            override_engine.build_ws_url(&domains, "zpw_ver=694", 1, 300),
            "wss://override.example.test/?zpw_ver=694&t=300"
        );
    }
}
