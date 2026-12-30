//! Wire payload parsing and recording validation for Zalo voice messages (`chat.voice`).

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Minimum accepted voice recording duration (ms) to reject accidental empty/0 ms taps.
pub const MIN_VOICE_DURATION_MS: u64 = 200;

/// Maximum accepted voice recording duration (10 minutes).
pub const MAX_VOICE_DURATION_MS: u64 = 10 * 60 * 1_000;

/// Maximum accepted voice message upload payload size (16 MiB).
pub const MAX_VOICE_AUDIO_BYTES: usize = 16 * 1024 * 1024;

/// Maximum waveform sample bars kept when parsing incoming `chat.voice` metadata.
pub const MAX_WAVEFORM_SAMPLES: usize = 128;

/// Extracted metadata for an incoming or outgoing `chat.voice` message.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct VoiceMessageMeta {
    pub url: String,
    pub duration_ms: u64,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waveform: Vec<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mime_type: String,
}

/// Validation failure reasons for a recorded voice note before upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceValidationError {
    EmptyAudio,
    DurationTooShort { duration_ms: u64, min_ms: u64 },
    DurationTooLong { duration_ms: u64, max_ms: u64 },
    PayloadTooLarge { size_bytes: usize, max_bytes: usize },
}

impl fmt::Display for VoiceValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyAudio => f.write_str("Bản ghi âm trống, không thể gửi."),
            Self::DurationTooShort {
                duration_ms,
                min_ms,
            } => write!(
                f,
                "Bản ghi âm quá ngắn ({duration_ms} ms; tối thiểu {min_ms} ms)."
            ),
            Self::DurationTooLong {
                duration_ms,
                max_ms,
            } => write!(
                f,
                "Bản ghi âm quá dài ({duration_ms} ms; tối đa {max_ms} ms)."
            ),
            Self::PayloadTooLarge {
                size_bytes,
                max_bytes,
            } => write!(
                f,
                "Tệp ghi âm quá lớn ({size_bytes} byte; giới hạn {max_bytes} byte)."
            ),
        }
    }
}

impl std::error::Error for VoiceValidationError {}

/// Validates recorded voice-note byte length and duration before uploading.
pub fn validate_voice_recording(
    bytes_len: usize,
    duration_ms: u64,
) -> Result<(), VoiceValidationError> {
    if bytes_len == 0 {
        return Err(VoiceValidationError::EmptyAudio);
    }
    if bytes_len > MAX_VOICE_AUDIO_BYTES {
        return Err(VoiceValidationError::PayloadTooLarge {
            size_bytes: bytes_len,
            max_bytes: MAX_VOICE_AUDIO_BYTES,
        });
    }
    if duration_ms < MIN_VOICE_DURATION_MS {
        return Err(VoiceValidationError::DurationTooShort {
            duration_ms,
            min_ms: MIN_VOICE_DURATION_MS,
        });
    }
    if duration_ms > MAX_VOICE_DURATION_MS {
        return Err(VoiceValidationError::DurationTooLong {
            duration_ms,
            max_ms: MAX_VOICE_DURATION_MS,
        });
    }
    Ok(())
}

