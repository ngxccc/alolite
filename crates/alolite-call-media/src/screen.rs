//! Screen-sharing capture abstraction (`#197`) for `VideoCallPipeline`.
//!
//! Supports XDG Desktop Portal (`ashpd::desktop::screencast::Screencast`) on
//! Wayland/X11, `ffmpeg` `x11grab`/`gdigrab` fallbacks, and `NullScreenCapture` for CI tests.

use anyhow::Result;
#[cfg(feature = "call")]
use anyhow::bail;

use super::video::I420Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenCaptureBackendKind {
    Null,
    XdgPortalWayland,
    X11Grab,
    WindowsGdi,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenCaptureInfo {
    pub width: u32,
    pub height: u32,
    pub pipewire_node_id: Option<u32>,
    pub backend: ScreenCaptureBackendKind,
}

/// Pluggable screen-capture backend feeding `I420Frame`s into `VideoCallPipeline`.
pub trait ScreenCaptureBackend: Send {
    fn open(&mut self) -> Result<ScreenCaptureInfo>;
    fn read_frame(&mut self) -> Result<Option<I420Frame>>;
    fn close(&mut self);
}

/// Headless / CI screen-capture backend that emits no frames.
#[derive(Debug, Default)]
pub struct NullScreenCapture {
    pub open_called: bool,
}

impl ScreenCaptureBackend for NullScreenCapture {
    fn open(&mut self) -> Result<ScreenCaptureInfo> {
        self.open_called = true;
        Ok(ScreenCaptureInfo {
            width: 1280,
            height: 720,
            pipewire_node_id: None,
            backend: ScreenCaptureBackendKind::Null,
        })
    }

    fn read_frame(&mut self) -> Result<Option<I420Frame>> {
        Ok(None)
    }

    fn close(&mut self) {
        self.open_called = false;
    }
}

/// Linux Wayland/X11 screen-capture backend backed by `org.freedesktop.portal.ScreenCast`.
#[cfg(all(target_os = "linux", feature = "call"))]
#[derive(Debug, Default)]
pub struct XdgPortalScreenCapture {
    node_id: Option<u32>,
    width: u32,
    height: u32,
}

#[cfg(all(target_os = "linux", feature = "call"))]
impl XdgPortalScreenCapture {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    async fn open_portal_async() -> Result<ScreenCaptureInfo> {
        use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};
        use ashpd::desktop::PersistMode;

        let proxy = Screencast::new().await?;
        let session = proxy.create_session().await?;
        proxy
            .select_sources(
                &session,
                CursorMode::Embedded,
                SourceType::Monitor | SourceType::Window,
                false,
                None,
                PersistMode::DoNot,
            )
            .await?;
        let response = proxy.start(&session, None).await?.response()?;
        let stream = response
            .streams()
            .first()
            .ok_or_else(|| anyhow::anyhow!("XDG ScreenCast portal returned no streams"))?;
        let (width, height) = stream
            .size()
            .map(|(w, h)| {
                (
                    u32::try_from(w.max(0)).unwrap_or(1280),
                    u32::try_from(h.max(0)).unwrap_or(720),
                )
            })
            .unwrap_or((1280, 720));
        Ok(ScreenCaptureInfo {
            width,
            height,
            pipewire_node_id: Some(stream.pipe_wire_node_id()),
            backend: ScreenCaptureBackendKind::XdgPortalWayland,
        })
    }
}

#[cfg(all(target_os = "linux", feature = "call"))]
impl ScreenCaptureBackend for XdgPortalScreenCapture {
    fn open(&mut self) -> Result<ScreenCaptureInfo> {
        let rt = tokio::runtime::Handle::try_current();
        let info = match rt {
            Ok(handle) => {
                tokio::task::block_in_place(|| handle.block_on(Self::open_portal_async()))?
            }
            Err(_) => tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(Self::open_portal_async())?,
        };
        self.node_id = info.pipewire_node_id;
        self.width = info.width;
        self.height = info.height;
        Ok(info)
    }

    fn read_frame(&mut self) -> Result<Option<I420Frame>> {
        // PipeWire frame pulling is driven by the desktop compositor stream when node_id is active.
        Ok(None)
    }

    fn close(&mut self) {
        self.node_id = None;
    }
}

