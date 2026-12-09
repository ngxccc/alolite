//! Windows Media Foundation camera enumeration and capture (`IMFSourceReader`),
//! plus cross-platform NV12/YUY2 -> I420 pixel format conversion helpers.

use super::types::I420Frame;

/// Pack two `u32` Media Foundation attribute halves (`width`/`height` or `num`/`den`) into `u64`.
#[must_use]
pub const fn pack_mf_u64(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | (low as u64)
}

/// Unpack a Media Foundation `u64` attribute into `(high, low)`.
#[must_use]
pub const fn unpack_mf_u64(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

/// Convert a tightly packed NV12 buffer (`Y` plane followed by interleaved `UV` plane) into [`I420Frame`].
#[must_use]
pub fn nv12_to_i420(nv12: &[u8], width: u32, height: u32, timestamp_ms: u64) -> Option<I420Frame> {
    super::mf_h264::nv12_to_i420_frame(nv12, width, height, timestamp_ms)
}

/// Convert a tightly packed YUY2 (`Y0 U0 Y1 V0`) buffer into [`I420Frame`].
#[must_use]
pub fn yuy2_to_i420(yuy2: &[u8], width: u32, height: u32, timestamp_ms: u64) -> Option<I420Frame> {
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return None;
    }
    let w = usize::try_from(width).ok()?;
    let h = usize::try_from(height).ok()?;
    let src_needed = w.checked_mul(h)?.checked_mul(2)?;
    if yuy2.len() < src_needed {
        return None;
    }

    let y_len = w.checked_mul(h)?;
    let cw = w / 2;
    let ch = h / 2;
    let uv_len = cw.checked_mul(ch)?;
    let mut data = vec![0u8; y_len.checked_add(uv_len.checked_mul(2)?)?];

    let (y_dst, uv_rest) = data.split_at_mut(y_len);
    let (u_dst, v_dst) = uv_rest.split_at_mut(uv_len);

    let row_bytes = w * 2;
    for row in 0..h {
        let src_row = &yuy2[row * row_bytes..(row + 1) * row_bytes];
        let dst_y_row = &mut y_dst[row * w..(row + 1) * w];
        for pair in 0..cw {
            let base = pair * 4;
            dst_y_row[pair * 2] = src_row[base];
            dst_y_row[pair * 2 + 1] = src_row[base + 2];
        }
    }

    for uv_row in 0..ch {
        let r0 = &yuy2[(uv_row * 2) * row_bytes..(uv_row * 2 + 1) * row_bytes];
        let r1 = &yuy2[(uv_row * 2 + 1) * row_bytes..(uv_row * 2 + 2) * row_bytes];
        for pair in 0..cw {
            let base = pair * 4;
            let u = (u16::from(r0[base + 1]) + u16::from(r1[base + 1])).div_ceil(2);
            let v = (u16::from(r0[base + 3]) + u16::from(r1[base + 3])).div_ceil(2);
            let dst_idx = uv_row * cw + pair;
            u_dst[dst_idx] = u as u8;
            v_dst[dst_idx] = v as u8;
        }
    }

    Some(I420Frame {
        width,
        height,
        data,
        timestamp_ms,
    })
}

#[cfg(target_os = "windows")]
mod win_impl {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;

