use anyhow::{bail, Result};
use serde_json::Value;

use super::types::{CodecEntry, ExtendData, RelayServerAddr};
use super::wire_data::CallSignalWireData;
use crate::registry::voice_call;
use crate::session::Session;
use crate::wire::{self, ErrorEnvelopeWireData};

pub fn build_request_call_params(
    callee_id: &str,
    call_type: u8,
    _extend_data: &ExtendData,
) -> Result<Value> {
    let type_request = match call_type {
        0 => 1,
        1 => 3,
        other => other,
    };
    Ok(wire::obj(&[
        ("calleeId", Value::String(callee_id.to_string())),
        ("callId", Value::from(next_client_call_id())),
        ("codec", Value::String("[]".to_string())),
        ("typeRequest", Value::from(type_request)),
    ]))
}

pub fn build_request_params(
    callee_id: &str,
    call_id: u32,
    sess_id: &str,
    extend_data: &ExtendData,
) -> Result<Value> {
    let first_relay = extend_data
        .server_addr
        .as_ref()
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("rtp").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let first_rtcp = extend_data
        .server_addr
        .as_ref()
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("rtcp").and_then(Value::as_str))
        .unwrap_or(first_relay.as_str())
        .to_string();
    let active_codecs = extend_data
        .audio_codec
        .clone()
        .unwrap_or_else(|| vec![CodecEntry::default()]);
    let codec_json = serde_json::to_string(&active_codecs)?;
    Ok(wire::obj(&[
        ("calleeId", Value::String(callee_id.to_string())),
        ("rtcpAddress", Value::String(first_rtcp)),
        ("rtpAddress", Value::String(first_relay)),
        ("codec", Value::String(codec_json)),
        ("session", Value::String(sess_id.to_string())),
        ("callId", Value::from(call_id)),
        ("extendData", Value::String(extend_data.to_json_string()?)),
        ("subCommand", Value::from(3)),
    ]))
}

