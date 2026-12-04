//! Screen-sharing capture abstraction (`#197`) for `VideoCallPipeline`.
//!
//! Uses XDG Desktop Portal (`ashpd::desktop::screencast::Screencast`) on Linux
//! (Wayland/X11) and provides `NullScreenCapture` for headless/CI tests.

use anyhow::Result;

use super::video::I420Frame;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenCaptureInfo {
    pub width: u32,
    pub height: u32,
    pub pipewire_node_id: Option<u32>,
}

/// Pluggable screen-capture backend feeding `RawI420Frame`s into `VideoCallPipeline`.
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
            .map(|(w, h)| (w.max(0) as u32, h.max(0) as u32))
            .unwrap_or((1280, 720));
        Ok(ScreenCaptureInfo {
            width,
            height,
            pipewire_node_id: Some(stream.pipe_wire_node_id()),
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
        // PipeWire stream frame pulling is wired by the platform media loop.
        Ok(None)
    }

    fn close(&mut self) {
        self.node_id = None;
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
        assert!(cap.open_called);
        assert!(cap.read_frame().expect("read").is_none());
        cap.close();
        assert!(!cap.open_called);
    }
}
