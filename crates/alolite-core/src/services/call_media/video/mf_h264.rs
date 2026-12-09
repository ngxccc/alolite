//! Windows Media Foundation H.264 encoder/decoder (hardware MFT with software fallback).
//! Pure NV12/I420 packing helpers are compiled on all platforms for unit testing.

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

/// Unpacks a row-stride-padded NV12 buffer into tightly packed NV12 (`width * height * 3 / 2`).
#[must_use]
pub fn unpack_nv12_strided(src: &[u8], width: u32, height: u32, stride: usize) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return None;
    }
    let w = usize::try_from(width).ok()?;
    let h = usize::try_from(height).ok()?;
    let effective_stride = stride.max(w);
    let y_src_len = effective_stride.checked_mul(h)?;
    let uv_rows = h / 2;
    let uv_src_len = effective_stride.checked_mul(uv_rows)?;
    let total_src = y_src_len.checked_add(uv_src_len)?;
    if src.len() < total_src {
        return None;
    }

    let y_dst_len = w.checked_mul(h)?;
    let uv_dst_len = w.checked_mul(uv_rows)?;
    let total_dst = y_dst_len.checked_add(uv_dst_len)?;

    if effective_stride == w {
        return Some(src[..total_dst].to_vec());
    }

    let mut dst = vec![0u8; total_dst];
    for row in 0..h {
        let s = row * effective_stride;
        let d = row * w;
        dst[d..d + w].copy_from_slice(&src[s..s + w]);
    }
    for row in 0..uv_rows {
        let s = y_src_len + row * effective_stride;
        let d = y_dst_len + row * w;
        dst[d..d + w].copy_from_slice(&src[s..s + w]);
    }
    Some(dst)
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
    use windows::core::{Interface, GUID, HRESULT};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Media::MediaFoundation::{
        eAVEncH264VProfile_Base, ICodecAPI, IMFActivate, IMFMediaEventGenerator, IMFSample,
        IMFTransform, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video,
        MFShutdown, MFStartup, MFTEnumEx, MFVideoFormat_H264, MFVideoFormat_I420,
        MFVideoFormat_NV12, MFVideoInterlace_Progressive, MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
        MFSTARTUP_NOSOCKET, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE,
        MFT_ENUM_FLAG_SORTANDFILTER, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
        MFT_REGISTER_TYPE_INFO, MF_API_VERSION, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
        MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Variant::VARIANT;

    use super::{i420_to_nv12, is_annex_b_keyframe, unpack_nv12_strided};
    use crate::services::call_media::video::constants::{
        DEFAULT_VIDEO_HEIGHT, DEFAULT_VIDEO_WIDTH,
    };
    use crate::services::call_media::video::types::{
        EncodedVideoFrame, I420Frame, VideoDecoderBackend, VideoEncoderBackend, VideoFrame,
        VideoPixelFormat,
    };

    const MF_E_TRANSFORM_NEED_MORE_INPUT: HRESULT = HRESULT(0xC00D_6D72_u32 as i32);
    const MF_E_TRANSFORM_STREAM_CHANGE: HRESULT = HRESULT(0xC00D_6D61_u32 as i32);
    const MF_E_NO_EVENTS_AVAILABLE: HRESULT = HRESULT(0xC00D_3E8C_u32 as i32);

    const ME_TRANSFORM_NEED_INPUT: u32 = 601;
    const ME_TRANSFORM_HAVE_OUTPUT: u32 = 602;
    const RATE_CONTROL_PEAK_CONSTRAINED_VBR: u32 = 1;

    const CLSID_CMS_H264_ENCODER_MFT: GUID =
        GUID::from_u128(0x6ca50344_051a_4ded_9779_a43305165e35);
    const CLSID_CMS_H264_DECODER_MFT: GUID =
        GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);

    const CODECAPI_AV_LOW_LATENCY_MODE: GUID =
        GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);
    const CODECAPI_AV_ENC_MPV_DEFAULT_B_PICTURE_COUNT: GUID =
        GUID::from_u128(0x8d390aac_dc5c_4200_b57f_814d04babab2);
    const CODECAPI_AV_ENC_COMMON_RATE_CONTROL_MODE: GUID =
        GUID::from_u128(0x1c0608e9_370c_4710_8a58_cb6181c42423);
    const CODECAPI_AV_ENC_COMMON_MEAN_BIT_RATE: GUID =
        GUID::from_u128(0xf7222374_2144_4815_b550_a37f8e12ee52);
    const CODECAPI_AV_ENC_COMMON_MAX_BIT_RATE: GUID =
        GUID::from_u128(0x9651eae4_39b9_4ebf_85ef_d7f444ec7465);
    const CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME: GUID =
        GUID::from_u128(0x398c1b98_8353_475a_9ef2_8f265d260345);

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
            // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
            let _ = unsafe { MFShutdown() };
        }
    }

    struct SendTransform(IMFTransform);

    // SAFETY: `IMFTransform` is instantiated in COM MTA (`COINIT_MULTITHREADED`) and
    // accessed exclusively via `&mut self` on `MfH264Encoder` / `MfH264Decoder`.
    unsafe impl Send for SendTransform {}

    fn try_unlock_async_mft(mft: &IMFTransform) -> bool {
        // SAFETY: queries MFT attributes to detect and unlock async hardware MFTs.
        let Ok(attrs) = (unsafe { mft.GetAttributes() }) else {
            return false;
        };
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        let is_async = unsafe { attrs.GetUINT32(&MF_TRANSFORM_ASYNC) }.unwrap_or(0) != 0;
        if is_async {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "unlocking async MFT is checked by subsequent IMFMediaEventGenerator cast"
            )]
            // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
            let _ = unsafe { attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1) };
        }
        is_async
    }

    fn try_activate_hw_h264_encoder() -> Option<(IMFTransform, bool)> {
        let input = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };
        let output = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let mut activates_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        // SAFETY: enumerates hardware H.264 encoder MFTs and releases the returned COM array.
        let res = unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&input),
                Some(&output),
                &mut activates_ptr,
                &mut count,
            )
        };
        if res.is_err() || activates_ptr.is_null() || count == 0 {
            if !activates_ptr.is_null() {
                // SAFETY: frees CoTaskMem array allocated by `MFTEnumEx`.
                unsafe { CoTaskMemFree(Some(activates_ptr.cast())) };
            }
            return None;
        }
        // SAFETY: `activates_ptr` contains `count` valid `Option<IMFActivate>` slots until `CoTaskMemFree`.
        let slice = unsafe { std::slice::from_raw_parts_mut(activates_ptr, count as usize) };
        let mut chosen = None;
        for slot in slice.iter_mut() {
            if let Some(activate) = slot.take() {
                if chosen.is_none() {
                    // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                    if let Ok(mft) = unsafe { activate.ActivateObject::<IMFTransform>() } {
                        let is_async = try_unlock_async_mft(&mft);
                        if !is_async || mft.cast::<IMFMediaEventGenerator>().is_ok() {
                            chosen = Some((mft, is_async));
                        }
                    }
                }
            }
        }
        // SAFETY: all COM pointers in `slice` were taken/dropped; free the array buffer.
        unsafe { CoTaskMemFree(Some(activates_ptr.cast())) };
        chosen
    }

    fn set_codec_api_u32(codec_api: &ICodecAPI, key: &GUID, val: u32) {
        let v = VARIANT::from(val);
        // SAFETY: `v` is a valid VT_UI4 VARIANT for `ICodecAPI::SetValue`.
        #[allow(
            clippy::let_underscore_must_use,
            reason = "optional ICodecAPI tuning property may be unsupported on some MFTs"
        )]
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        let _ = unsafe { codec_api.SetValue(key, &v) };
    }

    fn set_codec_api_bool(codec_api: &ICodecAPI, key: &GUID, val: bool) {
        let v = VARIANT::from(val);
        // SAFETY: `v` is a valid VT_BOOL VARIANT for `ICodecAPI::SetValue`.
        #[allow(
            clippy::let_underscore_must_use,
            reason = "optional ICodecAPI tuning property may be unsupported on some MFTs"
        )]
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        let _ = unsafe { codec_api.SetValue(key, &v) };
    }

    fn configure_encoder_codec_api(mft: &IMFTransform, bitrate_bps: u32) {
        let Ok(codec_api) = mft.cast::<ICodecAPI>() else {
            return;
        };
        let target = bitrate_bps.max(100_000);
        let peak = target.saturating_add(target / 2);
        set_codec_api_bool(&codec_api, &CODECAPI_AV_LOW_LATENCY_MODE, true);
        set_codec_api_u32(&codec_api, &CODECAPI_AV_ENC_MPV_DEFAULT_B_PICTURE_COUNT, 0);
        set_codec_api_u32(
            &codec_api,
            &CODECAPI_AV_ENC_COMMON_RATE_CONTROL_MODE,
            RATE_CONTROL_PEAK_CONSTRAINED_VBR,
        );
        set_codec_api_u32(&codec_api, &CODECAPI_AV_ENC_COMMON_MEAN_BIT_RATE, target);
        set_codec_api_u32(&codec_api, &CODECAPI_AV_ENC_COMMON_MAX_BIT_RATE, peak);
    }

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
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        unsafe { buffer.Lock(&mut dst_ptr, None, None) }.context("IMFMediaBuffer::Lock failed")?;
        if !dst_ptr.is_null() && !bytes.is_empty() {
            // SAFETY: `dst_ptr` points to at least `bytes.len()` writable bytes until `Unlock`.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst_ptr, bytes.len());
            }
        }
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        unsafe { buffer.Unlock() }.context("IMFMediaBuffer::Unlock failed")?;
        unsafe { buffer.SetCurrentLength(len) }.context("SetCurrentLength failed")?;
        unsafe { sample.AddBuffer(&buffer) }.context("IMFSample::AddBuffer failed")?;
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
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
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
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
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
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
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        unsafe { sample.AddBuffer(&buffer) }.context("AddBuffer failed")?;
        Ok(Some(sample))
    }

    fn configure_encoder_types(
        mft: &IMFTransform,
        width: u32,
        height: u32,
        bitrate_bps: u32,
        fps: u32,
    ) -> Result<()> {
        // SAFETY: creates and configures H.264 output and NV12 input media types.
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

        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        let in_type = unsafe { MFCreateMediaType() }.context("MFCreateMediaType failed")?;
        unsafe {
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height))?;
            in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))?;
            mft.SetInputType(0, Some(&in_type), 0)?;
        }

        configure_encoder_codec_api(mft, bitrate_bps);

        // SAFETY: signals MFT streaming start after media types and ICodecAPI are set.
        unsafe {
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }
        Ok(())
    }

    /// Windows Media Foundation H.264 encoder backend (hardware MFT with sync software fallback).
    pub struct MfH264Encoder {
        mft: SendTransform,
        _guard: MfSessionGuard,
        width: u32,
        height: u32,
        fps: u32,
        frame_index: u64,
        force_key: bool,
        is_hardware: bool,
        is_async: bool,
        need_input_tokens: u32,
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

            if let Some((hw_mft, is_async)) = try_activate_hw_h264_encoder() {
                if configure_encoder_types(&hw_mft, width, height, bitrate_bps, fps).is_ok() {
                    return Ok(Self {
                        mft: SendTransform(hw_mft),
                        _guard: guard,
                        width,
                        height,
                        fps,
                        frame_index: 0,
                        force_key: true,
                        is_hardware: true,
                        is_async,
                        need_input_tokens: 0,
                    });
                }
            }

            // SAFETY: falls back to built-in synchronous Windows H.264 software encoder MFT.
            let mft: IMFTransform = unsafe {
                CoCreateInstance(&CLSID_CMS_H264_ENCODER_MFT, None, CLSCTX_INPROC_SERVER)
            }
            .context("CoCreateInstance(CMSH264EncoderMFT) failed")?;
            configure_encoder_types(&mft, width, height, bitrate_bps, fps)?;

            Ok(Self {
                mft: SendTransform(mft),
                _guard: guard,
                width,
                height,
                fps,
                frame_index: 0,
                force_key: true,
                is_hardware: false,
                is_async: false,
                need_input_tokens: 0,
            })
        }

        fn apply_forced_keyframe(&mut self) {
            if !self.force_key {
                return;
            }
            self.force_key = false;
            if let Ok(codec_api) = self.mft.0.cast::<ICodecAPI>() {
                let v = VARIANT::from(1u32);
                // SAFETY: requests next IDR via ICodecAPI without stalling the pipeline.
                if unsafe { codec_api.SetValue(&CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME, &v) }.is_ok()
                {
                    return;
                }
            }
            // SAFETY: fallback flush when ICodecAPI keyframe request is unsupported.
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort flush fallback before forced keyframe"
            )]
            // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
            let _ = unsafe { self.mft.0.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0) };
        }

        fn poll_output_once(&self) -> Result<Option<EncodedVideoFrame>> {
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

        fn encode_nv12_bytes(&mut self, nv12: &[u8]) -> Result<Option<EncodedVideoFrame>> {
            self.apply_forced_keyframe();

            let duration_100ns = 10_000_000i64 / i64::from(self.fps.max(1));
            let sample_time = (self.frame_index as i64).saturating_mul(duration_100ns);
            self.frame_index = self.frame_index.saturating_add(1);
            let in_sample = create_sample_from_bytes(nv12, sample_time, duration_100ns)?;

            if self.is_async {
                let events: IMFMediaEventGenerator = self
                    .mft
                    .0
                    .cast()
                    .context("async MF H.264 encoder missing IMFMediaEventGenerator")?;
                let mut input_sent = false;
                let mut out_frame: Option<EncodedVideoFrame> = None;

                if self.need_input_tokens > 0 {
                    // SAFETY: encoder already signaled `METransformNeedInput`; `in_sample` is valid NV12.
                    unsafe { self.mft.0.ProcessInput(0, &in_sample, 0) }
                        .context("async MF H.264 ProcessInput failed")?;
                    self.need_input_tokens -= 1;
                    input_sent = true;
                }

                for _ in 0..16 {
                    let flags = if input_sent && out_frame.is_some() {
                        MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(1)
                    } else {
                        MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)
                    };
                    // SAFETY: polls async MFT event queue with valid `MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS`.
                    let ev = match unsafe { events.GetEvent(flags) } {
                        Ok(ev) => ev,
                        Err(err) if err.code() == MF_E_NO_EVENTS_AVAILABLE => break,
                        Err(err) => return Err(err).context("async MF H.264 GetEvent failed"),
                    };
                    // SAFETY: `ev` is a live `IMFMediaEvent` returned by `GetEvent`.
                    let ev_type =
                        unsafe { ev.GetType() }.context("IMFMediaEvent::GetType failed")?;
                    if ev_type == ME_TRANSFORM_NEED_INPUT {
                        if !input_sent {
                            // SAFETY: encoder requested input; `in_sample` is valid NV12.
                            unsafe { self.mft.0.ProcessInput(0, &in_sample, 0) }
                                .context("async MF H.264 ProcessInput failed")?;
                            input_sent = true;
                        } else {
                            self.need_input_tokens = self.need_input_tokens.saturating_add(1);
                            break;
                        }
                    } else if ev_type == ME_TRANSFORM_HAVE_OUTPUT {
                        if let Some(frame) = self.poll_output_once()? {
                            out_frame = Some(frame);
                            if input_sent {
                                break;
                            }
                        }
                    }
                }
                return Ok(out_frame);
            }

            // SAFETY: submits valid NV12 input sample to stream 0.
            unsafe { self.mft.0.ProcessInput(0, &in_sample, 0) }
                .context("MF H.264 ProcessInput failed")?;
            self.poll_output_once()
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
            self.encode_nv12_bytes(&nv12)
        }

        fn encode_frame(&mut self, frame: &VideoFrame) -> Result<Option<EncodedVideoFrame>> {
            if frame.width != self.width || frame.height != self.height {
                bail!(
                    "MF H.264 encoder expects {}x{}, got {}x{}",
                    self.width,
                    self.height,
                    frame.width,
                    frame.height
                );
            }
            match frame.format {
                VideoPixelFormat::Nv12 => {
                    let expected = VideoFrame::expected_len(frame.width, frame.height);
                    if frame.data.len() < expected {
                        bail!("invalid NV12 frame buffer for MF H.264 encoder");
                    }
                    self.encode_nv12_bytes(&frame.data[..expected])
                }
                VideoPixelFormat::I420 => {
                    let Some(nv12) = frame.to_nv12_bytes() else {
                        bail!("invalid I420 frame buffer for MF H.264 encoder");
                    };
                    self.encode_nv12_bytes(&nv12)
                }
            }
        }

        fn force_keyframe(&mut self) {
            self.force_key = true;
        }

        fn set_bitrate(&mut self, bitrate_bps: u32) {
            let Ok(codec_api) = self.mft.0.cast::<ICodecAPI>() else {
                return;
            };
            let target = bitrate_bps.max(100_000);
            let peak = target.saturating_add(target / 2);
            set_codec_api_u32(&codec_api, &CODECAPI_AV_ENC_COMMON_MEAN_BIT_RATE, target);
            set_codec_api_u32(&codec_api, &CODECAPI_AV_ENC_COMMON_MAX_BIT_RATE, peak);
        }

        fn backend_name(&self) -> &'static str {
            if self.is_hardware {
                "mf_hw"
            } else {
                "mf_sw"
            }
        }
    }

    /// Windows Media Foundation H.264 decoder backend (`CMSH264DecoderMFT`, NV12 + stride aware).
    pub struct MfH264Decoder {
        mft: SendTransform,
        _guard: MfSessionGuard,
        width: u32,
        height: u32,
        stride: usize,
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

            if let Ok(codec_api) = mft.cast::<ICodecAPI>() {
                // Media Foundation H.264 decoder expects VT_UI4 for CODECAPI_AVLowLatencyMode.
                set_codec_api_u32(&codec_api, &CODECAPI_AV_LOW_LATENCY_MODE, 1);
            }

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

            let mut dec = Self {
                mft: SendTransform(mft),
                _guard: guard,
                width: DEFAULT_VIDEO_WIDTH,
                height: DEFAULT_VIDEO_HEIGHT,
                stride: DEFAULT_VIDEO_WIDTH as usize,
                output_subtype,
                frame_index: 0,
            };
            dec.refresh_output_dimensions();
            Ok(dec)
        }

        fn select_output_type(mft: &IMFTransform) -> Result<GUID> {
            for preferred in [MFVideoFormat_NV12, MFVideoFormat_I420] {
                let mut idx = 0u32;
                // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                while let Ok(avail) = unsafe { mft.GetOutputAvailableType(0, idx) } {
                    if let Ok(sub) = unsafe { avail.GetGUID(&MF_MT_SUBTYPE) } {
                        if sub == preferred
                            // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                            && unsafe { mft.SetOutputType(0, Some(&avail), 0) }.is_ok()
                        {
                            return Ok(sub);
                        }
                    }
                    idx = idx.saturating_add(1);
                }
            }
            // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
            let avail = unsafe { mft.GetOutputAvailableType(0, 0) }
                .context("GetOutputAvailableType(0, 0) failed")?;
            let sub =
                // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                unsafe { avail.GetGUID(&MF_MT_SUBTYPE) }.context("GetGUID MF_MT_SUBTYPE failed")?;
            unsafe { mft.SetOutputType(0, Some(&avail), 0) }
                .context("SetOutputType fallback failed")?;
            Ok(sub)
        }

        fn refresh_output_dimensions(&mut self) {
            // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
            if let Ok(mt) = unsafe { self.mft.0.GetOutputCurrentType(0) } {
                if let Ok(packed) = unsafe { mt.GetUINT64(&MF_MT_FRAME_SIZE) } {
                    let (w, h) = unpack_u64(packed);
                    if w > 0 && h > 0 {
                        self.width = w;
                        self.height = h;
                    }
                }
                // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                let raw_stride = unsafe { mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
                    .ok()
                    .map(|v| (v as i32).unsigned_abs() as usize)
                    .unwrap_or(self.width as usize);
                self.stride = raw_stride.max(self.width as usize);
            }
        }
    }

    impl VideoDecoderBackend for MfH264Decoder {
        fn decode_annex_b(&mut self, annex_b: &[u8]) -> Result<Option<I420Frame>> {
            Ok(self
                .decode_annex_b_frame(annex_b)?
                .and_then(VideoFrame::into_i420))
        }

        fn decode_annex_b_frame(&mut self, annex_b: &[u8]) -> Result<Option<VideoFrame>> {
            if annex_b.is_empty() {
                return Ok(None);
            }

            let duration_100ns = 333_333i64;
            let sample_time = (self.frame_index as i64).saturating_mul(duration_100ns);
            let ts_ms = self.frame_index.saturating_mul(33);
            self.frame_index = self.frame_index.saturating_add(1);

            let in_sample = create_sample_from_bytes(annex_b, sample_time, duration_100ns)?;
            // SAFETY: submits H.264 Annex-B sample to stream 0.
            unsafe { self.mft.0.ProcessInput(0, &in_sample, 0) }
                .context("MF H.264 decoder ProcessInput failed")?;

            for _attempt in 0..4 {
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
                        if self.output_subtype == MFVideoFormat_NV12 {
                            let Some(unpacked) =
                                unpack_nv12_strided(&bytes, self.width, self.height, self.stride)
                            else {
                                return Ok(None);
                            };
                            return Ok(Some(VideoFrame {
                                width: self.width,
                                height: self.height,
                                format: VideoPixelFormat::Nv12,
                                data: unpacked,
                                timestamp_ms: ts_ms,
                            }));
                        }
                        if self.output_subtype == MFVideoFormat_I420 {
                            let expected = I420Frame::expected_len(self.width, self.height);
                            if bytes.len() >= expected {
                                return Ok(Some(VideoFrame {
                                    width: self.width,
                                    height: self.height,
                                    format: VideoPixelFormat::I420,
                                    data: bytes[..expected].to_vec(),
                                    timestamp_ms: ts_ms,
                                }));
                            }
                            return Ok(None);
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

        fn backend_name(&self) -> &'static str {
            "mf_sw"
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
    fn unpacks_stride_padded_nv12_rows() {
        // 4x2 frame with stride 8 (4 bytes padding per row)
        let src = vec![
            1, 2, 3, 4, 0, 0, 0, 0, // Y row 0
            5, 6, 7, 8, 0, 0, 0, 0, // Y row 1
            10, 20, 30, 40, 0, 0, 0, 0, // UV row 0
        ];
        let unpacked = unpack_nv12_strided(&src, 4, 2, 8).expect("valid strided nv12");
        assert_eq!(unpacked, vec![1, 2, 3, 4, 5, 6, 7, 8, 10, 20, 30, 40]);
        assert!(unpack_nv12_strided(&src[..10], 4, 2, 8).is_none());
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
