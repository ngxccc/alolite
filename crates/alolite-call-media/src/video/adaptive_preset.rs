//! Adaptive software video preset controller (`720p/24 -> 480p/15 -> 360p/15`)
//! and aspect-preserving integer I420 downscaler for CPU-constrained machines (Refs #460).

use super::constants::DEFAULT_VIDEO_FPS;
use super::types::{I420Frame, VideoQualityTier};

/// Software fallback video quality ladder ordered from highest to lowest CPU cost.
pub const SOFTWARE_VIDEO_PRESETS: [VideoQualityTier; 3] = [
    VideoQualityTier {
        width: 1280,
        height: 720,
        fps: DEFAULT_VIDEO_FPS,
        target_bitrate_bps: 1_200_000,
    },
    VideoQualityTier {
        width: 854,
        height: 480,
        fps: 15,
        target_bitrate_bps: 450_000,
    },
    VideoQualityTier {
        width: 640,
        height: 360,
        fps: 15,
        target_bitrate_bps: 260_000,
    },
];

const DOWNSCALE_STREAK: u32 = 15;
const UPSCALE_STREAK: u32 = 90;
const OVERLOAD_NUM: u64 = 80;
const UNDERLOAD_NUM: u64 = 35;
const PCT_DEN: u64 = 100;

/// Tracks software encoder frame duration and steps down (`720p/30 -> 480p/15 -> 360p/15`)
/// when CPU load stays high, with hysteresis before stepping back up.
#[derive(Debug, Clone)]
pub struct AdaptivePresetController {
    tier_index: usize,
    overload_streak: u32,
    underload_streak: u32,
}

impl Default for AdaptivePresetController {
    fn default() -> Self {
        Self::new()
    }
}

impl AdaptivePresetController {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            tier_index: 0,
            overload_streak: 0,
            underload_streak: 0,
        }
    }

    #[must_use]
    pub const fn tier_index(&self) -> usize {
        self.tier_index
    }

    #[must_use]
    pub const fn current_tier(&self) -> VideoQualityTier {
        SOFTWARE_VIDEO_PRESETS[self.tier_index]
    }

    /// Returns `true` when incoming `frame_index` at `source_fps` should be skipped
    /// to pace output to the current tier's target `fps`.
    #[must_use]
    pub const fn should_skip_frame(&self, frame_index: u64, source_fps: u32) -> bool {
        let target_fps = self.current_tier().fps;
        if source_fps == 0 || target_fps >= source_fps {
            return false;
        }
        let src = source_fps as u64;
        let dst = target_fps as u64;
        let prev_bucket = frame_index.saturating_mul(dst) / src;
        let next_bucket = frame_index.saturating_add(1).saturating_mul(dst) / src;
        prev_bucket == next_bucket
    }

    /// Records a single software encode duration in milliseconds and returns `Some(new_tier)`
    /// whenever the active preset transitions up or down.
    pub fn observe_encode_duration_ms(&mut self, encode_ms: u64) -> Option<VideoQualityTier> {
        let tier = self.current_tier();
        let budget_ms = u64::from(1000 / tier.fps.max(1));
        let overload_threshold = budget_ms.saturating_mul(OVERLOAD_NUM) / PCT_DEN;
        let underload_threshold = budget_ms.saturating_mul(UNDERLOAD_NUM) / PCT_DEN;

        if encode_ms >= overload_threshold {
            self.overload_streak = self.overload_streak.saturating_add(1);
            self.underload_streak = 0;
            if self.overload_streak >= DOWNSCALE_STREAK
                && self.tier_index + 1 < SOFTWARE_VIDEO_PRESETS.len()
            {
                self.tier_index += 1;
                self.overload_streak = 0;
                return Some(self.current_tier());
            }
        } else if encode_ms <= underload_threshold {
            self.underload_streak = self.underload_streak.saturating_add(1);
            self.overload_streak = 0;
            if self.underload_streak >= UPSCALE_STREAK && self.tier_index > 0 {
                self.tier_index -= 1;
                self.underload_streak = 0;
                return Some(self.current_tier());
            }
        } else {
            self.overload_streak = 0;
            self.underload_streak = 0;
        }

        None
    }
}

fn scale_plane_nearest(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
) {
    for dy in 0..dst_h {
        let sy = (dy * src_h) / dst_h;
        let src_row = sy * src_w;
        let dst_row = dy * dst_w;
        for dx in 0..dst_w {
            let sx = (dx * src_w) / dst_w;
            dst[dst_row + dx] = src[src_row + sx];
        }
    }
}

/// Fits `(src_w, src_h)` within `(max_w, max_h)` while preserving aspect ratio
/// and rounding down to even dimensions (`>= 2`). Never upscales.
#[must_use]
pub fn fit_within_tier_even(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w < 2 || max_h < 2 {
        return (src_w, src_h);
    }
    if src_w <= max_w && src_h <= max_h {
        return (src_w, src_h);
    }
    let sw = u64::from(src_w);
    let sh = u64::from(src_h);
    let mw = u64::from(max_w);
    let mh = u64::from(max_h);
    let (scaled_w, scaled_h) = if sw.saturating_mul(mh) >= sh.saturating_mul(mw) {
        (mw, sh.saturating_mul(mw) / sw)
    } else {
        (sw.saturating_mul(mh) / sh, mh)
    };
    let even_w = (u32::try_from(scaled_w).unwrap_or(max_w) & !1).max(2);
    let even_h = (u32::try_from(scaled_h).unwrap_or(max_h) & !1).max(2);
    (even_w, even_h)
}

