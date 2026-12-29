use serde::Serialize;

use super::CoreEvent;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct GroupCallParticipantDto {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub muted: bool,
    pub video_enabled: bool,
    pub is_sharing_screen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum AuthFailureReason {
    Rejected,
    Expired,
    InvalidCredentials,
    CaptchaRequired,
    Network,
    Protocol,
    Unknown,
}

impl AuthFailureReason {
    pub fn classify(msg: &str) -> Self {
        let lower = msg.to_ascii_lowercase();
        if lower.contains("reject") || lower.contains("18010") || lower.contains("-13") {
            Self::Rejected
        } else if lower.contains("expired") {
            Self::Expired
        } else if lower.contains("captcha") {
            Self::CaptchaRequired
        } else if lower.contains("password") || lower.contains("invalid credential") {
            Self::InvalidCredentials
        } else if lower.contains("network")
            || lower.contains("timeout")
            || lower.contains("timed out")
            || lower.contains("connect")
            || lower.contains("dns")
        {
            Self::Network
        } else if lower.contains("server error") || lower.contains("http ") {
            Self::Protocol
        } else {
            Self::Unknown
        }
    }
}

#[derive(Debug, Clone)]
pub struct CoreImageData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl CoreImageData {
    pub fn to_png_data_url(&self) -> Option<String> {
        use base64::Engine as _;
        use image::ImageEncoder as _;

        if self.width == 0 || self.height == 0 || self.rgba.is_empty() {
            return None;
        }
        let mut png_bytes = Vec::with_capacity((self.width * self.height) as usize);
        let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
        encoder
            .write_image(
                &self.rgba,
                self.width,
                self.height,
                image::ExtendedColorType::Rgba8,
            )
            .ok()?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        Some(format!("data:image/png;base64,{b64}"))
    }
}

pub trait CoreEventSink: Send + Sync + 'static {
    fn emit(&self, event: CoreEvent);

    /// Returns `true` for headless hosts (`--mcp` / `--api-only`) that must never
    /// auto-answer calls or open local audio devices (`EDGE-5`).
    fn is_headless(&self) -> bool {
        false
    }
}

pub struct NoopEventSink;

impl CoreEventSink for NoopEventSink {
    fn emit(&self, _event: CoreEvent) {}

    fn is_headless(&self) -> bool {
        true
    }
}

/// Single active 1-1 ZRTC audio call lifecycle phase (`INV-7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum CallPhase {
    Idle,
    OutgoingRinging,
    IncomingRinging,
    Connecting,
    Active,
    Ending,
}
