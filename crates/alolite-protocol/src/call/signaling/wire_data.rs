use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::types::{CallSignalCode, ExtendData, RelayServerAddr, SrtpKeyMaterial};
use crate::wire;

/// Normalized VoIP signaling event (`401..416` / `/api/voicecall/*`); redacts `rtp_ip`, `servers`, and `srtp_key` in [`fmt::Debug`] (`INV-8`).
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CallSignalWireData {
    pub cmd: Option<Value>,
    pub act: Option<Value>,
    #[serde(rename = "callId", alias = "call_id", alias = "id")]
    pub call_id: Option<Value>,
    #[serde(rename = "sessId", alias = "sess_id", alias = "session")]
    pub sess_id: Option<Value>,
    #[serde(rename = "callerId", alias = "uid", alias = "fromUid")]
    pub caller_id: Option<Value>,
    #[serde(rename = "calleeId", alias = "toUid")]
    pub callee_id: Option<Value>,
    #[serde(rename = "uidN")]
    pub uid_n: Option<Value>,
    #[serde(rename = "fromId", alias = "uidFrom")]
    pub from_media_id: Option<Value>,
    #[serde(rename = "toId", alias = "uidTo")]
    pub to_media_id: Option<Value>,
    pub status: Option<Value>,
    #[serde(rename = "isVideo", alias = "callType")]
    pub is_video: Option<Value>,
    #[serde(rename = "extendData")]
    pub extend_data: Option<Value>,
    #[serde(
        rename = "rtpIP",
        alias = "rtpIp",
        alias = "rtpAddress",
        alias = "rtpSerIp"
    )]
    pub rtp_ip: Option<Value>,
    #[serde(rename = "rtcpIP", alias = "rtcpIp", alias = "rtcpAddress")]
    pub rtcp_ip: Option<Value>,
    pub servers: Option<Value>,
    #[serde(rename = "zrtc_config")]
    pub zrtc_config: Option<Value>,
    #[serde(rename = "srtpKey", alias = "key", alias = "srtp")]
    pub srtp_key: Option<Value>,
    pub codec: Option<Value>,
    #[serde(rename = "Dname")]
    pub display_name: Option<Value>,
    pub avatar: Option<Value>,
    #[serde(rename = "isOnCam")]
    pub is_on_cam: Option<Value>,
    #[serde(rename = "isOnMic")]
    pub is_on_mic: Option<Value>,
    #[serde(rename = "type")]
    pub conf_type: Option<Value>,
}

impl fmt::Debug for CallSignalWireData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallSignalWireData")
            .field("cmd", &self.cmd)
            .field("act", &self.act)
            .field("call_id", &self.call_id)
            .field("sess_id", &self.sess_id)
            .field("caller_id", &self.caller_id)
            .field("callee_id", &self.callee_id)
            .field("status", &self.status)
            .field("is_video", &self.is_video)
            .field("rtp_ip", &self.rtp_ip.as_ref().map(|_| "<redacted>"))
            .field("servers", &self.servers.as_ref().map(|_| "<redacted>"))
            .field("srtp_key", &self.srtp_key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

fn parse_json_object_field(v: Option<&Value>) -> Option<serde_json::Map<String, Value>> {
    match v? {
        Value::Object(map) => Some(map.clone()),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            match serde_json::from_str::<Value>(trimmed).ok()? {
                Value::Object(map) => Some(map),
                _ => None,
            }
        }
        _ => None,
    }
}

fn canonical_signal_key(key: &str) -> &str {
    match key {
        "call_id" | "id" => "callId",
        "sess_id" | "session" => "sessId",
        "uid" | "fromUid" => "callerId",
        "toUid" => "calleeId",
        "uidFrom" => "fromId",
        "uidTo" => "toId",
        "callType" => "isVideo",
        "rtpIp" | "rtpAddress" | "rtpSerIp" => "rtpIP",
        "rtcpIp" | "rtcpAddress" => "rtcpIP",
        "key" | "srtp" => "srtpKey",
        other => other,
    }
}

fn insert_canonical_fields(
    target: &mut serde_json::Map<String, Value>,
    source: &serde_json::Map<String, Value>,
    overwrite: bool,
) {
    for (k, val) in source {
        if k == "data" || k == "params" {
            continue;
        }
        let canon = canonical_signal_key(k).to_string();
        if overwrite || !target.contains_key(&canon) {
            target.insert(canon, val.clone());
        }
    }
}

