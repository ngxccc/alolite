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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraDeviceInfo {
    pub id: String,
    pub name: String,
}

pub trait CameraBackend: Send {
    fn read_i420_frame(&mut self) -> Result<Option<I420Frame>>;
}
