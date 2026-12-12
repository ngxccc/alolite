use super::types::VideoQualityTier;

pub const VIDEO_KEY_PT: u8 = 98;
pub const VIDEO_DELTA_PT: u8 = 97;
pub const VIDEO_FEC_PT: u8 = 100;
pub const MAX_VIDEO_CHUNK: usize = 1_068;
pub const REORDER_FRAMES: usize = 3;
pub const REORDER_MS: u64 = 200;
pub const MAX_PENDING_FRAMES: usize = 30;
pub const DEFAULT_VIDEO_WIDTH: u32 = 1280;
pub const DEFAULT_VIDEO_HEIGHT: u32 = 720;
pub const DEFAULT_VIDEO_FPS: u32 = 24;
pub const DEFAULT_VIDEO_BITRATE_BPS: u32 = 2_500_000;

/// Maximum video frame width or height accepted across binary IPC (4K UHD cap).
pub const MAX_VIDEO_FRAME_DIM: u32 = 3840;

/// Binary video wire frame header magic (`"AV"`).
pub const VIDEO_WIRE_MAGIC: [u8; 2] = *b"AV";
/// Binary video wire frame format version.
pub const VIDEO_WIRE_VERSION: u8 = 1;
/// Fixed 16-byte little-endian header size for binary video IPC frames.
pub const VIDEO_WIRE_HEADER_LEN: usize = 16;
/// Maximum payload bytes accepted in a single binary H.264 wire frame (2 MiB).
pub const MAX_VIDEO_WIRE_H264_BYTES: usize = 2 * 1024 * 1024;
/// Bit flag in [`super::types::VideoWireHeader::flags`] indicating a keyframe (IDR).
pub const VIDEO_WIRE_FLAG_KEYFRAME: u8 = 0x01;
/// Bounded queue capacity for remote H.264 Annex-B passthrough frames.
pub const VIDEO_HUB_H264_QUEUE_CAP: usize = 24;

/// Maximum token-bucket burst catch-up window in milliseconds.
pub const MAX_PACER_CATCH_UP_MS: u64 = 100;
/// Maximum RTP fragments accepted per video frame before dropping excess.
pub const MAX_PACER_FRAGMENTS: usize = 2_048;
/// Minimum interval between consecutive outbound RTCP PLI requests in milliseconds.
pub const PLI_COOLDOWN_MS: u64 = 500;
/// Periodic keyframe interval in frames (~5 s at 24 fps; early IDR still triggers on PLI).
pub const KEYFRAME_INTERVAL_FRAMES: u64 = 120;
/// Maximum target bitrate cap for 4K60 screen/video streams (20 Mbps).
pub const MAX_VIDEO_BITRATE_BPS: u32 = 20_000_000;

pub(super) const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// Adaptive video quality ladder spanning 288p through 1080p60 (1.5x scaling at 60 fps).
pub const DEFAULT_VIDEO_LADDER: [VideoQualityTier; 5] = [
    VideoQualityTier {
        width: 352,
        height: 288,
        fps: 15,
        target_bitrate_bps: 180_000,
    },
    VideoQualityTier {
        width: 640,
        height: 480,
        fps: 24,
        target_bitrate_bps: 500_000,
    },
    VideoQualityTier {
        width: 1280,
        height: 720,
        fps: 30,
        target_bitrate_bps: 1_200_000,
    },
    VideoQualityTier {
        width: 1920,
        height: 1080,
        fps: 30,
        target_bitrate_bps: 7_000_000,
    },
    VideoQualityTier {
        width: 1920,
        height: 1080,
        fps: 60,
        target_bitrate_bps: 10_500_000,
    },
];