impl CallSignalWireData {
    /// Unwraps `data` and JSON-stringified `params` envelopes from HTTP and WS `601`/`604` payloads.
    pub fn from_value(v: &Value) -> Self {
        let mut merged = serde_json::Map::new();
        if let Some(outer_map) = parse_json_object_field(Some(v)) {
            insert_canonical_fields(&mut merged, &outer_map, true);
            if let Some(data_map) = parse_json_object_field(outer_map.get("data")) {
                insert_canonical_fields(&mut merged, &data_map, true);
                if let Some(params_map) = parse_json_object_field(data_map.get("params")) {
                    insert_canonical_fields(&mut merged, &params_map, false);
                }
            }
            if let Some(params_map) = parse_json_object_field(outer_map.get("params")) {
                insert_canonical_fields(&mut merged, &params_map, false);
            }
        }
        if merged.is_empty() {
            let inner = wire::unwrap_data(v);
            if let Some(inner_map) = parse_json_object_field(Some(inner)) {
                insert_canonical_fields(&mut merged, &inner_map, true);
            }
        }
        serde_json::from_value(Value::Object(merged)).unwrap_or_default()
    }

    pub fn signal_code(&self) -> Option<CallSignalCode> {
        if let Some(code) = wire::val_u64(self.cmd.as_ref())
            .and_then(|c| u16::try_from(c).ok())
            .and_then(CallSignalCode::from_code)
        {
            return Some(code);
        }
        let act = wire::field_str(self.act.as_ref())?;
        Some(match act.as_str() {
            "request" => CallSignalCode::RequestCall,
            "ring_ring" => CallSignalCode::RingRing,
            "answer" => CallSignalCode::Answer,
            "answer_ack" => CallSignalCode::AnswerAck,
            "cancel" | "reject" | "busy" => CallSignalCode::Cancel,
            "end_call" => CallSignalCode::EndCall,
            "hold_req" | "hold" => CallSignalCode::HoldReq,
            "hold_resp" => CallSignalCode::HoldResp,
            "unhold_req" | "unhold" => CallSignalCode::UnholdReq,
            "unhold_resp" => CallSignalCode::UnholdResp,
            "onoff_camera" | "mute_audio" | "share_screen" => CallSignalCode::Conf,
            _ => return None,
        })
    }

    /// Remote peer mic mute state (`Some(true)` = muted; `isOnMic: 1` means muted).
    pub fn peer_muted_update(&self) -> Option<bool> {
        if self.signal_code() != Some(CallSignalCode::Conf) {
            return None;
        }
        let act = wire::field_str(self.act.as_ref());
        if let Some(ref a) = act {
            if a != "mute_audio" {
                return None;
            }
            let raw = wire::val_u64(self.conf_type.as_ref())
                .or_else(|| wire::val_u64(self.status.as_ref()))?;
            return Some(raw == 1);
        }
        let raw = wire::val_u64(self.is_on_mic.as_ref())?;
        (raw == 0 || raw == 1).then_some(raw == 1)
    }

    /// Remote peer camera state (`Some(true)` = camera on; `isOnCam: 1` means camera on).
    pub fn peer_camera_update(&self) -> Option<bool> {
        if self.signal_code() != Some(CallSignalCode::Conf) {
            return None;
        }
        let act = wire::field_str(self.act.as_ref());
        if let Some(ref a) = act {
            if a != "onoff_camera" {
                return None;
            }
            let raw = wire::val_u64(self.conf_type.as_ref())
                .or_else(|| wire::val_u64(self.status.as_ref()))?;
            return Some(raw == 1);
        }
        let raw = wire::val_u64(self.is_on_cam.as_ref())?;
        (raw == 0 || raw == 1).then_some(raw == 1)
    }

    pub fn call_id_u32(&self) -> Option<u32> {
        wire::val_u64(self.call_id.as_ref()).and_then(|v| u32::try_from(v).ok())
    }

    pub fn sess_id_str(&self) -> Option<String> {
        wire::field_str(self.sess_id.as_ref())
    }

    pub fn caller_id_str(&self) -> Option<String> {
        wire::field_str(self.uid_n.as_ref())
            .or_else(|| wire::field_str(self.caller_id.as_ref()))
            .or_else(|| wire::field_str(self.from_media_id.as_ref()))
    }

