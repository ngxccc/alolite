//! Windows Media Foundation H.264 encoder & decoder MFTs (`CMSH264EncoderMFT` / `CMSH264DecoderMFT`),
//! plus cross-platform I420 <-> NV12 conversion and Annex-B keyframe helpers.

use super::nal_units;
use super::types::I420Frame;

/// Convert a planar [`I420Frame`] into tightly packed NV12 (`Y` plane followed by interleaved `UV`).
#[must_use]
pub fn i420_to_nv12(frame: &I420Frame) -> Option<Vec<u8>> {
    if frame.width == 0
        || frame.height == 0
        || !frame.width.is_multiple_of(2)
        || !frame.height.is_multiple_of(2)
    {
        return None;
    }
    let w = usize::try_from(frame.width).ok()?;
    let h = usize::try_from(frame.height).ok()?;
    let y_len = w.checked_mul(h)?;
    let uv_len = (w / 2).checked_mul(h / 2)?;
    let needed = y_len.checked_add(uv_len.checked_mul(2)?)?;
    if frame.data.len() < needed {
        return None;
    }

    let mut nv12 = vec![0u8; needed];
    nv12[..y_len].copy_from_slice(&frame.data[..y_len]);

    let u_src = &frame.data[y_len..y_len + uv_len];
    let v_src = &frame.data[y_len + uv_len..needed];
    let uv_dst = &mut nv12[y_len..needed];
    for (idx, dst_pair) in uv_dst.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        dst_pair[0] = u_src[idx];
        dst_pair[1] = v_src[idx];
    }

    Some(nv12)
}

/// Convert a tightly packed NV12 buffer into a planar [`I420Frame`].
#[must_use]
pub fn nv12_to_i420_frame(
    nv12: &[u8],
    width: u32,
    height: u32,
    timestamp_ms: u64,
) -> Option<I420Frame> {
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return None;
    }
    let w = usize::try_from(width).ok()?;
    let h = usize::try_from(height).ok()?;
    let y_len = w.checked_mul(h)?;
    let uv_len = (w / 2).checked_mul(h / 2)?;
    let needed = y_len.checked_add(uv_len.checked_mul(2)?)?;
    if nv12.len() < needed {
        return None;
    }

    let mut data = vec![0u8; needed];
    data[..y_len].copy_from_slice(&nv12[..y_len]);

    let uv_src = &nv12[y_len..needed];
    let (u_dst, v_dst) = data[y_len..].split_at_mut(uv_len);
    for (idx, pair) in uv_src.as_chunks::<2>().0.iter().enumerate() {
        u_dst[idx] = pair[0];
        v_dst[idx] = pair[1];
    }

    Some(I420Frame {
        width,
        height,
        data,
        timestamp_ms,
    })
}

/// Returns `true` if the Annex-B H.264 bitstream contains an IDR slice (NAL type 5) or SPS (NAL type 7).
#[must_use]
pub fn is_annex_b_keyframe(annex_b: &[u8]) -> bool {
    nal_units(annex_b)
        .into_iter()
        .any(|nal| !nal.is_empty() && matches!(nal[0] & 0x1f, 5 | 7))
}

#[cfg(target_os = "windows")]
mod win_impl {
    use std::mem::ManuallyDrop;

    use anyhow::{bail, Context, Result};
    use windows::core::{GUID, HRESULT};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;

    /// `MF_E_TRANSFORM_NEED_MORE_INPUT` (`0xC00D6D72`).
    const MF_E_TRANSFORM_NEED_MORE_INPUT: HRESULT = HRESULT(0xC00D_6D72_u32 as i32);
    /// `MF_E_TRANSFORM_STREAM_CHANGE` (`0xC00D6D61`).
    const MF_E_TRANSFORM_STREAM_CHANGE: HRESULT = HRESULT(0xC00D_6D61_u32 as i32);
    use windows::Win32::Media::MediaFoundation::{
        eAVEncH264VProfile_Base, IMFSample, IMFTransform, MFCreateMediaType, MFCreateMemoryBuffer,
        MFCreateSample, MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_H264,
        MFVideoFormat_I420, MFVideoFormat_NV12, MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET,
        MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MF_API_VERSION,
        MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
        MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };

    use super::{i420_to_nv12, is_annex_b_keyframe, nv12_to_i420_frame};
    use crate::services::call_media::video::constants::{
        DEFAULT_VIDEO_HEIGHT, DEFAULT_VIDEO_WIDTH,
    };
    use crate::services::call_media::video::types::{
        EncodedVideoFrame, I420Frame, VideoDecoderBackend, VideoEncoderBackend,
    };

