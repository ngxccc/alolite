//! Screen-sharing capture abstraction (`#197`) for `VideoMediaSession`.
//!
//! Supports XDG Desktop Portal (`ashpd::desktop::screencast::Screencast` + PipeWire via
//! `gst-launch-1.0`) on Wayland, `ffmpeg` `x11grab`/`gdigrab` on X11/Windows, and
//! `NullScreenCapture` for headless/CI tests.

#[cfg(feature = "call")]
use std::io::Read;
#[cfg(feature = "call")]
use std::process::{Child, Command, Stdio};
#[cfg(feature = "call")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "call")]
use std::sync::{mpsc, Arc, Mutex};
#[cfg(feature = "call")]
use std::thread::JoinHandle;
#[cfg(feature = "call")]
use std::time::Duration;

use anyhow::Result;
#[cfg(feature = "call")]
use anyhow::{bail, Context};

use super::video::I420Frame;

#[cfg(feature = "call")]
const DEFAULT_SCREEN_WIDTH: u32 = 1280;
#[cfg(feature = "call")]
const DEFAULT_SCREEN_HEIGHT: u32 = 720;
#[cfg(feature = "call")]
const DEFAULT_SCREEN_FPS: u32 = 15;
#[cfg(all(target_os = "linux", feature = "call"))]
const PORTAL_OPEN_TIMEOUT: Duration = Duration::from_secs(60);
#[cfg(feature = "call")]
const READER_JOIN_TIMEOUT: Duration = Duration::from_millis(200);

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

/// Pluggable screen-capture backend feeding `I420Frame`s into `VideoMediaSession`.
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

/// Non-blocking background reader for a child process streaming raw `I420` frames on stdout.
#[cfg(feature = "call")]
struct ChildPipeFrameReader {
    stop_flag: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    rx: mpsc::Receiver<I420Frame>,
    done_rx: mpsc::Receiver<()>,
    reader_thread: Option<JoinHandle<()>>,
}

#[cfg(feature = "call")]
impl ChildPipeFrameReader {
    fn spawn(mut child: Child, width: u32, height: u32, fps: u32) -> Result<Self> {
        let Some(mut stdout) = child.stdout.take() else {
            terminate_child(&mut child);
            bail!("screen capture stdout pipe missing");
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let child_shared = Arc::new(Mutex::new(Some(child)));
        let child_for_thread = Arc::clone(&child_shared);
        let (tx, rx) = mpsc::sync_channel::<I420Frame>(2);
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let expected_len = I420Frame::expected_len(width, height);
        let frame_step_ms = u64::from(1_000 / fps.max(1));

        let thread_guard = crate::teardown::track_thread();
        let reader_thread = match std::thread::Builder::new()
            .name("alolite-screen-cap".to_string())
            .spawn(move || {
                let _guard = thread_guard;
                let _done_tx = done_tx;
                let mut buf = vec![0u8; expected_len];
                let mut frame_index: u64 = 0;
                while !stop_clone.load(Ordering::Acquire) {
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let ts = frame_index.saturating_mul(frame_step_ms);
                    frame_index = frame_index.saturating_add(1);
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort frame drop when screen capture channel is full"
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
                    terminate_child(&mut c);
                }
            }) {
            Ok(jh) => jh,
            Err(err) => {
                let child_opt = child_shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(mut c) = child_opt {
                    terminate_child(&mut c);
                }
                return Err(err.into());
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

    fn read_latest(&mut self) -> Option<I420Frame> {
        let mut latest = None;
        while let Ok(frame) = self.rx.try_recv() {
            latest = Some(frame);
        }
        latest
    }

    fn close(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(ref mut c) = *self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort child kill to unblock blocking stdout read"
            )]
            let _ = c.kill();
        }
        if let Some(handle) = self.reader_thread.take() {
            if self.done_rx.recv_timeout(READER_JOIN_TIMEOUT).is_ok() {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort join after screen capture reader thread signaled exit"
                )]
                let _ = handle.join();
            }
        }
        let child_opt = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(mut c) = child_opt {
            terminate_child(&mut c);
        }
    }
}

#[cfg(feature = "call")]
impl Drop for ChildPipeFrameReader {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(feature = "call")]
fn terminate_child(child: &mut Child) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort child process termination on screen share stop"
    )]
    let _ = child.kill();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort child process reap on screen share stop"
    )]
    let _ = child.wait();
}

/// Linux Wayland screen-capture backend backed by `org.freedesktop.portal.ScreenCast`
/// and `gst-launch-1.0` (`pipewiresrc`).
#[cfg(all(target_os = "linux", feature = "call"))]
pub struct XdgPortalScreenCapture {
    node_id: Option<u32>,
    width: u32,
    height: u32,
    fps: u32,
    portal_stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
    portal_thread: Option<JoinHandle<()>>,
    reader: Option<ChildPipeFrameReader>,
}