pub fn build_ring_ring_params(caller_id: &str, call_id: u32, _sess_id: &str, status: i32) -> Value {
    wire::obj(&[
        ("callerId", Value::String(caller_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(status)),
    ])
}

/// `status = 0` accepts the call; non-zero rejects.
pub fn build_answer_params(
    caller_id: &str,
    call_id: u32,
    sess_id: &str,
    status: i32,
    extend_data: &ExtendData,
) -> Result<Value> {
    let (codec_json, first_relay, first_rtcp, ext_json) = if status == 0 {
        let rtp = extend_data
            .server_addr
            .as_ref()
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("rtp").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let rtcp = extend_data
            .server_addr
            .as_ref()
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("rtcp").and_then(Value::as_str))
            .unwrap_or(rtp.as_str())
            .to_string();
        let codecs = extend_data
            .audio_codec
            .clone()
            .unwrap_or_else(|| vec![CodecEntry::default()]);
        (
            serde_json::to_string(&codecs)?,
            rtp,
            rtcp,
            extend_data.to_json_string()?,
        )
    } else {
        (String::new(), String::new(), String::new(), String::new())
    };
    Ok(wire::obj(&[
        ("callerId", Value::String(caller_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(status)),
        ("codec", Value::String(codec_json)),
        ("rtcpAddress", Value::String(first_rtcp)),
        ("rtpAddress", Value::String(first_relay)),
        ("session_id", Value::String(sess_id.to_string())),
        ("extendData", Value::String(ext_json)),
        ("subCommand", Value::from(3)),
    ]))
}

pub fn build_answer_ack_params(callee_id: &str, call_id: u32, _sess_id: &str) -> Value {
    wire::obj(&[
        ("calleeId", Value::String(callee_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(0)),
    ])
}

pub fn build_cancel_params(callee_id: &str, call_id: u32, _sess_id: &str) -> Value {
    wire::obj(&[
        ("callerId", Value::String(callee_id.to_string())),
        ("callId", Value::from(call_id)),
        ("callType", Value::from(1)),
        ("status", Value::from(0)),
    ])
}

pub fn build_end_call_params(peer_id: &str, call_id: u32, _sess_id: &str, _reason: i32) -> Value {
    wire::obj(&[
        ("uidTo", Value::String(peer_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(3)),
    ])
}

pub fn build_hold_req_params(peer_id: &str, call_id: u32, _sess_id: &str) -> Value {
    wire::obj(&[
        ("toId", Value::String(peer_id.to_string())),
        ("calleeId", Value::String(peer_id.to_string())),
        ("callId", Value::from(call_id)),
    ])
}

pub fn build_hold_resp_params(peer_id: &str, call_id: u32, _sess_id: &str, status: i32) -> Value {
    wire::obj(&[
        ("toId", Value::String(peer_id.to_string())),
        ("calleeId", Value::String(peer_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(status)),
    ])
}

pub fn build_unhold_req_params(peer_id: &str, call_id: u32, _sess_id: &str) -> Value {
    wire::obj(&[
        ("toId", Value::String(peer_id.to_string())),
        ("calleeId", Value::String(peer_id.to_string())),
        ("callId", Value::from(call_id)),
    ])
}

pub fn build_unhold_resp_params(peer_id: &str, call_id: u32, _sess_id: &str, status: i32) -> Value {
    wire::obj(&[
        ("toId", Value::String(peer_id.to_string())),
        ("calleeId", Value::String(peer_id.to_string())),
        ("callId", Value::from(call_id)),
        ("status", Value::from(status)),
    ])
}

pub fn build_log_end_call_params(
    peer_id: &str,
    call_id: u32,
    _sess_id: &str,
    duration_secs: u64,
    status: i32,
) -> Value {
    wire::obj(&[
        ("call_id", Value::from(call_id)),
        ("partner_id", Value::String(peer_id.to_string())),
        ("status", Value::from(status)),
        ("logdata", Value::String(String::new())),
        ("duration", Value::from(duration_secs)),
        ("role", Value::from(0)),
    ])
}

pub fn build_conf_params(
    callee_id: &str,
    call_id: u32,
    is_on_cam: bool,
    is_on_mic: bool,
    data: Option<Value>,
) -> Value {
    wire::obj(&[
        ("calleeId", Value::String(callee_id.to_string())),
        ("callId", Value::from(call_id)),
        ("isOnCam", Value::from(u8::from(is_on_cam))),
        ("isOnMic", Value::from(u8::from(is_on_mic))),
        (
            "data",
            data.unwrap_or_else(|| Value::Object(Default::default())),
        ),
    ])
}

fn debug_json_shape(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(_) => "bool".to_string(),
        Value::Number(_) => "num".to_string(),
        Value::String(s) => format!("str(len={})", s.len()),
        Value::Array(a) => format!(
            "arr(len={},first={})",
            a.len(),
            a.first().map(debug_json_shape).unwrap_or_default()
        ),
        Value::Object(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, val)| format!("{k}:{}", debug_json_shape(val)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

pub(in crate::call) async fn get_voicecall(
    session: &Session,
    spec: crate::registry::CommandSpec,
    mut params: Value,
    with_imei: bool,
) -> Result<CallSignalWireData> {
    let _ = wire::require_login(session)?;
    if with_imei {
        if let Some(obj) = params.as_object_mut() {
            obj.entry("imei")
                .or_insert_with(|| Value::String(session.imei.clone()));
        }
    }
    let resp = session.api_get(spec, Some(&params)).await?;
    alolite_common::logger::call_debug(&format!(
        "[DEBUG-call] voicecall_resp cmd={} shape={}",
        spec.id,
        debug_json_shape(&resp)
    ));
    let env = ErrorEnvelopeWireData::parse(&resp);
    if env.code() != 0 {
        bail!(
            "voicecall {} failed: error_code={} ({})",
            spec.id,
            env.code(),
            env.message()
        );
    }
    Ok(CallSignalWireData::from_value(&resp))
}

pub async fn request_call(
    session: &Session,
    callee_id: &str,
    call_type: u8,
    extend_data: &ExtendData,
) -> Result<CallSignalWireData> {
    let params = build_request_call_params(callee_id, call_type, extend_data)?;
    let client_call_id = params.get("callId").and_then(Value::as_u64);
    let mut wire = get_voicecall(session, voice_call::REQUEST_CALL, params, true).await?;
    if wire.call_id_u32().is_none() {
        if let Some(cid) = client_call_id {
            wire.call_id = Some(Value::from(cid));
        }
    }
    Ok(wire)
}

pub async fn send_request(
    session: &Session,
    callee_id: &str,
    call_id: u32,
    sess_id: &str,
    extend_data: &ExtendData,
) -> Result<CallSignalWireData> {
    let params = build_request_params(callee_id, call_id, sess_id, extend_data)?;
    get_voicecall(session, voice_call::REQUEST, params, true).await
}

pub async fn send_ring_ring(
    session: &Session,
    caller_id: &str,
    call_id: u32,
    sess_id: &str,
    status: i32,
) -> Result<CallSignalWireData> {
    let params = build_ring_ring_params(caller_id, call_id, sess_id, status);
    get_voicecall(session, voice_call::RING_RING, params, true).await
}

/// `status = 0` accepts the call; non-zero rejects.
pub async fn answer_call(
    session: &Session,
    caller_id: &str,
    call_id: u32,
    sess_id: &str,
    status: i32,
    extend_data: &ExtendData,
) -> Result<CallSignalWireData> {
    let params = build_answer_params(caller_id, call_id, sess_id, status, extend_data)?;
    get_voicecall(session, voice_call::ANSWER, params, false).await
}

pub async fn send_answer_ack(
    session: &Session,
    callee_id: &str,
    call_id: u32,
    sess_id: &str,
) -> Result<CallSignalWireData> {
    let params = build_answer_ack_params(callee_id, call_id, sess_id);
    get_voicecall(session, voice_call::ANSWER_ACK, params, true).await
}

pub async fn cancel_call(
    session: &Session,
    callee_id: &str,
    call_id: u32,
    sess_id: &str,
) -> Result<CallSignalWireData> {
    let params = build_cancel_params(callee_id, call_id, sess_id);
    get_voicecall(session, voice_call::CANCEL, params, true).await
}

pub async fn end_call(
    session: &Session,
    peer_id: &str,
    call_id: u32,
    sess_id: &str,
    reason: i32,
) -> Result<CallSignalWireData> {
    let params = build_end_call_params(peer_id, call_id, sess_id, reason);
    get_voicecall(session, voice_call::END_CALL, params, true).await
}

pub async fn hold_request(
    session: &Session,
    peer_id: &str,
    call_id: u32,
    sess_id: &str,
) -> Result<CallSignalWireData> {
    let params = build_hold_req_params(peer_id, call_id, sess_id);
    get_voicecall(session, voice_call::HOLD_REQ, params, true).await
}

pub async fn hold_response(
    session: &Session,
    peer_id: &str,
    call_id: u32,
    sess_id: &str,
    status: i32,
) -> Result<CallSignalWireData> {
    let params = build_hold_resp_params(peer_id, call_id, sess_id, status);
    get_voicecall(session, voice_call::HOLD_RESP, params, true).await
}

pub async fn unhold_request(
    session: &Session,
    peer_id: &str,
    call_id: u32,
    sess_id: &str,
) -> Result<CallSignalWireData> {
    let params = build_unhold_req_params(peer_id, call_id, sess_id);
    get_voicecall(session, voice_call::UNHOLD_REQ, params, true).await
}

pub async fn unhold_response(
    session: &Session,
    peer_id: &str,
    call_id: u32,
    sess_id: &str,
    status: i32,
) -> Result<CallSignalWireData> {
    let params = build_unhold_resp_params(peer_id, call_id, sess_id, status);
    get_voicecall(session, voice_call::UNHOLD_RESP, params, true).await
}

pub async fn log_end_call(
    session: &Session,
    peer_id: &str,
    call_id: u32,
    sess_id: &str,
    duration_secs: u64,
    status: i32,
) -> Result<CallSignalWireData> {
    let params = build_log_end_call_params(peer_id, call_id, sess_id, duration_secs, status);
    get_voicecall(session, voice_call::LOG_END_CALL, params, true).await
}

pub async fn send_conf(
    session: &Session,
    callee_id: &str,
    call_id: u32,
    is_on_cam: bool,
    is_on_mic: bool,
    data: Option<Value>,
) -> Result<CallSignalWireData> {
    let params = build_conf_params(callee_id, call_id, is_on_cam, is_on_mic, data);
    get_voicecall(session, voice_call::CONF, params, false).await
}

pub fn build_signal_relay_and_p2p_fields(
    selected_relay: Option<&RelayServerAddr>,
    relays: &[RelayServerAddr],
    public_p2p_addr: Option<&str>,
) -> (Option<Value>, Option<Value>) {
    let mut ordered: Vec<&RelayServerAddr> = Vec::with_capacity(relays.len() + 1);
    if let Some(sel) = selected_relay {
        ordered.push(sel);
    }
    for r in relays {
        if !ordered
            .iter()
            .any(|existing| existing.ip == r.ip && existing.port == r.port)
        {
            ordered.push(r);
        }
    }
    let server_addr = if ordered.is_empty() {
        None
    } else {
        Some(Value::Array(
            ordered
                .into_iter()
                .map(|r| {
                    serde_json::json!({
                        "rtp": r.rtp_host_port(),
                        "rtcp": r.rtcp_host_port(),
                        "rtpIPv6": r.rtp_ipv6.as_deref().unwrap_or(""),
                        "rtcpIPv6": r.rtcp_ipv6.as_deref().unwrap_or(""),
                        "tpType": 0,
                    })
                })
                .collect(),
        ))
    };
    let extra_info = public_p2p_addr
        .filter(|s| !s.is_empty())
        .map(|addr| serde_json::json!({ "p2pAddr": addr }));
    (server_addr, extra_info)
}

fn next_client_call_id() -> u32 {
    let ms = alolite_common::clock::now_ms();
    ((ms % 1_800_000_000) + 100_000_000) as u32
}