    use anyhow::{bail, Context, Result};
    use windows::core::GUID;
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFAttributes, IMFMediaSource, IMFSourceReader, MFCreateAttributes,
        MFCreateMediaType, MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources,
        MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_I420, MFVideoFormat_NV12,
        MFVideoFormat_YUY2, MFSTARTUP_NOSOCKET, MF_API_VERSION,
        MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    };
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
    };

    use super::super::mf_h264::unpack_nv12_strided;
    use super::{pack_mf_u64, unpack_mf_u64, yuy2_to_i420};
    use crate::services::call_media::video::types::{
        CameraBackend, CameraDeviceInfo, I420Frame, VideoFrame, VideoPixelFormat,
    };

    struct ComMfGuard {
        com_initialized: bool,
        mf_started: bool,
    }

    impl ComMfGuard {
        fn init() -> Result<Self> {
            // SAFETY: `CoInitializeEx` initializes COM MTA for the current thread.
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let com_initialized = if hr.is_ok() {
                true
            } else if hr == RPC_E_CHANGED_MODE {
                false
            } else {
                hr.ok().context("CoInitializeEx failed")?;
                false
            };

            // SAFETY: `MFStartup` initializes Media Foundation on this process (ref-counted).
            if let Err(err) = unsafe { MFStartup(MF_API_VERSION, MFSTARTUP_NOSOCKET) } {
                if com_initialized {
                    // SAFETY: balances `CoInitializeEx` above.
                    unsafe { CoUninitialize() };
                }
                return Err(err).context("MFStartup failed");
            }

            Ok(Self {
                com_initialized,
                mf_started: true,
            })
        }
    }

    impl Drop for ComMfGuard {
        fn drop(&mut self) {
            if self.mf_started {
                // SAFETY: balances `MFStartup` in `ComMfGuard::init`.
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort Media Foundation shutdown on guard drop"
                )]
                // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                let _ = unsafe { MFShutdown() };
            }
            if self.com_initialized {
                // SAFETY: balances `CoInitializeEx` in `ComMfGuard::init`.
                unsafe { CoUninitialize() };
            }
        }
    }

    fn read_attr_string(attrs: &IMFAttributes, key: &GUID) -> Option<String> {
        // SAFETY: `GetStringLength` and `GetString` read a UTF-16 string attribute into our buffer.
        let len = unsafe { attrs.GetStringLength(key) }.ok()? as usize;
        let mut buf = vec![0u16; len + 1];
        let mut written = 0u32;
        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
        unsafe { attrs.GetString(key, &mut buf, Some(&mut written)) }.ok()?;
        let actual = (written as usize).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..actual]))
    }

    fn enumerate_activates() -> Result<Vec<(CameraDeviceInfo, IMFActivate)>> {
        let mut attrs: Option<IMFAttributes> = None;
        // SAFETY: `MFCreateAttributes` allocates an `IMFAttributes` store.
        unsafe { MFCreateAttributes(&mut attrs, 1) }.context("MFCreateAttributes failed")?;
        let attrs = attrs.context("MFCreateAttributes returned null")?;
        // SAFETY: sets video capture device source type GUID on valid `IMFAttributes`.
        unsafe {
            attrs.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
        }
        .context("SetGUID VIDCAP failed")?;

        let mut raw_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        // SAFETY: `MFEnumDeviceSources` allocates a COM array of `IMFActivate` pointers.
        unsafe { MFEnumDeviceSources(&attrs, &mut raw_ptr, &mut count) }
            .context("MFEnumDeviceSources failed")?;

        let mut out = Vec::with_capacity(count as usize);
        if !raw_ptr.is_null() {
            for idx in 0..(count as usize) {
                // SAFETY: `idx < count` is within the array allocated by `MFEnumDeviceSources`.
                let slot = unsafe { &mut *raw_ptr.add(idx) };
                if let Some(activate) = slot.take() {
                    let attrs_ref: &IMFAttributes = &activate;
                    let id = read_attr_string(
                        attrs_ref,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    )
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("mf-camera-{idx}"));
                    let name = read_attr_string(attrs_ref, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("Camera {}", idx + 1));
                    out.push((CameraDeviceInfo { id, name }, activate));
                }
            }
            // SAFETY: all elements have been taken (`None`), so freeing the CoTaskMem array is safe.
            unsafe { CoTaskMemFree(Some(raw_ptr.cast())) };
        }
        Ok(out)
    }

    /// Enumerate Windows Media Foundation video capture devices.
    #[must_use]
    pub fn list_mf_camera_devices() -> Vec<CameraDeviceInfo> {
        let Ok(_guard) = ComMfGuard::init() else {
            return Vec::new();
        };
        let Ok(list) = enumerate_activates() else {
            return Vec::new();
        };
        list.into_iter().map(|(info, _)| info).collect()
    }

    fn configure_reader_media_type(
        reader: &IMFSourceReader,
        width: u32,
        height: u32,
        fps: u32,
    ) -> Result<GUID> {
        let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        for subtype in [MFVideoFormat_NV12, MFVideoFormat_I420, MFVideoFormat_YUY2] {
            // SAFETY: creates and populates a Media Foundation video media type.
            let media_type = unsafe { MFCreateMediaType() }.context("MFCreateMediaType failed")?;
            unsafe {
                media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                media_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
                media_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_mf_u64(width, height))?;
                media_type.SetUINT64(&MF_MT_FRAME_RATE, pack_mf_u64(fps, 1))?;
            }
            // SAFETY: asks `IMFSourceReader` to negotiate or convert to `subtype`.
            if unsafe { reader.SetCurrentMediaType(stream_idx, None, &media_type) }.is_ok() {
                return Ok(subtype);
            }
        }
        // Fall back to whatever subtype the camera already provides.
        // SAFETY: queries current media type on the first video stream.
        let current = unsafe { reader.GetCurrentMediaType(stream_idx) }
            .context("GetCurrentMediaType failed")?;
        // SAFETY: reads `MF_MT_SUBTYPE` from valid `IMFMediaType`.
        unsafe { current.GetGUID(&MF_MT_SUBTYPE) }.context("GetGUID MF_MT_SUBTYPE failed")
    }

    /// Windows Media Foundation camera backend backed by `IMFSourceReader` on a dedicated thread.
    pub struct MfCameraBackend {
        stop_flag: Arc<AtomicBool>,
        rx: mpsc::Receiver<VideoFrame>,
        reader_thread: Option<JoinHandle<()>>,
    }

    impl MfCameraBackend {
        pub fn open(device_id: &str, width: u32, height: u32, fps: u32) -> Result<Self> {
            if width == 0
                || height == 0
                || !width.is_multiple_of(2)
                || !height.is_multiple_of(2)
                || fps == 0
            {
                bail!("invalid camera dimensions {width}x{height}@{fps}");
            }

            let target_id = device_id.to_string();
            let stop_flag = Arc::new(AtomicBool::new(false));
            let stop_clone = Arc::clone(&stop_flag);
            let (tx, rx) = mpsc::sync_channel::<VideoFrame>(2);
            let (init_tx, init_rx) = mpsc::sync_channel::<Result<()>>(1);
            let frame_step_ms = u64::from(1000 / fps.max(1));

            let thread_guard = crate::services::call_media::teardown::track_thread();
            let reader_thread = std::thread::Builder::new()
                .name("alolite-mf-cam".to_string())
                .spawn(move || {
                    let _thread_guard = thread_guard;
                    let init_res =
                        (|| -> Result<(ComMfGuard, IMFSourceReader, GUID, u32, u32, usize)> {
                            let guard = ComMfGuard::init()?;
                            let devices = enumerate_activates()?;
                            let activate = devices
                                .into_iter()
                                .find(|(info, _)| info.id == target_id)
                                .map(|(_, act)| act)
                                .context("requested Media Foundation camera not found")?;

                            // SAFETY: activates `IMFMediaSource` from valid `IMFActivate`.
                            let source: IMFMediaSource = unsafe { activate.ActivateObject() }
                                .context("ActivateObject failed")?;

                            let mut reader_attrs: Option<IMFAttributes> = None;
                            // SAFETY: creates attributes enabling MF video processing (color conversion).
                            unsafe { MFCreateAttributes(&mut reader_attrs, 1) }
                                .context("MFCreateAttributes for source reader failed")?;
                            if let Some(ref attrs) = reader_attrs {
                                #[allow(
                                    clippy::let_underscore_must_use,
                                    reason = "video processing attribute is best-effort"
                                )]
                                // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                                let _ = unsafe {
                                    attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                                };
                            }

                            // SAFETY: creates `IMFSourceReader` for the activated camera source.
                            let reader = unsafe {
                                MFCreateSourceReaderFromMediaSource(&source, reader_attrs.as_ref())
                            }
                            .context("MFCreateSourceReaderFromMediaSource failed")?;

                            let subtype = configure_reader_media_type(&reader, width, height, fps)?;
                            let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
                            // SAFETY: queries negotiated frame dimensions.
                            let current_mt = unsafe { reader.GetCurrentMediaType(stream_idx) }.ok();
                            let (actual_w, actual_h) = current_mt
                                .as_ref()
                                // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                                .and_then(|mt| unsafe { mt.GetUINT64(&MF_MT_FRAME_SIZE) }.ok())
                                .map(unpack_mf_u64)
                                .unwrap_or((width, height));
                            let actual_stride = current_mt
                                .as_ref()
                                // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                                .and_then(|mt| unsafe { mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.ok())
                                .map(|v| (v as i32).unsigned_abs() as usize)
                                .unwrap_or(actual_w as usize)
                                .max(actual_w as usize);

                            Ok((guard, reader, subtype, actual_w, actual_h, actual_stride))
                        })();

                    let (_guard, reader, subtype, actual_w, actual_h, actual_stride) =
                        match init_res {
                            Ok(state) => {
                                let _ = init_tx.send(Ok(()));
                                state
                            }
                            Err(err) => {
                                let _ = init_tx.send(Err(err));
                                return;
                            }
                        };

                    let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
                    let mut frame_index = 0u64;
                    while !stop_clone.load(Ordering::Acquire) {
                        let mut flags = 0u32;
                        let mut sample: Option<_> = None;
                        // SAFETY: reads the next video sample synchronously on this dedicated thread.
                        let read_res = unsafe {
                            reader.ReadSample(
                                stream_idx,
                                0,
                                None,
                                Some(&mut flags),
                                None,
                                Some(&mut sample),
                            )
                        };
                        if read_res.is_err()
                            || (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0
                        {
                            break;
                        }
                        let Some(sample) = sample else {
                            continue;
                        };
                        // SAFETY: locks the contiguous media buffer and copies into an `I420Frame`.
                        let Ok(buffer) = (unsafe { sample.ConvertToContiguousBuffer() }) else {
                            continue;
                        };
                        let mut data_ptr: *mut u8 = std::ptr::null_mut();
                        let mut current_len = 0u32;
                        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                        if unsafe { buffer.Lock(&mut data_ptr, None, Some(&mut current_len)) }
                            .is_err()
                        {
                            continue;
                        }
                        let ts = frame_index.saturating_mul(frame_step_ms);
                        frame_index = frame_index.saturating_add(1);

                        let frame = if !data_ptr.is_null() && current_len > 0 {
                            // SAFETY: `buffer.Lock` guarantees `data_ptr` is valid for `current_len` bytes until `Unlock`.
                            let bytes = unsafe {
                                std::slice::from_raw_parts(data_ptr, current_len as usize)
                            };
                            if subtype == MFVideoFormat_NV12 {
                                unpack_nv12_strided(bytes, actual_w, actual_h, actual_stride).map(
                                    |data| VideoFrame {
                                        width: actual_w,
                                        height: actual_h,
                                        format: VideoPixelFormat::Nv12,
                                        data,
                                        timestamp_ms: ts,
                                    },
                                )
                            } else if subtype == MFVideoFormat_I420 {
                                let expected = I420Frame::expected_len(actual_w, actual_h);
                                if bytes.len() >= expected {
                                    Some(VideoFrame {
                                        width: actual_w,
                                        height: actual_h,
                                        format: VideoPixelFormat::I420,
                                        data: bytes[..expected].to_vec(),
                                        timestamp_ms: ts,
                                    })
                                } else {
                                    None
                                }
                            } else if subtype == MFVideoFormat_YUY2 {
                                yuy2_to_i420(bytes, actual_w, actual_h, ts)
                                    .map(VideoFrame::from_i420)
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        // SAFETY: balances `buffer.Lock` above.
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "best-effort IMFMediaBuffer unlock"
                        )]
                        // SAFETY: Win32 Media Foundation COM call with initialized session and validated arguments.
                        let _ = unsafe { buffer.Unlock() };

                        if let Some(frame) = frame {
                            #[allow(
                                clippy::let_underscore_must_use,
                                reason = "best-effort frame drop when capture channel is full"
                            )]
                            let _ = tx.try_send(frame);
                        }
                    }
                })
                .context("failed to spawn Media Foundation camera thread")?;

            match init_rx.recv() {
                Ok(Ok(())) => Ok(Self {
                    stop_flag,
                    rx,
                    reader_thread: Some(reader_thread),
                }),
                Ok(Err(err)) => {
                    stop_flag.store(true, Ordering::Release);
                    let _ = reader_thread.join();
                    Err(err)
                }
                Err(_) => {
                    stop_flag.store(true, Ordering::Release);
                    let _ = reader_thread.join();
                    bail!("Media Foundation camera thread exited during initialization");
                }
            }
        }
    }

    impl CameraBackend for MfCameraBackend {
        fn read_i420_frame(&mut self) -> Result<Option<I420Frame>> {
            Ok(self.read_frame()?.and_then(VideoFrame::into_i420))
        }

        fn read_frame(&mut self) -> Result<Option<VideoFrame>> {
            let mut latest = None;
            loop {
                match self.rx.try_recv() {
                    Ok(frame) => latest = Some(frame),
                    Err(mpsc::TryRecvError::Empty) => return Ok(latest),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if latest.is_some() {
                            return Ok(latest);
                        }
                        bail!("Media Foundation camera capture stream ended");
                    }
                }
            }
        }
    }

    impl Drop for MfCameraBackend {
        fn drop(&mut self) {
            self.stop_flag.store(true, Ordering::Release);
            if let Some(handle) = self.reader_thread.take() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort join of Media Foundation camera thread on drop"
                )]
                let _ = handle.join();
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use win_impl::{list_mf_camera_devices, MfCameraBackend};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_unpacks_mf_u64() {
        let packed = pack_mf_u64(1280, 720);
        assert_eq!(unpack_mf_u64(packed), (1280, 720));
    }

    #[test]
    fn converts_nv12_to_i420_planes() {
        // 4x2 frame: 8 Y bytes + 4 interleaved UV bytes (2 U, 2 V)
        let nv12 = vec![
            10, 20, 30, 40, // Y row 0
            50, 60, 70, 80, // Y row 1
            100, 200, 110, 210, // U0 V0 U1 V1
        ];
        let frame = nv12_to_i420(&nv12, 4, 2, 42).expect("valid nv12");
        assert_eq!(frame.width, 4);
        assert_eq!(frame.height, 2);
        assert_eq!(frame.timestamp_ms, 42);
        assert_eq!(&frame.data[..8], &[10, 20, 30, 40, 50, 60, 70, 80]);
        assert_eq!(&frame.data[8..10], &[100, 110]); // U plane
        assert_eq!(&frame.data[10..12], &[200, 210]); // V plane
    }

    #[test]
    fn converts_yuy2_to_i420_planes() {
        // 2x2 frame: 2 rows of [Y0, U, Y1, V]
        let yuy2 = vec![
            16, 100, 32, 200, // row 0
            48, 120, 64, 220, // row 1
        ];
        let frame = yuy2_to_i420(&yuy2, 2, 2, 84).expect("valid yuy2");
        assert_eq!(&frame.data[..4], &[16, 32, 48, 64]);
        // Averaged chroma: (100+120+1)/2 = 110, (200+220+1)/2 = 210
        assert_eq!(frame.data[4], 110);
        assert_eq!(frame.data[5], 210);
    }

    #[test]
    fn rejects_odd_or_truncated_buffers() {
        assert!(nv12_to_i420(&[0; 12], 3, 2, 0).is_none());
        assert!(nv12_to_i420(&[0; 4], 4, 2, 0).is_none());
        assert!(yuy2_to_i420(&[0; 4], 2, 2, 0).is_none());
    }
}
