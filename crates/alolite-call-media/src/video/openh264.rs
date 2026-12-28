#![cfg(alolite_call_native)]

use std::ffi::c_int;

use anyhow::{bail, Result};

use super::types::{EncodedVideoFrame, I420Frame, VideoDecoderBackend, VideoEncoderBackend};

#[repr(C)]
struct AloliteH264Encoder {
    _private: [u8; 0],
}

#[repr(C)]
struct AloliteH264Decoder {
    _private: [u8; 0],
}

extern "C" {
    fn alolite_openh264_available() -> c_int;
    fn alolite_h264_encoder_create(
        width: c_int,
        height: c_int,
        bitrate_bps: c_int,
        fps: c_int,
    ) -> *mut AloliteH264Encoder;
    fn alolite_h264_encoder_destroy(enc: *mut AloliteH264Encoder);
    fn alolite_h264_encoder_force_keyframe(enc: *mut AloliteH264Encoder);
    fn alolite_h264_encoder_encode(
        enc: *mut AloliteH264Encoder,
        i420_data: *const u8,
        i420_len: c_int,
        out_buf: *mut u8,
        out_cap: c_int,
        out_is_keyframe: *mut c_int,
    ) -> c_int;
    fn alolite_h264_decoder_create() -> *mut AloliteH264Decoder;
    fn alolite_h264_decoder_destroy(dec: *mut AloliteH264Decoder);
    fn alolite_h264_decoder_decode(
        dec: *mut AloliteH264Decoder,
        annex_b: *const u8,
        annex_b_len: c_int,
        out_i420: *mut u8,
        out_cap: c_int,
        out_width: *mut c_int,
        out_height: *mut c_int,
    ) -> c_int;
}

#[must_use]
pub fn is_openh264_available() -> bool {
    // SAFETY: side-effect-free capability check returning 0 or 1.
    unsafe { alolite_openh264_available() == 1 }
}

extern "C" {
    fn alolite_h264_encoder_set_bitrate(enc: *mut AloliteH264Encoder, bitrate_bps: c_int) -> c_int;
}

pub struct OpenH264Encoder {
    raw: *mut AloliteH264Encoder,
    width: u32,
    height: u32,
    scratch: Vec<u8>,
}

// SAFETY: OpenH264 encoder instance is owned exclusively and only accessed via `&mut self`.
unsafe impl Send for OpenH264Encoder {}

impl OpenH264Encoder {
    pub fn new(width: u32, height: u32, bitrate_bps: u32, fps: u32) -> Result<Self> {
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || fps == 0
        {
            bail!("invalid OpenH264 encoder dimensions {width}x{height}@{fps}");
        }
        // SAFETY: width, height, bitrate_bps, and fps are validated positive/even above.
        let raw = unsafe {
            alolite_h264_encoder_create(
                c_int::try_from(width)?,
                c_int::try_from(height)?,
                c_int::try_from(bitrate_bps.max(1))?,
                c_int::try_from(fps)?,
            )
        };
        if raw.is_null() {
            bail!("OpenH264 encoder unavailable or initialization failed");
        }
        Ok(Self {
            raw,
            width,
            height,
            scratch: vec![0u8; 512 * 1024],
        })
    }
}