/// Downscales an [`I420Frame`] to even target dimensions using fast integer nearest-neighbor
/// sampling across Y, U, and V planes.
#[must_use]
pub fn downscale_i420(frame: &I420Frame, target_w: u32, target_h: u32) -> Option<I420Frame> {
    if frame.width == 0
        || frame.height == 0
        || !frame.width.is_multiple_of(2)
        || !frame.height.is_multiple_of(2)
        || target_w == 0
        || target_h == 0
        || !target_w.is_multiple_of(2)
        || !target_h.is_multiple_of(2)
    {
        return None;
    }
    let src_expected = I420Frame::expected_len(frame.width, frame.height);
    if frame.data.len() < src_expected {
        return None;
    }
    if frame.width == target_w && frame.height == target_h {
        return Some(frame.clone());
    }

    let sw = usize::try_from(frame.width).ok()?;
    let sh = usize::try_from(frame.height).ok()?;
    let dw = usize::try_from(target_w).ok()?;
    let dh = usize::try_from(target_h).ok()?;

    let src_y_len = sw.checked_mul(sh)?;
    let src_uv_len = (sw / 2).checked_mul(sh / 2)?;
    let dst_y_len = dw.checked_mul(dh)?;
    let dst_uv_len = (dw / 2).checked_mul(dh / 2)?;
    let dst_total = dst_y_len.checked_add(dst_uv_len.checked_mul(2)?)?;

    let mut out = vec![0u8; dst_total];
    scale_plane_nearest(
        &frame.data[..src_y_len],
        sw,
        sh,
        &mut out[..dst_y_len],
        dw,
        dh,
    );
    scale_plane_nearest(
        &frame.data[src_y_len..src_y_len + src_uv_len],
        sw / 2,
        sh / 2,
        &mut out[dst_y_len..dst_y_len + dst_uv_len],
        dw / 2,
        dh / 2,
    );
    scale_plane_nearest(
        &frame.data[src_y_len + src_uv_len..src_expected],
        sw / 2,
        sh / 2,
        &mut out[dst_y_len + dst_uv_len..dst_total],
        dw / 2,
        dh / 2,
    );

    Some(I420Frame {
        width: target_w,
        height: target_h,
        data: out,
        timestamp_ms: frame.timestamp_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscales_through_720p_480p_360p_and_recovers_on_low_load() {
        let mut ctrl = AdaptivePresetController::new();
        assert_eq!(ctrl.current_tier(), SOFTWARE_VIDEO_PRESETS[0]);
        assert!(!ctrl.should_skip_frame(1, DEFAULT_VIDEO_FPS));

        // 15 consecutive overloaded frames step down 720p/24 -> 480p/15.
        let mut transitioned = None;
        for _ in 0..DOWNSCALE_STREAK {
            transitioned = ctrl.observe_encode_duration_ms(40);
        }
        assert_eq!(transitioned, Some(SOFTWARE_VIDEO_PRESETS[1]));
        let kept_of_24 = (0..u64::from(DEFAULT_VIDEO_FPS))
            .filter(|&idx| !ctrl.should_skip_frame(idx, DEFAULT_VIDEO_FPS))
            .count();
        assert_eq!(kept_of_24, 15);

        // 15 consecutive overloaded frames at 15 fps budget (~66 ms) step down 480p/15 -> 360p/15.
        let mut transitioned = None;
        for _ in 0..DOWNSCALE_STREAK {
            transitioned = ctrl.observe_encode_duration_ms(60);
        }
        assert_eq!(transitioned, Some(SOFTWARE_VIDEO_PRESETS[2]));

        // Sustained low load steps back up 360p/15 -> 480p/15.
        let mut recovered = None;
        for _ in 0..UPSCALE_STREAK {
            recovered = ctrl.observe_encode_duration_ms(5);
        }
        assert_eq!(recovered, Some(SOFTWARE_VIDEO_PRESETS[1]));
    }

    #[test]
    fn downscale_i420_produces_expected_plane_size_and_preserves_luma() {
        let src = I420Frame::black(1280, 720, 42);
        let dst = downscale_i420(&src, 640, 360);
        assert!(dst.is_some());
        if let Some(frame) = dst {
            assert_eq!(frame.width, 640);
            assert_eq!(frame.height, 360);
            assert_eq!(frame.timestamp_ms, 42);
            assert_eq!(frame.data.len(), I420Frame::expected_len(640, 360));
            assert_eq!(frame.data[0], 16);
        }
        assert!(downscale_i420(&src, 641, 360).is_none());
    }

    #[test]
    fn fit_within_tier_even_preserves_aspect_ratio_without_upscaling() {
        // 16:9 height-constrained to 480p -> 853.33 rounded down to even 852x480
        assert_eq!(fit_within_tier_even(1920, 1080, 854, 480), (852, 480));
        // 16:10 height-constrained to 480p -> 768x480 (no distortion)
        assert_eq!(fit_within_tier_even(1280, 800, 854, 480), (768, 480));
        // Portrait 9:16 height-constrained to 480p -> 270x480 (even)
        assert_eq!(fit_within_tier_even(1080, 1920, 854, 480), (270, 480));
        // Smaller inputs are never upscaled
        assert_eq!(fit_within_tier_even(640, 480, 854, 480), (640, 480));
    }
}