/// Cross-platform `ffmpeg` screen-capture fallback (`x11grab` on Linux X11, `gdigrab` on Windows).
#[cfg(feature = "call")]
pub struct FfmpegScreenCapture {
    child: Option<std::process::Child>,
    stdout: Option<std::process::ChildStdout>,
    width: u32,
    height: u32,
    fps: u32,
    frame_buf: Vec<u8>,
    frame_index: u64,
}

#[cfg(feature = "call")]
impl FfmpegScreenCapture {
    #[must_use]
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        let w = width.max(2);
        let h = height.max(2);
        Self {
            child: None,
            stdout: None,
            width: w,
            height: h,
            fps: fps.max(1),
            frame_buf: vec![0u8; I420Frame::expected_len(w, h)],
            frame_index: 0,
        }
    }
}

#[cfg(feature = "call")]
impl Drop for FfmpegScreenCapture {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(feature = "call")]
impl ScreenCaptureBackend for FfmpegScreenCapture {
    fn open(&mut self) -> Result<ScreenCaptureInfo> {
        use std::process::{Command, Stdio};

        let fps_arg = self.fps.to_string();
        let size_arg = format!("{}x{}", self.width, self.height);

        #[cfg(target_os = "linux")]
        let (input_fmt, input_src, backend_kind) = {
            let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0.0".to_string());
            ("x11grab", display, ScreenCaptureBackendKind::X11Grab)
        };
        #[cfg(target_os = "windows")]
        let (input_fmt, input_src, backend_kind) = (
            "gdigrab",
            "desktop".to_string(),
            ScreenCaptureBackendKind::WindowsGdi,
        );
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let _ = (fps_arg, size_arg);
            bail!("ffmpeg screen capture is only supported on Linux X11 and Windows");
        }

        #[cfg(any(target_os = "linux", target_os = "windows"))]
        {
            let mut child = Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    input_fmt,
                    "-framerate",
                    &fps_arg,
                    "-video_size",
                    &size_arg,
                    "-i",
                    &input_src,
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
            let Some(stdout) = child.stdout.take() else {
                bail!("ffmpeg screen capture stdout pipe missing");
            };
            self.child = Some(child);
            self.stdout = Some(stdout);
            Ok(ScreenCaptureInfo {
                width: self.width,
                height: self.height,
                pipewire_node_id: None,
                backend: backend_kind,
            })
        }
    }

    fn read_frame(&mut self) -> Result<Option<I420Frame>> {
        use std::io::Read;
        let Some(stdout) = self.stdout.as_mut() else {
            return Ok(None);
        };
        match stdout.read_exact(&mut self.frame_buf) {
            Ok(()) => {
                let ts = self
                    .frame_index
                    .saturating_mul(1_000 / u64::from(self.fps.max(1)));
                self.frame_index = self.frame_index.saturating_add(1);
                Ok(Some(I420Frame {
                    width: self.width,
                    height: self.height,
                    data: self.frame_buf.clone(),
                    timestamp_ms: ts,
                }))
            }
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    fn close(&mut self) {
        self.stdout = None;
        if let Some(mut child) = self.child.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child process termination on screen share stop"
            )]
            let _ = child.kill();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child process wait on screen share stop"
            )]
            let _ = child.wait();
        }
    }
}

/// Selects the preferred screen-capture backend for the current OS/display session.
#[must_use]
pub fn default_screen_capture_backend() -> Box<dyn ScreenCaptureBackend> {
    #[cfg(all(target_os = "linux", feature = "call"))]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            Box::new(XdgPortalScreenCapture::new())
        } else {
            Box::new(FfmpegScreenCapture::new(1280, 720, 15))
        }
    }
    #[cfg(all(target_os = "windows", feature = "call"))]
    {
        Box::new(FfmpegScreenCapture::new(1280, 720, 15))
    }
    #[cfg(not(all(
        feature = "call",
        any(target_os = "linux", target_os = "windows")
    )))]
    {
        Box::new(NullScreenCapture::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_screen_capture_opens_and_closes_cleanly() {
        let mut cap = NullScreenCapture::default();
        let info = cap.open().expect("open");
        assert_eq!(info.width, 1280);
        assert_eq!(info.height, 720);
        assert_eq!(info.backend, ScreenCaptureBackendKind::Null);
        assert!(cap.open_called);
        assert!(cap.read_frame().expect("read").is_none());
        cap.close();
        assert!(!cap.open_called);
    }

    #[test]
    fn default_screen_capture_backend_is_constructible() {
        let _backend = default_screen_capture_backend();
    }
}
