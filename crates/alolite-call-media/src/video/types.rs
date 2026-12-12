use anyhow::Result;

use super::constants::{
    MAX_VIDEO_FRAME_DIM, MAX_VIDEO_WIRE_H264_BYTES, VIDEO_WIRE_FLAG_KEYFRAME,
    VIDEO_WIRE_HEADER_LEN, VIDEO_WIRE_MAGIC, VIDEO_WIRE_VERSION,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum VideoPixelFormat {
    I420 = 0,
    Nv12 = 1,
}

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

/// Raw YUV 4:2:0 video frame supporting both planar `I420` and semi-planar `NV12`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub format: VideoPixelFormat,
    pub data: Vec<u8>,
    pub timestamp_ms: u64,
}

impl VideoFrame {
    #[must_use]
    pub fn from_i420(frame: I420Frame) -> Self {
        Self {
            width: frame.width,
            height: frame.height,
            format: VideoPixelFormat::I420,
            data: frame.data,
            timestamp_ms: frame.timestamp_ms,
        }
    }

    #[must_use]
    pub fn expected_len(width: u32, height: u32) -> usize {
        I420Frame::expected_len(width, height)
    }

    #[must_use]
    pub fn into_i420(self) -> Option<I420Frame> {
        match self.format {
            VideoPixelFormat::I420 => Some(I420Frame {
                width: self.width,
                height: self.height,
                data: self.data,
                timestamp_ms: self.timestamp_ms,
            }),
            VideoPixelFormat::Nv12 => super::mf_h264::nv12_to_i420_frame(
                &self.data,
                self.width,
                self.height,
                self.timestamp_ms,
            ),
        }
    }

    #[must_use]
    pub fn to_i420(&self) -> Option<I420Frame> {
        match self.format {
            VideoPixelFormat::I420 => Some(I420Frame {
                width: self.width,
                height: self.height,
                data: self.data.clone(),
                timestamp_ms: self.timestamp_ms,
            }),
            VideoPixelFormat::Nv12 => super::mf_h264::nv12_to_i420_frame(
                &self.data,
                self.width,
                self.height,
                self.timestamp_ms,
            ),
        }
    }