fn value_non_empty_str(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn value_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

/// Parses `chat.voice` metadata from a stored message `raw_json` string.
///
/// Supports top-level fields, nested `params` objects, and stringified `params` JSON blobs.
/// Returns `None` when JSON is invalid or does not contain a valid HTTP(S) audio URL.
pub fn parse_voice_payload(raw_json: &str) -> Option<VoiceMessageMeta> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return None;
    }
    let root: Value = serde_json::from_str(trimmed).ok()?;

    let owned_params: Option<Value> = match root.get("params") {
        Some(Value::String(s)) => serde_json::from_str(s.trim()).ok(),
        _ => None,
    };
    let params = match (root.get("params"), owned_params.as_ref()) {
        (Some(obj @ Value::Object(_)), _) => Some(obj),
        (_, Some(obj @ Value::Object(_))) => Some(obj),
        _ => None,
    };

    let lookup = |keys: &[&str]| -> Option<&Value> {
        for key in keys {
            if let Some(p) = params {
                if let Some(v) = p.get(*key) {
                    return Some(v);
                }
            }
            if let Some(v) = root.get(*key) {
                return Some(v);
            }
        }
        None
    };

    let url = lookup(&["href", "url", "voiceUrl", "audioUrl"])
        .and_then(value_non_empty_str)
        .filter(|u| alolite_common::is_http_url(u))?;

    let duration_ms = lookup(&["duration", "dur", "durationMs", "time"])
        .and_then(value_u64)
        .unwrap_or(0);
    let size_bytes = lookup(&["fileSize", "size", "file_size"])
        .and_then(value_u64)
        .unwrap_or(0);
    let mime_type = lookup(&["mimeType", "mime_type", "ext"])
        .and_then(value_non_empty_str)
        .unwrap_or_default();
    let waveform = lookup(&["waveform", "peaks"])
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(MAX_WAVEFORM_SAMPLES)
                .filter_map(value_u64)
                .map(|n| n.min(u8::MAX as u64) as u8)
                .collect::<Vec<u8>>()
        })
        .unwrap_or_default();

    Some(VoiceMessageMeta {
        url,
        duration_ms,
        size_bytes,
        waveform,
        mime_type,
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn parse_voice_payload_extracts_direct_and_stringified_params() {
        let direct = r#"{
            "href": "https://cdn.example/voice/123.aac",
            "duration": 4500,
            "fileSize": 18432,
            "mimeType": "audio/aac",
            "waveform": [10, 42, 300, 0]
        }"#;
        let meta = parse_voice_payload(direct).unwrap();
        assert_eq!(meta.url, "https://cdn.example/voice/123.aac");
        assert_eq!(meta.duration_ms, 4500);
        assert_eq!(meta.size_bytes, 18432);
        assert_eq!(meta.mime_type, "audio/aac");
        assert_eq!(meta.waveform, vec![10, 42, 255, 0]);

        let nested = serde_json::json!({
            "msgType": "chat.voice",
            "params": serde_json::json!({
                "url": "https://cdn.example/g/456.m4a",
                "dur": "12000",
                "size": "9900"
            }).to_string()
        })
        .to_string();
        let meta_nested = parse_voice_payload(&nested).unwrap();
        assert_eq!(meta_nested.url, "https://cdn.example/g/456.m4a");
        assert_eq!(meta_nested.duration_ms, 12000);
        assert_eq!(meta_nested.size_bytes, 9900);
    }

    #[test]
    fn parse_voice_payload_rejects_empty_invalid_and_non_http_urls() {
        assert!(parse_voice_payload("").is_none());
        assert!(parse_voice_payload("not-json").is_none());
        assert!(parse_voice_payload(r#"{"href": "file:///etc/passwd"}"#).is_none());
        assert!(parse_voice_payload(r#"{"href": "javascript:alert(1)"}"#).is_none());
        assert!(parse_voice_payload(r#"{"duration": 1000}"#).is_none());
    }

    #[test]
    fn validate_voice_recording_enforces_size_and_duration_bounds() {
        assert!(validate_voice_recording(1024, 1500).is_ok());
        assert_eq!(
            validate_voice_recording(0, 1500),
            Err(VoiceValidationError::EmptyAudio)
        );
        assert_eq!(
            validate_voice_recording(512, 0),
            Err(VoiceValidationError::DurationTooShort {
                duration_ms: 0,
                min_ms: MIN_VOICE_DURATION_MS,
            })
        );
        assert_eq!(
            validate_voice_recording(512, MAX_VOICE_DURATION_MS + 1),
            Err(VoiceValidationError::DurationTooLong {
                duration_ms: MAX_VOICE_DURATION_MS + 1,
                max_ms: MAX_VOICE_DURATION_MS,
            })
        );
        assert_eq!(
            validate_voice_recording(MAX_VOICE_AUDIO_BYTES + 1, 2000),
            Err(VoiceValidationError::PayloadTooLarge {
                size_bytes: MAX_VOICE_AUDIO_BYTES + 1,
                max_bytes: MAX_VOICE_AUDIO_BYTES,
            })
        );
    }
}