#[cfg(all(target_os = "linux", feature = "call"))]
impl Default for XdgPortalScreenCapture {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(target_os = "linux", feature = "call"))]
impl XdgPortalScreenCapture {
    #[must_use]
    pub fn new() -> Self {
        Self {
            node_id: None,
            width: DEFAULT_SCREEN_WIDTH,
            height: DEFAULT_SCREEN_HEIGHT,
            fps: DEFAULT_SCREEN_FPS,
            portal_stop_tx: None,
            portal_thread: None,
            reader: None,
        }
    }

    async fn negotiate_portal() -> Result<(
        ScreenCaptureInfo,
        ashpd::desktop::Session<ashpd::desktop::screencast::Screencast>,
    )> {
        use ashpd::desktop::screencast::{
            CursorMode, Screencast, SelectSourcesOptions, SourceType, StartCastOptions,
        };
        use ashpd::desktop::{CreateSessionOptions, PersistMode};

        let proxy = Screencast::new().await?;
        let session = proxy
            .create_session(CreateSessionOptions::default())
            .await?;
        proxy
            .select_sources(
                &session,
                SelectSourcesOptions::default()
                    .set_cursor_mode(CursorMode::EMBEDDED)
                    .set_sources(SourceType::MONITOR | SourceType::WINDOW)
                    .set_multiple(false)
                    .set_persist_mode(PersistMode::DoNot),
            )
            .await?
            .response()?;
        let response = proxy
            .start(&session, None, StartCastOptions::default())
            .await?
            .response()?;
        let stream = response
            .streams()
            .first()
            .ok_or_else(|| anyhow::anyhow!("XDG ScreenCast portal returned no streams"))?;
        let (raw_w, raw_h) = stream
            .size()
            .map(|(w, h)| {
                (
                    u32::try_from(w.max(2)).unwrap_or(DEFAULT_SCREEN_WIDTH),
                    u32::try_from(h.max(2)).unwrap_or(DEFAULT_SCREEN_HEIGHT),
                )
            })
            .unwrap_or((DEFAULT_SCREEN_WIDTH, DEFAULT_SCREEN_HEIGHT));
        // Round down to even dimensions for I420 chroma subsampling.
        let width = (raw_w & !1).max(2);
        let height = (raw_h & !1).max(2);
        let info = ScreenCaptureInfo {
            width,
            height,
            pipewire_node_id: Some(stream.pipe_wire_node_id()),
            backend: ScreenCaptureBackendKind::XdgPortalWayland,
        };
        Ok((info, session))
    }

