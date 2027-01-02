//! Optional H.265/HEVC negotiation, capability probing, and NAL unit helpers (Refs #462).
//!
//! H.264 remains the default codec and fallback until runtime hardware decode backends
//! (VAAPI on Linux / MFT on Windows) are wired.

/// Video codec selected during call signaling negotiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
}

impl VideoCodec {
    pub const fn as_sdp_name(self) -> &'static str {
        match self {
            Self::H264 => "H264",
            Self::Hevc => "H265",
        }
    }
}

/// Hardware HEVC decode backend classification for capability reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HevcDecodeBackend {
    Vaapi,
    MediaFoundation,
    None,
}

/// Local HEVC hardware decode capability probe result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcDecodeCapability {
    pub supported: bool,
    pub backend: HevcDecodeBackend,
    pub reason: Option<&'static str>,
}

/// Probes whether this host has a candidate hardware HEVC decode path.
///
/// Always reports `supported: false` until the concrete VAAPI/MFT decoder backend is
/// integrated so signaling never advertises an unimplemented decoder.
pub fn probe_hevc_decode_capability() -> HevcDecodeCapability {
    #[cfg(target_os = "linux")]
    {
        let has_render_node = std::fs::read_dir("/dev/dri")
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("renderD"))
            });
        if has_render_node {
            HevcDecodeCapability {
                supported: false,
                backend: HevcDecodeBackend::Vaapi,
                reason: Some("DRM render node present; VAAPI HEVC decoder backend not yet wired"),
            }
        } else {
            HevcDecodeCapability {
                supported: false,
                backend: HevcDecodeBackend::None,
                reason: Some("No DRM render node found under /dev/dri"),
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        HevcDecodeCapability {
            supported: false,
            backend: HevcDecodeBackend::MediaFoundation,
            reason: Some("MediaFoundation HEVC decoder backend not yet wired"),
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        HevcDecodeCapability {
            supported: false,
            backend: HevcDecodeBackend::None,
            reason: Some("No hardware HEVC decode backend configured for this platform"),
        }
    }
}

/// Negotiates the video codec from peer `support_hevc_decode` wire flag and local capability.
///
/// Selects [`VideoCodec::Hevc`] only when both sides support it; otherwise falls back to H.264.
pub const fn negotiate_video_codec(peer_hevc_flag: u8, local_hevc_capable: bool) -> VideoCodec {
    if peer_hevc_flag == 1 && local_hevc_capable {
        VideoCodec::Hevc
    } else {
        VideoCodec::H264
    }
}

/// Encodes local HEVC decode capability as the signaling `support_hevc_decode` wire byte.
pub const fn support_hevc_decode_flag(local_hevc_capable: bool) -> u8 {
    if local_hevc_capable {
        1
    } else {
        0
    }
}

/// Extracts the 6-bit H.265/HEVC NAL unit type (`(hdr >> 1) & 0x3f`) from the first header byte.
pub const fn hevc_nal_unit_type(nal_header_byte0: u8) -> u8 {
    (nal_header_byte0 >> 1) & 0x3f
}

/// Returns `true` for HEVC IRAP random-access keyframes (`IDR_W_RADL`=19, `IDR_N_LP`=20, `CRA_NUT`=21).
pub const fn is_hevc_keyframe_nal(nal_header_byte0: u8) -> bool {
    matches!(hevc_nal_unit_type(nal_header_byte0), 19..=21)
}

/// Returns `true` for HEVC parameter-set NAL units (`VPS`=32, `SPS`=33, `PPS`=34).
pub const fn is_hevc_parameter_set_nal(nal_header_byte0: u8) -> bool {
    matches!(hevc_nal_unit_type(nal_header_byte0), 32..=34)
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
    fn negotiate_video_codec_falls_back_to_h264_unless_both_sides_support_hevc() {
        assert_eq!(negotiate_video_codec(1, true), VideoCodec::Hevc);
        assert_eq!(negotiate_video_codec(1, false), VideoCodec::H264);
        assert_eq!(negotiate_video_codec(0, true), VideoCodec::H264);
        assert_eq!(negotiate_video_codec(0, false), VideoCodec::H264);
        assert_eq!(negotiate_video_codec(2, true), VideoCodec::H264);

        assert_eq!(support_hevc_decode_flag(true), 1);
        assert_eq!(support_hevc_decode_flag(false), 0);
        assert_eq!(VideoCodec::H264.as_sdp_name(), "H264");
        assert_eq!(VideoCodec::Hevc.as_sdp_name(), "H265");
    }

    #[test]
    fn hevc_nal_helpers_classify_keyframes_and_parameter_sets() {
        // NAL header byte0 = nal_unit_type << 1 (forbidden_zero_bit = 0, layer_id msb = 0).
        assert_eq!(hevc_nal_unit_type(19 << 1), 19);
        assert!(is_hevc_keyframe_nal(19 << 1)); // IDR_W_RADL
        assert!(is_hevc_keyframe_nal(20 << 1)); // IDR_N_LP
        assert!(is_hevc_keyframe_nal(21 << 1)); // CRA_NUT
        assert!(!is_hevc_keyframe_nal(1 << 1)); // TRAIL_R

        assert!(is_hevc_parameter_set_nal(32 << 1)); // VPS
        assert!(is_hevc_parameter_set_nal(33 << 1)); // SPS
        assert!(is_hevc_parameter_set_nal(34 << 1)); // PPS
        assert!(!is_hevc_parameter_set_nal(19 << 1));
    }

    #[test]
    fn probe_hevc_decode_capability_stays_safe_until_backend_wired() {
        let cap = probe_hevc_decode_capability();
        assert!(!cap.supported);
        assert!(cap.reason.is_some());
    }
}