    #[must_use]
    pub fn to_nv12_bytes(&self) -> Option<Vec<u8>> {
        match self.format {
            VideoPixelFormat::Nv12 => {
                let needed = Self::expected_len(self.width, self.height);
                if self.width == 0
                    || self.height == 0
                    || !self.width.is_multiple_of(2)
                    || !self.height.is_multiple_of(2)
                    || self.data.len() < needed
                {
                    return None;
                }
                Some(self.data[..needed].to_vec())
            }
            VideoPixelFormat::I420 => {
                let i420 = I420Frame {
                    width: self.width,
                    height: self.height,
                    data: self.data.clone(),
                    timestamp_ms: self.timestamp_ms,
                };
                super::mf_h264::i420_to_nv12(&i420)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum VideoWireStream {
    Remote = 0,
    Local = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum VideoWireFormat {
    I420 = 0,
    Nv12 = 1,
    H264AnnexB = 2,
}

/// 16-byte little-endian header prefixed to every binary video frame pushed over Tauri IPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoWireHeader {
    pub stream: VideoWireStream,
    pub format: VideoWireFormat,
    pub is_keyframe: bool,
    pub width: u16,
    pub height: u16,
    pub timestamp_ms: u32,
}

impl VideoWireHeader {
    #[must_use]
    pub fn encode(self) -> [u8; VIDEO_WIRE_HEADER_LEN] {
        let mut buf = [0u8; VIDEO_WIRE_HEADER_LEN];
        buf[0..2].copy_from_slice(&VIDEO_WIRE_MAGIC);
        buf[2] = VIDEO_WIRE_VERSION;
        buf[3] = self.stream as u8;
        buf[4] = self.format as u8;
        buf[5] = if self.is_keyframe {
            VIDEO_WIRE_FLAG_KEYFRAME
        } else {
            0
        };
        buf[6..8].copy_from_slice(&self.width.to_le_bytes());
        buf[8..10].copy_from_slice(&self.height.to_le_bytes());
        buf[10..14].copy_from_slice(&self.timestamp_ms.to_le_bytes());
        buf[14..16].copy_from_slice(&0u16.to_le_bytes());
        buf
    }

    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<(Self, &[u8])> {
        if bytes.len() < VIDEO_WIRE_HEADER_LEN {
            return None;
        }
        if bytes[0..2] != VIDEO_WIRE_MAGIC || bytes[2] != VIDEO_WIRE_VERSION {
            return None;
        }
        let stream = match bytes[3] {
            0 => VideoWireStream::Remote,
            1 => VideoWireStream::Local,
            _ => return None,
        };
        let format = match bytes[4] {
            0 => VideoWireFormat::I420,
            1 => VideoWireFormat::Nv12,
            2 => VideoWireFormat::H264AnnexB,
            _ => return None,
        };
        let is_keyframe = (bytes[5] & VIDEO_WIRE_FLAG_KEYFRAME) != 0;
        let width = u16::from_le_bytes([bytes[6], bytes[7]]);
        let height = u16::from_le_bytes([bytes[8], bytes[9]]);
        let timestamp_ms = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]);
        let payload = &bytes[VIDEO_WIRE_HEADER_LEN..];

        match format {
            VideoWireFormat::I420 | VideoWireFormat::Nv12 => {
                let w = u32::from(width);
                let h = u32::from(height);
                if w == 0
                    || h == 0
                    || w > MAX_VIDEO_FRAME_DIM
                    || h > MAX_VIDEO_FRAME_DIM
                    || !w.is_multiple_of(2)
                    || !h.is_multiple_of(2)
                {
                    return None;
                }
                let expected = I420Frame::expected_len(w, h);
                if payload.len() != expected {
                    return None;
                }
            }
            VideoWireFormat::H264AnnexB => {
                if u32::from(width) > MAX_VIDEO_FRAME_DIM
                    || u32::from(height) > MAX_VIDEO_FRAME_DIM
                    || payload.is_empty()
                    || payload.len() > MAX_VIDEO_WIRE_H264_BYTES
                {
                    return None;
                }
            }
        }

        Some((
            Self {
                stream,
                format,
                is_keyframe,
                width,
                height,
                timestamp_ms,
            },
            payload,
        ))
    }
}

/// Encodes a validated binary video wire frame (`16-byte LE header + payload`).
#[must_use]
pub fn encode_video_wire_frame(header: VideoWireHeader, payload: &[u8]) -> Option<Vec<u8>> {
    match header.format {
        VideoWireFormat::I420 | VideoWireFormat::Nv12 => {
            let w = u32::from(header.width);
            let h = u32::from(header.height);
            if w == 0
                || h == 0
                || w > MAX_VIDEO_FRAME_DIM
                || h > MAX_VIDEO_FRAME_DIM
                || !w.is_multiple_of(2)
                || !h.is_multiple_of(2)
            {
                return None;
            }
            let expected = I420Frame::expected_len(w, h);
            if payload.len() < expected {
                return None;
            }
            let mut out = Vec::with_capacity(VIDEO_WIRE_HEADER_LEN + expected);
            out.extend_from_slice(&header.encode());
            out.extend_from_slice(&payload[..expected]);
            Some(out)
        }
        VideoWireFormat::H264AnnexB => {
            if u32::from(header.width) > MAX_VIDEO_FRAME_DIM
                || u32::from(header.height) > MAX_VIDEO_FRAME_DIM
                || payload.is_empty()
                || payload.len() > MAX_VIDEO_WIRE_H264_BYTES
            {
                return None;
            }
            let mut out = Vec::with_capacity(VIDEO_WIRE_HEADER_LEN + payload.len());
            out.extend_from_slice(&header.encode());
            out.extend_from_slice(payload);
            Some(out)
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
    fn encode_frame(&mut self, frame: &VideoFrame) -> Result<Option<EncodedVideoFrame>> {
        let Some(i420) = frame.to_i420() else {
            return Ok(None);
        };
        self.encode_i420(&i420)
    }
    fn force_keyframe(&mut self);
    fn set_bitrate(&mut self, _bitrate_bps: u32) {}
    fn backend_name(&self) -> &'static str {
        "unknown"
    }
}

pub trait VideoDecoderBackend: Send {
    fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>>;
    fn decode_annex_b_frame(&mut self, annex_b: &[u8]) -> Result<Option<VideoFrame>> {
        Ok(self.decode_annex_b(annex_b)?.map(VideoFrame::from_i420))
    }
    fn backend_name(&self) -> &'static str {
        "unknown"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CameraDeviceInfo {
    pub id: String,
    pub name: String,
}

pub trait CameraBackend: Send {
    fn read_i420_frame(&mut self) -> Result<Option<I420Frame>>;
    fn read_frame(&mut self) -> Result<Option<VideoFrame>> {
        Ok(self.read_i420_frame()?.map(VideoFrame::from_i420))
    }
}
