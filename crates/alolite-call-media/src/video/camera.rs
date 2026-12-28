use super::*;

#[cfg(target_os = "linux")]
pub(crate) fn is_valid_v4l2_device_id(device_id: &str) -> bool {
    device_id
        .strip_prefix("/dev/video")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}

#[must_use]
pub fn list_camera_devices() -> Vec<CameraDeviceInfo> {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir("/sys/class/video4linux") else {
            return Vec::new();
        };
        let mut devices = Vec::new();
        for entry in entries.flatten() {
            let dev_name = entry.file_name().to_string_lossy().into_owned();
            let id = format!("/dev/{dev_name}");
            if !is_valid_v4l2_device_id(&id) {
                continue;
            }
            let name_file = entry.path().join("name");
            let label = std::fs::read_to_string(name_file)
                .map_or_else(|_| dev_name.clone(), |s| s.trim().to_string());
            devices.push(CameraDeviceInfo { id, name: label });
        }
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        devices
    }
    #[cfg(target_os = "windows")]
    {
        mf_camera::list_mf_camera_devices()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Vec::new()
    }
}

#[cfg(alolite_call_native)]
mod native_openh264 {
    use super::*;
    use std::ffi::c_int;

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
        fn alolite_h264_encoder_set_bitrate(
            enc: *mut AloliteH264Encoder,
            bitrate_bps: c_int,
        ) -> c_int;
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
}

#[cfg(alolite_call_native)]
pub use native_openh264::{is_openh264_available, OpenH264Decoder, OpenH264Encoder};

#[cfg(all(alolite_call_native, target_os = "linux"))]
pub struct V4l2FfmpegCamera {
    stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    child: std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>,
    rx: std::sync::mpsc::Receiver<I420Frame>,
    done_rx: std::sync::mpsc::Receiver<()>,
    reader_thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
impl V4l2FfmpegCamera {
    pub fn open(device_id: &str, width: u32, height: u32, fps: u32) -> Result<Self> {
        use std::io::Read;
        use std::process::{Command, Stdio};
        if !is_valid_v4l2_device_id(device_id) {
            bail!("invalid V4L2 camera device id: {device_id}");
        }
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || fps == 0
        {
            bail!("invalid camera dimensions {width}x{height}@{fps}");
        }
        let size_arg = format!("{width}x{height}");
        let fps_arg = fps.to_string();
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "v4l2",
                "-video_size",
                &size_arg,
                "-framerate",
                &fps_arg,
                "-i",
                device_id,
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv420p",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let Some(mut stdout) = child.stdout.take() else {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child process cleanup when stdout is missing"
            )]
            let _ = child.kill();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child wait when stdout is missing"
            )]
            let _ = child.wait();
            bail!("ffmpeg camera stdout pipe missing");
        };

        let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_clone = std::sync::Arc::clone(&stop_flag);
        let child_shared = std::sync::Arc::new(std::sync::Mutex::new(Some(child)));
        let child_for_thread = std::sync::Arc::clone(&child_shared);
        let (tx, rx) = std::sync::mpsc::sync_channel::<I420Frame>(2);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let expected_len = I420Frame::expected_len(width, height);
        let frame_step_ms = u64::from(1000 / fps.max(1));

        let cam_thread_guard = crate::teardown::track_thread();
        let reader_thread = match std::thread::Builder::new()
            .name("alolite-v4l2-cam".to_string())
            .spawn(move || {
                let _thread_guard = cam_thread_guard;
                let _done_tx = done_tx;
                let mut buf = vec![0u8; expected_len];
                let mut frame_index: u64 = 0;
                while !stop_clone.load(std::sync::atomic::Ordering::Acquire) {
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let ts = frame_index.saturating_mul(frame_step_ms);
                    frame_index = frame_index.saturating_add(1);
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort frame drop when capture channel is full"
                    )]
                    let _ = tx.try_send(I420Frame {
                        width,
                        height,
                        data: buf.clone(),
                        timestamp_ms: ts,
                    });
                }
                let child_opt = child_for_thread
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(mut c) = child_opt {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg process kill on capture thread exit"
                    )]
                    let _ = c.kill();
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg process reap on capture thread exit"
                    )]
                    let _ = c.wait();
                }
            }) {
            Ok(jh) => jh,
            Err(e) => {
                let child_opt = child_shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(mut c) = child_opt {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg kill when reader thread spawn fails"
                    )]
                    let _ = c.kill();
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort ffmpeg reap when reader thread spawn fails"
                    )]
                    let _ = c.wait();
                }
                return Err(e.into());
            }
        };

        Ok(Self {
            stop_flag,
            child: child_shared,
            rx,
            done_rx,
            reader_thread: Some(reader_thread),
        })
    }
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
impl Drop for V4l2FfmpegCamera {
    fn drop(&mut self) {
        self.stop_flag
            .store(true, std::sync::atomic::Ordering::Release);
        // Kill the ffmpeg child immediately so a blocking `stdout.read_exact`
        // in the capture thread unblocks instead of deadlocking `join()`.
        if let Some(ref mut c) = *self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort ffmpeg kill to unblock camera stdout read"
            )]
            let _ = c.kill();
        }
        if let Some(handle) = self.reader_thread.take() {
            match self
                .done_rx
                .recv_timeout(std::time::Duration::from_millis(500))
            {
                Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort camera reader thread join after exit signal"
                    )]
                    let _ = handle.join();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    alolite_common::logger::log_error(
                        "call::video",
                        "M-17: Linux camera capture thread did not exit within 500ms; detaching",
                    );
                    drop(handle);
                }
            }
        }
    }
}

#[cfg(all(alolite_call_native, target_os = "linux"))]
impl CameraBackend for V4l2FfmpegCamera {
    fn read_i420_frame(&mut self) -> Result<Option<I420Frame>> {
        match self.rx.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Ok(None),
        }
    }
}
