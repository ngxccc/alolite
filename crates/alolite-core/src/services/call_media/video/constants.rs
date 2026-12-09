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
pub const DEFAULT_VIDEO_BITRATE_BPS: u32 = 1_500_000;

pub(super) const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// Standard ZRTC 1-1 camera quality ladder (from clean-room behavioral spec).
pub const DEFAULT_VIDEO_LADDER: [VideoQualityTier; 3] = [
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
];