    fn spawn_pipewire_reader(
        node_id: u32,
        width: u32,
        height: u32,
        fps: u32,
    ) -> Result<ChildPipeFrameReader> {
        let caps =
            format!("video/x-raw,format=I420,width={width},height={height},framerate={fps}/1");
        let path_arg = format!("path={node_id}");
        let child = Command::new("gst-launch-1.0")
            .args([
                "-q",
                "pipewiresrc",
                &path_arg,
                "do-timestamp=true",
                "!",
                "videoconvert",
                "!",
                "videoscale",
                "!",
                &caps,
                "!",
                "fdsink",
                "fd=1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context(
                "gst-launch-1.0 (gstreamer + pipewire plugin) is required for Wayland screen capture",
            )?;
        ChildPipeFrameReader::spawn(child, width, height, fps)
    }
}

#[cfg(all(target_os = "linux", feature = "call"))]
impl Drop for XdgPortalScreenCapture {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(all(target_os = "linux", feature = "call"))]
impl ScreenCaptureBackend for XdgPortalScreenCapture {
    fn open(&mut self) -> Result<ScreenCaptureInfo> {
        self.close();

        let (ready_tx, ready_rx) = mpsc::channel::<Result<ScreenCaptureInfo>>();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let thread_guard = crate::teardown::track_thread();

        let portal_thread = std::thread::Builder::new()
            .name("alolite-xdg-portal".to_string())
            .spawn(move || {
                let _guard = thread_guard;
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "caller may have already timed out waiting for portal startup"
                        )]
                        let _ = ready_tx.send(Err(err.into()));
                        return;
                    }
                };
                rt.block_on(async move {
                    let negotiated =
                        tokio::time::timeout(PORTAL_OPEN_TIMEOUT, Self::negotiate_portal()).await;
                    match negotiated {
                        Ok(Ok((info, session))) => {
                            if ready_tx.send(Ok(info)).is_ok() {
                                // Keep the XDG Portal session alive until `close()` signals stop.
                                #[allow(
                                    clippy::let_underscore_must_use,
                                    reason = "both explicit send and sender drop signal portal shutdown"
                                )]
                                let _ = stop_rx.await;
                            }
                            #[allow(
                                clippy::let_underscore_must_use,
                                reason = "best-effort XDG Portal session close on screen share stop"
                            )]
                            let _ = session.close().await;
                        }
                        Ok(Err(err)) => {
                            #[allow(
                                clippy::let_underscore_must_use,
                                reason = "caller may have already timed out waiting for portal startup"
                            )]
                            let _ = ready_tx.send(Err(err));
                        }
                        Err(_) => {
                            #[allow(
                                clippy::let_underscore_must_use,
                                reason = "caller may have already timed out waiting for portal startup"
                            )]
                            let _ = ready_tx.send(Err(anyhow::anyhow!(
                                "XDG ScreenCast portal timed out after {}s",
                                PORTAL_OPEN_TIMEOUT.as_secs()
                            )));
                        }
                    }
                });
            })?;

        let info = match ready_rx.recv_timeout(PORTAL_OPEN_TIMEOUT + Duration::from_secs(2)) {
            Ok(Ok(info)) => info,
            Ok(Err(err)) => {
                drop(stop_tx);
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort join of portal thread after failed negotiation"
                )]
                let _ = portal_thread.join();
                return Err(err);
            }
            Err(_) => {
                drop(stop_tx);
                bail!("XDG ScreenCast portal did not respond in time");
            }
        };

        let Some(node_id) = info.pipewire_node_id else {
            drop(stop_tx);
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort join of portal thread when node_id is absent"
            )]
            let _ = portal_thread.join();
            bail!("XDG ScreenCast portal returned no PipeWire node id");
        };

        let reader = match Self::spawn_pipewire_reader(node_id, info.width, info.height, self.fps) {
            Ok(reader) => reader,
            Err(err) => {
                drop(stop_tx);
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort join of portal thread after PipeWire reader failure"
                )]
                let _ = portal_thread.join();
                return Err(err);
            }
        };

        self.node_id = Some(node_id);
        self.width = info.width;
        self.height = info.height;
        self.portal_stop_tx = Some(stop_tx);
        self.portal_thread = Some(portal_thread);
        self.reader = Some(reader);
        Ok(info)
    }

    fn read_frame(&mut self) -> Result<Option<I420Frame>> {
        Ok(self
            .reader
            .as_mut()
            .and_then(ChildPipeFrameReader::read_latest))
    }

    fn close(&mut self) {
        if let Some(mut reader) = self.reader.take() {
            reader.close();
        }
        if let Some(stop_tx) = self.portal_stop_tx.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "portal thread may already have exited"
            )]
            let _ = stop_tx.send(());
        }
        if let Some(handle) = self.portal_thread.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort join of XDG Portal session thread on stop"
            )]
            let _ = handle.join();
        }
        self.node_id = None;
    }
}

/// Cross-platform `ffmpeg` screen-capture backend (`x11grab` on Linux X11, `gdigrab` on Windows).
#[cfg(feature = "call")]
pub struct FfmpegScreenCapture {
    reader: Option<ChildPipeFrameReader>,
    width: u32,
    height: u32,
    fps: u32,
}

#[cfg(feature = "call")]
impl FfmpegScreenCapture {
    #[must_use]
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        let w = (width.max(2)) & !1;
        let h = (height.max(2)) & !1;
        Self {
            reader: None,
            width: w.max(2),
            height: h.max(2),
            fps: fps.max(1),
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
        self.close();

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
            let child = Command::new("ffmpeg")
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
                .spawn()
                .context("ffmpeg is required for X11/Windows screen capture")?;
            let reader = ChildPipeFrameReader::spawn(child, self.width, self.height, self.fps)?;
            self.reader = Some(reader);
            Ok(ScreenCaptureInfo {
                width: self.width,
                height: self.height,
                pipewire_node_id: None,
                backend: backend_kind,
            })
        }
    }

    fn read_frame(&mut self) -> Result<Option<I420Frame>> {
        Ok(self
            .reader
            .as_mut()
            .and_then(ChildPipeFrameReader::read_latest))
    }

    fn close(&mut self) {
        if let Some(mut reader) = self.reader.take() {
            reader.close();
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
            Box::new(FfmpegScreenCapture::new(
                DEFAULT_SCREEN_WIDTH,
                DEFAULT_SCREEN_HEIGHT,
                DEFAULT_SCREEN_FPS,
            ))
        }
    }
    #[cfg(all(target_os = "windows", feature = "call"))]
    {
        Box::new(FfmpegScreenCapture::new(
            DEFAULT_SCREEN_WIDTH,
            DEFAULT_SCREEN_HEIGHT,
            DEFAULT_SCREEN_FPS,
        ))
    }
    #[cfg(not(all(feature = "call", any(target_os = "linux", target_os = "windows"))))]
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