    /// Built-in Windows Media Foundation H.264 encoder MFT (`CLSID_CMSH264EncoderMFT`).
    const CLSID_CMS_H264_ENCODER_MFT: GUID =
        GUID::from_u128(0x6ca50344_051a_4ded_9779_a43305165e35);

    /// Built-in Windows Media Foundation H.264 decoder MFT (`CLSID_CMSH264DecoderMFT`).
    const CLSID_CMS_H264_DECODER_MFT: GUID =
        GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);

    const fn pack_u64(high: u32, low: u32) -> u64 {
        ((high as u64) << 32) | (low as u64)
    }

    const fn unpack_u64(value: u64) -> (u32, u32) {
        ((value >> 32) as u32, value as u32)
    }

    struct ComThreadGuard {
        initialized: bool,
    }

    impl ComThreadGuard {
        fn init() -> Result<Self> {
            // SAFETY: initializes COM MTA for the current thread.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Ok(Self { initialized: true })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self { initialized: false })
            } else {
                hr.ok().context("CoInitializeEx failed")?;
                Ok(Self { initialized: false })
            }
        }
    }

    impl Drop for ComThreadGuard {
        fn drop(&mut self) {
            if self.initialized {
                // SAFETY: balances `CoInitializeEx` on the same thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    thread_local! {
        static THREAD_COM_MTA: std::cell::OnceCell<ComThreadGuard> = const { std::cell::OnceCell::new() };
    }

    fn ensure_thread_com_mta() -> Result<()> {
        THREAD_COM_MTA.with(|cell| {
            if cell.get().is_some() {
                return Ok(());
            }
            let guard = ComThreadGuard::init()?;
            let _ = cell.set(guard);
            Ok(())
        })
    }

    /// Process-wide ref-counted Media Foundation session guard.
    ///
    /// Must be declared AFTER any `IMFTransform` fields in owning structs so COM
    /// objects are released before `MFShutdown()` runs.
    struct MfSessionGuard;

    impl MfSessionGuard {
        fn init() -> Result<Self> {
            ensure_thread_com_mta()?;
            // SAFETY: ref-counted Media Foundation initialization.
            unsafe { MFStartup(MF_API_VERSION, MFSTARTUP_NOSOCKET) }.context("MFStartup failed")?;
            Ok(Self)
        }
    }

    impl Drop for MfSessionGuard {
        fn drop(&mut self) {
            // SAFETY: balances `MFStartup` in `MfSessionGuard::init`.
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort Media Foundation shutdown on guard drop"
            )]
            let _ = unsafe { MFShutdown() };
        }
    }

    struct SendTransform(IMFTransform);

    // SAFETY: `IMFTransform` is instantiated in COM MTA (`COINIT_MULTITHREADED`) and
    // accessed exclusively via `&mut self` on `MfH264Encoder` / `MfH264Decoder`.
    unsafe impl Send for SendTransform {}

    fn create_sample_from_bytes(
        bytes: &[u8],
        sample_time_100ns: i64,
        sample_duration_100ns: i64,
    ) -> Result<IMFSample> {
        let len = u32::try_from(bytes.len()).context("MF sample buffer exceeds u32::MAX")?;
        // SAFETY: allocates an `IMFSample` and contiguous `IMFMediaBuffer` and copies `bytes`.
        let sample = unsafe { MFCreateSample() }.context("MFCreateSample failed")?;
        let buffer =
            unsafe { MFCreateMemoryBuffer(len.max(1)) }.context("MFCreateMemoryBuffer failed")?;
        let mut dst_ptr: *mut u8 = std::ptr::null_mut();
        unsafe { buffer.Lock(&mut dst_ptr, None, None) }.context("IMFMediaBuffer::Lock failed")?;
        if !dst_ptr.is_null() && !bytes.is_empty() {
            // SAFETY: `dst_ptr` points to at least `bytes.len()` writable bytes until `Unlock`.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst_ptr, bytes.len());
            }
        }
        unsafe { buffer.Unlock() }.context("IMFMediaBuffer::Unlock failed")?;
        unsafe { buffer.SetCurrentLength(len) }.context("SetCurrentLength failed")?;
        unsafe { sample.AddBuffer(&buffer) }.context("IMFSample::AddBuffer failed")?;
        unsafe { sample.SetSampleTime(sample_time_100ns) }.context("SetSampleTime failed")?;
        unsafe { sample.SetSampleDuration(sample_duration_100ns) }
            .context("SetSampleDuration failed")?;
        Ok(sample)
    }

    fn read_sample_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
        // SAFETY: converts sample to a single contiguous buffer, locks, copies, and unlocks.
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }
            .context("ConvertToContiguousBuffer failed")?;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut len = 0u32;
        unsafe { buffer.Lock(&mut ptr, None, Some(&mut len)) }
            .context("IMFMediaBuffer::Lock failed")?;
        let out = if !ptr.is_null() && len > 0 {
            // SAFETY: `ptr` is valid for `len` bytes until `Unlock`.
            unsafe { std::slice::from_raw_parts(ptr, len as usize) }.to_vec()
        } else {
            Vec::new()
        };
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort IMFMediaBuffer unlock"
        )]
        let _ = unsafe { buffer.Unlock() };
        Ok(out)
    }

    fn alloc_output_sample_if_needed(mft: &IMFTransform) -> Result<Option<IMFSample>> {
        // SAFETY: queries stream allocation requirements for output stream 0.
        let info = unsafe { mft.GetOutputStreamInfo(0) }.context("GetOutputStreamInfo failed")?;
        let mft_provides = (info.dwFlags
            & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32
                | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32))
            != 0;
        if mft_provides {
            return Ok(None);
        }
        let alloc_size = info.cbSize.max(256 * 1024);
        // SAFETY: allocates an output `IMFSample` with a writable memory buffer.
        let sample = unsafe { MFCreateSample() }.context("MFCreateSample failed")?;
        let buffer =
            unsafe { MFCreateMemoryBuffer(alloc_size) }.context("MFCreateMemoryBuffer failed")?;
        unsafe { sample.AddBuffer(&buffer) }.context("AddBuffer failed")?;
        Ok(Some(sample))
    }

    /// Windows Media Foundation H.264 encoder backend (`CMSH264EncoderMFT`).
    pub struct MfH264Encoder {
        mft: SendTransform,
        _guard: MfSessionGuard,
        width: u32,
        height: u32,
        fps: u32,
        frame_index: u64,
        force_key: bool,
    }

    impl MfH264Encoder {
        pub fn new(width: u32, height: u32, bitrate_bps: u32, fps: u32) -> Result<Self> {
            if width == 0
                || height == 0
                || !width.is_multiple_of(2)
                || !height.is_multiple_of(2)
                || fps == 0
            {
                bail!("invalid MF H.264 encoder dimensions {width}x{height}@{fps}");
            }
            let guard = MfSessionGuard::init()?;
            // SAFETY: instantiates the built-in Windows H.264 encoder MFT.
            let mft: IMFTransform = unsafe {
                CoCreateInstance(&CLSID_CMS_H264_ENCODER_MFT, None, CLSCTX_INPROC_SERVER)
            }
            .context("CoCreateInstance(CMSH264EncoderMFT) failed")?;

            // Configure output type (H.264 Baseline profile).
            // SAFETY: creates and configures `IMFMediaType` for H.264 output.
            let out_type = unsafe { MFCreateMediaType() }.context("MFCreateMediaType failed")?;
            unsafe {
                out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps.max(100_000))?;
                out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height))?;
                out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))?;
                out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
                mft.SetOutputType(0, Some(&out_type), 0)?;
            }

            // Configure input type (NV12).
            // SAFETY: creates and configures `IMFMediaType` for NV12 input.
            let in_type = unsafe { MFCreateMediaType() }.context("MFCreateMediaType failed")?;
            unsafe {
                in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height))?;
                in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))?;
                mft.SetInputType(0, Some(&in_type), 0)?;
                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            }

            Ok(Self {
                mft: SendTransform(mft),
                _guard: guard,
                width,
                height,
                fps,
                frame_index: 0,
                force_key: true,
            })
        }
    }

    impl VideoEncoderBackend for MfH264Encoder {
        fn encode_i420(&mut self, frame: &I420Frame) -> Result<Option<EncodedVideoFrame>> {
            if frame.width != self.width || frame.height != self.height {
                bail!(
                    "MF H.264 encoder expects {}x{}, got {}x{}",
                    self.width,
                    self.height,
                    frame.width,
                    frame.height
                );
            }
            let Some(nv12) = i420_to_nv12(frame) else {
                bail!("invalid I420 frame buffer for MF H.264 encoder");
            };

            if self.force_key {
                // SAFETY: flushing the H.264 MFT forces the next encoded access unit to start with SPS/PPS + IDR.
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort flush before forced keyframe"
                )]
                let _ = unsafe { self.mft.0.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0) };
                self.force_key = false;
            }

            let duration_100ns = 10_000_000i64 / i64::from(self.fps.max(1));
            let sample_time = (self.frame_index as i64).saturating_mul(duration_100ns);
            self.frame_index = self.frame_index.saturating_add(1);

            let in_sample = create_sample_from_bytes(&nv12, sample_time, duration_100ns)?;
            // SAFETY: submits valid NV12 input sample to stream 0.
            unsafe { self.mft.0.ProcessInput(0, &in_sample, 0) }
                .context("MF H.264 ProcessInput failed")?;

            let mut out_buf = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(alloc_output_sample_if_needed(&self.mft.0)?),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            // SAFETY: polls encoded H.264 output sample from stream 0.
            let res = unsafe { self.mft.0.ProcessOutput(0, &mut out_buf, &mut status) };

            let [mut out_slot] = out_buf;
            // SAFETY: always reclaim COM pointers from `ManuallyDrop` slots to avoid leaks.
            let out_sample = unsafe { ManuallyDrop::take(&mut out_slot.pSample) };
            let _events = unsafe { ManuallyDrop::take(&mut out_slot.pEvents) };

            match res {
                Ok(()) => {
                    let Some(sample) = out_sample else {
                        return Ok(None);
                    };
                    let annex_b = read_sample_bytes(&sample)?;
                    if annex_b.is_empty() {
                        return Ok(None);
                    }
                    let is_keyframe = is_annex_b_keyframe(&annex_b);
                    Ok(Some(EncodedVideoFrame {
                        is_keyframe,
                        annex_b,
                    }))
                }
                Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
                Err(err) => Err(err).context("MF H.264 ProcessOutput failed"),
            }
        }

        fn force_keyframe(&mut self) {
            self.force_key = true;
        }
    }

    /// Windows Media Foundation H.264 decoder backend (`CMSH264DecoderMFT`).
    pub struct MfH264Decoder {
        mft: SendTransform,
        _guard: MfSessionGuard,
        width: u32,
        height: u32,
        output_subtype: GUID,
        frame_index: u64,
    }

    impl MfH264Decoder {
        pub fn new() -> Result<Self> {
            let guard = MfSessionGuard::init()?;
            // SAFETY: instantiates the built-in Windows H.264 decoder MFT.
            let mft: IMFTransform = unsafe {
                CoCreateInstance(&CLSID_CMS_H264_DECODER_MFT, None, CLSCTX_INPROC_SERVER)
            }
            .context("CoCreateInstance(CMSH264DecoderMFT) failed")?;

            // SAFETY: configures H.264 Annex-B input media type on stream 0.
            let in_type = unsafe { MFCreateMediaType() }.context("MFCreateMediaType failed")?;
            unsafe {
                in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                mft.SetInputType(0, Some(&in_type), 0)?;
            }

            let output_subtype = Self::select_output_type(&mft)?;
            // SAFETY: notifies decoder MFT that streaming is starting.
            unsafe {
                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            }

            Ok(Self {
                mft: SendTransform(mft),
                _guard: guard,
                width: DEFAULT_VIDEO_WIDTH,
                height: DEFAULT_VIDEO_HEIGHT,
                output_subtype,
                frame_index: 0,
            })
        }

        fn select_output_type(mft: &IMFTransform) -> Result<GUID> {
            for preferred in [MFVideoFormat_I420, MFVideoFormat_NV12] {
                let mut idx = 0u32;
                while let Ok(avail) = unsafe { mft.GetOutputAvailableType(0, idx) } {
                    if let Ok(sub) = unsafe { avail.GetGUID(&MF_MT_SUBTYPE) } {
                        if sub == preferred
                            && unsafe { mft.SetOutputType(0, Some(&avail), 0) }.is_ok()
                        {
                            return Ok(sub);
                        }
                    }
                    idx = idx.saturating_add(1);
                }
            }
            // Fall back to the first available output type if neither I420 nor NV12 was listed.
            let avail = unsafe { mft.GetOutputAvailableType(0, 0) }
                .context("GetOutputAvailableType(0, 0) failed")?;
            let sub =
                unsafe { avail.GetGUID(&MF_MT_SUBTYPE) }.context("GetGUID MF_MT_SUBTYPE failed")?;
            unsafe { mft.SetOutputType(0, Some(&avail), 0) }
                .context("SetOutputType fallback failed")?;
            Ok(sub)
        }

        fn refresh_output_dimensions(&mut self) {
            if let Ok(mt) = unsafe { self.mft.0.GetOutputCurrentType(0) } {
                if let Ok(packed) = unsafe { mt.GetUINT64(&MF_MT_FRAME_SIZE) } {
                    let (w, h) = unpack_u64(packed);
                    if w > 0 && h > 0 {
                        self.width = w;
                        self.height = h;
                    }
                }
            }
        }
    }

    impl VideoDecoderBackend for MfH264Decoder {
        fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>> {
            if annex_b.is_empty() {
                return Ok(None);
            }

            let duration_100ns = 333_333i64;
            let sample_time = (self.frame_index as i64).saturating_mul(duration_100ns);
            self.frame_index = self.frame_index.saturating_add(1);

            let in_sample = create_sample_from_bytes(annex_b, sample_time, duration_100ns)?;
            // SAFETY: submits H.264 Annex-B sample to stream 0.
            unsafe { self.mft.0.ProcessInput(0, &in_sample, 0) }
                .context("MF H.264 decoder ProcessInput failed")?;

            for _attempt in 0..2 {
                let mut out_buf = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(alloc_output_sample_if_needed(&self.mft.0)?),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                // SAFETY: polls decoded video frame from stream 0.
                let res = unsafe { self.mft.0.ProcessOutput(0, &mut out_buf, &mut status) };
                let [mut out_slot] = out_buf;
                // SAFETY: reclaim COM pointers from `ManuallyDrop` slots.
                let out_sample = unsafe { ManuallyDrop::take(&mut out_slot.pSample) };
                let _events = unsafe { ManuallyDrop::take(&mut out_slot.pEvents) };

                match res {
                    Ok(()) => {
                        self.refresh_output_dimensions();
                        let Some(sample) = out_sample else {
                            return Ok(None);
                        };
                        let bytes = read_sample_bytes(&sample)?;
                        if self.output_subtype == MFVideoFormat_I420 {
                            let expected = I420Frame::expected_len(self.width, self.height);
                            if bytes.len() >= expected {
                                return Ok(Some(I420Frame {
                                    width: self.width,
                                    height: self.height,
                                    data: bytes[..expected].to_vec(),
                                    timestamp_ms: 0,
                                }));
                            }
                            return Ok(None);
                        }
                        if self.output_subtype == MFVideoFormat_NV12 {
                            return Ok(nv12_to_i420_frame(&bytes, self.width, self.height, 0));
                        }
                        return Ok(None);
                    }
                    Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.output_subtype = Self::select_output_type(&self.mft.0)?;
                        self.refresh_output_dimensions();
                    }
                    Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        return Ok(None);
                    }
                    Err(err) => return Err(err).context("MF H.264 decoder ProcessOutput failed"),
                }
            }

            Ok(None)
        }
    }
}

