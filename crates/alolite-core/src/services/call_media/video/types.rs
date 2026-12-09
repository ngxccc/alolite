use anyhow::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct I420Frame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    pub timestamp_ms: u64,
}

impl I420Frame {
    #[must_use]
    pub fn expected_len(width: u32, height: u32) -> usize {
        let y = (width as usize).saturating_mul(height as usize);
        let uv = (width as usize / 2).saturating_mul(height as usize / 2);
        y.saturating_add(uv.saturating_mul(2))
    }

    #[must_use]
    pub fn black(width: u32, height: u32, timestamp_ms: u64) -> Self {
        let y_len = (width as usize).saturating_mul(height as usize);
        let total = Self::expected_len(width, height);
        let mut data = vec![128u8; total];
        if y_len <= data.len() {
            data[..y_len].fill(16);
        }
        Self {
            width,
            height,
            data,
            timestamp_ms,
        }
    }
}

/// Maximum frame width or height accepted for RGBA IPC conversion (1080p cap).
pub const MAX_VIDEO_FRAME_DIM: u32 = 1920;

/// Converts a planar `I420` (`YUV420p`) frame into tightly packed `RGBA8` bytes (BT.601).
///
/// Rejects zero, odd, or oversized (`> MAX_VIDEO_FRAME_DIM`) dimensions to prevent
/// chroma misindexing and unbounded RGBA/Base64 allocations over IPC.
#[must_use]
pub fn i420_to_rgba(frame: &I420Frame) -> Option<Vec<u8>> {
    if frame.width == 0
        || frame.height == 0
        || frame.width > MAX_VIDEO_FRAME_DIM
        || frame.height > MAX_VIDEO_FRAME_DIM
        || !frame.width.is_multiple_of(2)
        || !frame.height.is_multiple_of(2)
    {
        return None;
    }
    let w = usize::try_from(frame.width).ok()?;
    let h = usize::try_from(frame.height).ok()?;
    let y_len = w.checked_mul(h)?;
    let cw = w / 2;
    let ch = h / 2;
    let uv_len = cw.checked_mul(ch)?;
    let needed = y_len.checked_add(uv_len.checked_mul(2)?)?;
    if frame.data.len() < needed {
        return None;
    }
    let y_plane = &frame.data[..y_len];
    let u_plane = &frame.data[y_len..y_len + uv_len];
    let v_plane = &frame.data[y_len + uv_len..needed];

    let mut rgba = vec![255u8; y_len.checked_mul(4)?];
    for row in 0..h {
        let uv_row = row / 2;
        for col in 0..w {
            let y = i32::from(y_plane[row * w + col]);
            let uv_idx = uv_row * cw + (col / 2);
            let u = i32::from(u_plane[uv_idx]) - 128;
            let v = i32::from(v_plane[uv_idx]) - 128;
            let c = y - 16;
            let r = ((298 * c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            let g = ((298 * c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            let b = ((298 * c + 516 * u + 128) >> 8).clamp(0, 255) as u8;
            let out_idx = (row * w + col) * 4;
            rgba[out_idx] = r;
            rgba[out_idx + 1] = g;
            rgba[out_idx + 2] = b;
        }
    }
    Some(rgba)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedVideoFrame {
    pub is_keyframe: bool,
    pub annex_b: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledVideoFrame {
    pub key: bool,
    pub data: Vec<u8>,
    pub ts: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VideoAssemblerStats {
    pub frames: u64,
    pub dropped: u64,
    pub keys: u64,
    pub gaps: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoRtpPacket {
    pub ts: u32,
    pub pt: u8,
    pub marker: bool,
    pub payload: Vec<u8>,
    pub seq: u16,
    pub roc: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoQualityTier {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub target_bitrate_bps: u32,
}

pub trait VideoEncoderBackend: Send {
    fn encode_i420(&mut self, frame: &I420Frame) -> Result<Option<EncodedVideoFrame>>;
    fn force_keyframe(&mut self);
    fn set_bitrate(&mut self, _bitrate_bps: u32) {}
}

pub trait VideoDecoderBackend: Send {
    fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>>;
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
pub struct CameraDeviceInfo {
    pub id: String,
    pub name: String,
}

pub trait CameraBackend: Send {
    fn read_i420_frame(&mut self) -> Result<Option<I420Frame>>;
}
