use std::fmt;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u16)]
pub enum CallSignalCode {
    RequestCall = 401,
    Answer = 402,
    Cancel = 405,
    LogEndCall = 406,
    RingRing = 407,
    AnswerAck = 408,
    EndCall = 409,
    HoldReq = 411,
    HoldResp = 412,
    UnholdReq = 413,
    UnholdResp = 414,
    Request = 416,
    Conf = 12006,
}

impl CallSignalCode {
    pub const fn from_code(code: u16) -> Option<Self> {
        Some(match code {
            401 => Self::RequestCall,
            402 => Self::Answer,
            405 => Self::Cancel,
            406 => Self::LogEndCall,
            407 => Self::RingRing,
            408 => Self::AnswerAck,
            409 => Self::EndCall,
            411 => Self::HoldReq,
            412 => Self::HoldResp,
            413 => Self::UnholdReq,
            414 => Self::UnholdResp,
            416 => Self::Request,
            12006 => Self::Conf,
            _ => return None,
        })
    }

    pub const fn as_u16(self) -> u16 {
        self as u16
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CodecEntry {
    pub name: String,
    pub payload: u8,
    pub frm_ptime: u32,
    pub dynamic_fptime: u32,
}

impl Default for CodecEntry {
    fn default() -> Self {
        // Active 1-1 audio codec negotiated in 416/402 is opus/16000/1 on PT 112.
        Self {
            name: "opus/16000/1".to_string(),
            payload: 112,
            frm_ptime: 20,
            dynamic_fptime: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoCodecEntry {
    pub name: String,
    pub payload: u8,
}

impl Default for VideoCodecEntry {
    fn default() -> Self {
        Self {
            name: "h264".to_string(),
            payload: 97,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoExtendData {
    pub codec: Vec<VideoCodecEntry>,
}

impl Default for VideoExtendData {
    fn default() -> Self {
        Self {
            codec: vec![VideoCodecEntry::default()],
        }
    }
}

/// `extendData` negotiation payload; `srtp_mode` defaults to `1` (`AES-128-CM + HMAC-SHA1-80`) per `INV-8`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExtendData {
    pub call_type: u8,
    pub new_zrtc: u8,
    pub packet_mode: u8,
    pub gcc_mode: u8,
    pub gcc_audio: u8,
    pub gcc_early_call: u8,
    pub gcc_svlr: u8,
    pub srtp_mode: u8,
    pub srtcp: u8,
    #[serde(rename = "sP2P")]
    pub s_p2p: u8,
    #[serde(rename = "maxFT")]
    pub max_ft: u16,
    pub platform: u8,
    #[serde(rename = "fecTP")]
    pub fec_tp: u8,
    pub support_hevc_decode: u8,
    pub tp_type: u8,
    pub sp_tcp: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<Vec<CodecEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoExtendData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_addr: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select_2side: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_info: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_result: Option<Value>,
}

impl Default for ExtendData {
    fn default() -> Self {
        Self {
            call_type: 0,
            new_zrtc: 1,
            packet_mode: 2,
            gcc_mode: 1,
            gcc_audio: 1,
            gcc_early_call: 0,
            gcc_svlr: 0,
            srtp_mode: 1,
            srtcp: 0,
            s_p2p: 1,
            max_ft: 60,
            platform: 1,
            fec_tp: 1,
            support_hevc_decode: 0,
            tp_type: 0,
            sp_tcp: 0,
            audio_codec: Some(vec![CodecEntry::default()]),
            video: None,
            server_addr: None,
            select_2side: None,
            extra_info: None,
            server_result: None,
        }
    }
}

impl ExtendData {
    pub fn with_video(mut self, is_video: bool) -> Self {
        if is_video {
            self.call_type = 1;
            if self.video.is_none() {
                self.video = Some(VideoExtendData::default());
            }
        }
        self
    }

    pub fn to_json_string(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    pub fn from_value(v: &Value) -> Result<Self> {
        match v {
            Value::String(s) => Ok(serde_json::from_str(s)?),
            Value::Object(_) => Ok(serde_json::from_value(v.clone())?),
            _ => bail!("invalid extendData value type"),
        }
    }
}

/// Relay server endpoint; IP addresses are redacted in [`fmt::Debug`] per `INV-8`.
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayServerAddr {
    pub ip: String,
    pub port: u16,
    #[serde(default)]
    pub server_type: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtcp_addr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtp_ipv6: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtcp_ipv6: Option<String>,
}

impl RelayServerAddr {
    pub fn rtp_host_port(&self) -> String {
        format!("{}:{}", self.ip, self.port)
    }

    pub fn rtcp_host_port(&self) -> String {
        self.rtcp_addr
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.rtp_host_port())
    }
}

impl fmt::Debug for RelayServerAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RelayServerAddr")
            .field("ip", &"<redacted-ip>")
            .field("port", &self.port)
            .field("server_type", &self.server_type)
            .field(
                "rtcp_addr",
                &self.rtcp_addr.as_ref().map(|_| "<redacted-rtcp>"),
            )
            .finish()
    }
}

/// Zeroized on drop and redacted in [`fmt::Debug`] (`INV-8`).
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct SrtpKeyMaterial {
    bytes: Vec<u8>,
}

impl SrtpKeyMaterial {
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for SrtpKeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SrtpKeyMaterial([REDACTED])")
    }
}