#[cfg(target_os = "windows")]
pub use win_impl::{MfH264Decoder, MfH264Encoder};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_i420_to_nv12_and_back() {
        let orig = I420Frame {
            width: 4,
            height: 2,
            data: vec![
                10, 20, 30, 40, 50, 60, 70, 80, // Y (8 bytes)
                100, 110, // U (2 bytes)
                200, 210, // V (2 bytes)
            ],
            timestamp_ms: 99,
        };
        let nv12 = i420_to_nv12(&orig).expect("valid i420->nv12");
        assert_eq!(&nv12[..8], &orig.data[..8]);
        assert_eq!(&nv12[8..12], &[100, 200, 110, 210]);

        let back = nv12_to_i420_frame(&nv12, 4, 2, 99).expect("valid nv12->i420");
        assert_eq!(back, orig);
    }

    #[test]
    fn detects_annex_b_keyframes() {
        let sps_idr = [0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1f, 0, 0, 0, 1, 0x65, 0x88];
        let p_frame = [0, 0, 0, 1, 0x41, 0x9a, 0x22, 0x11];
        assert!(is_annex_b_keyframe(&sps_idr));
        assert!(!is_annex_b_keyframe(&p_frame));
        assert!(!is_annex_b_keyframe(&[]));
    }

    #[test]
    fn rejects_invalid_i420_dimensions() {
        let bad = I420Frame {
            width: 3,
            height: 2,
            data: vec![0; 12],
            timestamp_ms: 0,
        };
        assert!(i420_to_nv12(&bad).is_none());
    }
}
