#![cfg(all(alolite_call_native, target_os = "linux"))]

use anyhow::{bail, Result};

use super::is_valid_v4l2_device_id;
use super::types::{CameraBackend, I420Frame};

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