    pub fn callee_id_str(&self) -> Option<String> {
        wire::field_str(self.callee_id.as_ref())
            .or_else(|| wire::field_str(self.to_media_id.as_ref()))
    }

    /// 32-bit VoIP media UID (`fromId` / `uidFrom`), distinct from the 64-bit account UID.
    pub fn from_media_uid_u32(&self) -> Option<u32> {
        wire::val_u64(self.from_media_id.as_ref())
            .or_else(|| wire::val_u64(self.caller_id.as_ref()))
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v != 0)
    }

    /// 32-bit VoIP media UID (`toId` / `uidTo`), distinct from the 64-bit account UID.
    pub fn to_media_uid_u32(&self) -> Option<u32> {
        wire::val_u64(self.to_media_id.as_ref())
            .or_else(|| wire::val_u64(self.callee_id.as_ref()))
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v != 0)
    }

    pub fn peer_display_name(&self) -> Option<String> {
        wire::field_str(self.display_name.as_ref())
    }

    pub fn peer_avatar_url(&self) -> Option<String> {
        wire::field_str(self.avatar.as_ref())
    }

    pub fn status_i64(&self) -> Option<i64> {
        wire::val_i64(self.status.as_ref())
    }

    pub fn is_video_call(&self) -> bool {
        if wire::val_i64(self.is_video.as_ref()).unwrap_or(0) != 0 {
            return true;
        }
        let ext = self.parsed_extend_data();
        ext.call_type != 0 || ext.video.is_some()
    }

    /// Parses `extendData`, falling back to `zrtc_config.srtpMode` and `ExtendData::default()` (`srtpMode: 1` per `INV-8`).
    pub fn parsed_extend_data(&self) -> ExtendData {
        if let Some(ext) = self
            .extend_data
            .as_ref()
            .and_then(|v| ExtendData::from_value(v).ok())
        {
            return ext;
        }
        let mut ext = ExtendData::default();
        if let Some(zrtc) = parse_json_object_field(self.zrtc_config.as_ref()) {
            if let Some(mode) =
                wire::val_u64(zrtc.get("srtpMode")).and_then(|m| u8::try_from(m).ok())
            {
                ext.srtp_mode = mode;
            }
        }
        ext
    }

    pub fn relay_servers(&self) -> Vec<RelayServerAddr> {
        fn parse_host_port(raw: &str, server_type: u8) -> Option<RelayServerAddr> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            if let Some((ip, port_str)) = trimmed.rsplit_once(':') {
                if let Ok(port) = port_str.parse::<u16>() {
                    if !ip.is_empty() && port > 0 {
                        return Some(RelayServerAddr {
                            ip: ip.to_string(),
                            port,
                            server_type,
                            rtcp_addr: None,
                            rtp_ipv6: None,
                            rtcp_ipv6: None,
                        });
                    }
                }
            }
            None
        }

        fn parse_relay_object(obj: &serde_json::Map<String, Value>) -> Option<RelayServerAddr> {
            let hp = obj
                .get("rtpaddr")
                .or_else(|| obj.get("rtp"))
                .or_else(|| obj.get("addr"))
                .and_then(Value::as_str)?;
            let mut addr = parse_host_port(hp, 1)?;
            addr.rtcp_addr = obj
                .get("rtcpaddr")
                .or_else(|| obj.get("rtcp"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            addr.rtp_ipv6 = obj
                .get("rtpIPv6")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            addr.rtcp_ipv6 = obj
                .get("rtcpIPv6")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Some(addr)
        }

        fn collect_from_val(val: &Value, out: &mut Vec<RelayServerAddr>) {
            match val {
                Value::String(s) => {
                    for part in s.split(',') {
                        if let Some(addr) = parse_host_port(part, 1) {
                            out.push(addr);
                        }
                    }
                }
                Value::Array(arr) => {
                    for item in arr {
                        match item {
                            Value::String(s) => {
                                if let Some(addr) = parse_host_port(s, 1) {
                                    out.push(addr);
                                }
                            }
                            Value::Object(obj) => {
                                if let Some(addr) = parse_relay_object(obj) {
                                    out.push(addr);
                                    continue;
                                }
                                if let Ok(addr) =
                                    serde_json::from_value::<RelayServerAddr>(item.clone())
                                {
                                    if !addr.ip.is_empty() && addr.port > 0 {
                                        out.push(addr);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Value::Object(obj) => {
                    if let Some(addr) = parse_relay_object(obj) {
                        out.push(addr);
                        return;
                    }
                    if let Ok(addr) = serde_json::from_value::<RelayServerAddr>(val.clone()) {
                        if !addr.ip.is_empty() && addr.port > 0 {
                            out.push(addr);
                        }
                    }
                }
                _ => {}
            }
        }

        let mut out = Vec::new();
        if let Some(servers) = self.servers.as_ref() {
            collect_from_val(servers, &mut out);
        }
        if let Some(rtp_ip) = self.rtp_ip.as_ref() {
            let rtcp_fallback = wire::field_str(self.rtcp_ip.as_ref());
            let prev_len = out.len();
            collect_from_val(rtp_ip, &mut out);
            if let Some(rtcp) = rtcp_fallback {
                for added in &mut out[prev_len..] {
                    if added.rtcp_addr.is_none() {
                        added.rtcp_addr = Some(rtcp.clone());
                    }
                }
            }
        }
        out
    }

    /// Extracts the 30-byte SRTP key+salt (`srtpKey`, falling back to the first 30 ASCII bytes of `sessId` when omitted) (`INV-8`).
    pub fn srtp_key_material(&self) -> Option<SrtpKeyMaterial> {
        use base64::{engine::general_purpose::STANDARD, Engine as _};

        let required_len = crate::call::SRTP_MASTER_KEY_LEN + crate::call::SRTP_MASTER_SALT_LEN;

        let zrtc_srtp = parse_json_object_field(self.zrtc_config.as_ref())
            .and_then(|m| wire::field_str(m.get("srtpKey")));
        if let Some(raw) = wire::field_str(self.srtp_key.as_ref()).or(zrtc_srtp) {
            if let Ok(decoded) = STANDARD.decode(raw.as_bytes()) {
                if decoded.len() >= required_len {
                    return Some(SrtpKeyMaterial::from_bytes(decoded));
                }
            }
            let bytes = raw.into_bytes();
            if bytes.len() >= required_len {
                return Some(SrtpKeyMaterial::from_bytes(bytes));
            }
        }

        // In 1-1 ZRTC calls (`11300` / `416`), `srtpKey` is omitted and the 30-byte master key + salt
        // is embedded as the first 30 ASCII bytes of the 154-byte `sessId`.
        if let Some(sess_id) = self.sess_id_str() {
            if sess_id.len() >= required_len {
                return Some(SrtpKeyMaterial::from_bytes(
                    sess_id.as_bytes()[..required_len].to_vec(),
                ));
            }
        }
        None
    }

    pub fn p2p_candidates(&self) -> Vec<std::net::SocketAddr> {
        let mut out = Vec::new();
        let ext = self.parsed_extend_data();
        for source in [ext.extra_info.as_ref(), ext.server_addr.as_ref()]
            .into_iter()
            .flatten()
        {
            collect_p2p_addrs_from_value(source, &mut out);
        }
        out
    }
}

fn collect_p2p_addrs_from_value(val: &Value, out: &mut Vec<std::net::SocketAddr>) {
    match val {
        Value::String(s) => {
            for part in s.split(',') {
                if let Some(addr) = crate::call::p2p::parse_p2p_addr(part) {
                    if !out.contains(&addr) {
                        out.push(addr);
                    }
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_p2p_addrs_from_value(item, out);
            }
        }
        Value::Object(map) => {
            if let (Some(ip), Some(port)) = (
                map.get("ip").and_then(Value::as_str),
                map.get("port").and_then(|p| wire::val_u64(Some(p))),
            ) {
                if let Ok(port_u16) = u16::try_from(port) {
                    if let Ok(addr) = format!("{ip}:{port_u16}").parse::<std::net::SocketAddr>() {
                        if !out.contains(&addr) {
                            out.push(addr);
                        }
                    }
                }
            }
            for key in ["p2pAddr", "p2pCandidates", "candidates"] {
                if let Some(v) = map.get(key) {
                    collect_p2p_addrs_from_value(v, out);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn next_client_call_id() -> u32 {
    let ms = alolite_common::clock::now_ms();
    ((ms % 1_800_000_000) + 100_000_000) as u32
}