impl Drop for OpenH264Encoder {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was created by `alolite_h264_encoder_create`.
            unsafe { alolite_h264_encoder_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

impl VideoEncoderBackend for OpenH264Encoder {
    fn encode_i420(&mut self, frame: &I420Frame) -> Result<Option<EncodedVideoFrame>> {
        if frame.width != self.width || frame.height != self.height {
            bail!(
                "OpenH264 encoder expected {}x{}, got {}x{}",
                self.width,
                self.height,
                frame.width,
                frame.height
            );
        }
        if frame.data.len() < I420Frame::expected_len(self.width, self.height) {
            bail!("I420 frame buffer smaller than expected");
        }
        let mut is_key: c_int = 0;
        loop {
            // SAFETY: `self.raw` is non-null and input/output slice lengths are passed accurately.
            let len = unsafe {
                alolite_h264_encoder_encode(
                    self.raw,
                    frame.data.as_ptr(),
                    c_int::try_from(frame.data.len())?,
                    self.scratch.as_mut_ptr(),
                    c_int::try_from(self.scratch.len())?,
                    &raw mut is_key,
                )
            };
            if len == -2 && self.scratch.len() < 4 * 1024 * 1024 {
                self.scratch.resize(self.scratch.len() * 2, 0);
                continue;
            }
            if len < 0 {
                bail!("OpenH264 encode failed");
            }
            if len == 0 {
                return Ok(None);
            }
            let n = usize::try_from(len)?;
            return Ok(Some(EncodedVideoFrame {
                is_keyframe: is_key != 0,
                annex_b: self.scratch[..n].to_vec(),
            }));
        }
    }

    fn force_keyframe(&mut self) {
        // SAFETY: `self.raw` is valid for `&mut self`.
        unsafe { alolite_h264_encoder_force_keyframe(self.raw) };
    }

    fn set_bitrate(&mut self, bitrate_bps: u32) {
        if let Ok(br) = c_int::try_from(bitrate_bps.max(1)) {
            // SAFETY: `self.raw` is valid for `&mut self` and `br` is positive.
            let _ = unsafe { alolite_h264_encoder_set_bitrate(self.raw, br) };
        }
    }
}

pub struct OpenH264Decoder {
    raw: *mut AloliteH264Decoder,
    scratch: Vec<u8>,
}

// SAFETY: OpenH264 decoder instance is owned exclusively and only accessed via `&mut self`.
unsafe impl Send for OpenH264Decoder {}

impl OpenH264Decoder {
    pub fn new() -> Result<Self> {
        // SAFETY: allocates and initializes OpenH264 decoder handle.
        let raw = unsafe { alolite_h264_decoder_create() };
        if raw.is_null() {
            bail!("OpenH264 decoder unavailable or initialization failed");
        }
        Ok(Self {
            raw,
            scratch: vec![0u8; 1920 * 1080 * 3 / 2],
        })
    }
}

impl Drop for OpenH264Decoder {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was created by `alolite_h264_decoder_create`.
            unsafe { alolite_h264_decoder_destroy(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

impl VideoDecoderBackend for OpenH264Decoder {
    fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>> {
        if annex_b.is_empty() {
            return Ok(None);
        }
        let mut w: c_int = 0;
        let mut h: c_int = 0;
        // SAFETY: `self.raw` is non-null and input/output slice lengths and out-ptrs are valid.
        let len = unsafe {
            alolite_h264_decoder_decode(
                self.raw,
                annex_b.as_ptr(),
                c_int::try_from(annex_b.len())?,
                self.scratch.as_mut_ptr(),
                c_int::try_from(self.scratch.len())?,
                &raw mut w,
                &raw mut h,
            )
        };
        if len == -2 && w > 0 && h > 0 && w <= 3840 && h <= 2160 {
            let needed = I420Frame::expected_len(u32::try_from(w)?, u32::try_from(h)?);
            if needed > self.scratch.len() {
                self.scratch.resize(needed, 0);
                // SAFETY: `self.raw` is non-null and resized `scratch` fits `w * h * 3 / 2`.
                let retry = unsafe {
                    alolite_h264_decoder_decode(
                        self.raw,
                        annex_b.as_ptr(),
                        c_int::try_from(annex_b.len())?,
                        self.scratch.as_mut_ptr(),
                        c_int::try_from(self.scratch.len())?,
                        &raw mut w,
                        &raw mut h,
                    )
                };
                if retry > 0 {
                    let n = usize::try_from(retry)?;
                    return Ok(Some(I420Frame {
                        width: u32::try_from(w)?,
                        height: u32::try_from(h)?,
                        data: self.scratch[..n].to_vec(),
                        timestamp_ms: 0,
                    }));
                }
            }
        }
        if len < 0 {
            bail!("OpenH264 decode failed");
        }
        if len == 0 || w <= 0 || h <= 0 {
            return Ok(None);
        }
        let n = usize::try_from(len)?;
        Ok(Some(I420Frame {
            width: u32::try_from(w)?,
            height: u32::try_from(h)?,
            data: self.scratch[..n].to_vec(),
            timestamp_ms: 0,
        }))
    }
}
