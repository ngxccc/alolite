//! Lightweight Linux VAAPI H.264 hardware-acceleration probe with software fallback (Refs #460).

use std::path::PathBuf;

/// Selected Linux H.264 acceleration backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoAccelBackend {
    Vaapi,
    SoftwareFallback,
}

/// Result of probing Linux VAAPI availability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaapiProbeResult {
    pub backend: VideoAccelBackend,
    pub render_node: Option<PathBuf>,
    pub reason: &'static str,
}

/// Pure selector choosing VAAPI only when both a DRM render node and VAAPI driver are available.
pub fn select_linux_video_accel(
    render_nodes: &[PathBuf],
    has_vaapi_driver: bool,
) -> VaapiProbeResult {
    let Some(first_node) = render_nodes.first() else {
        return VaapiProbeResult {
            backend: VideoAccelBackend::SoftwareFallback,
            render_node: None,
            reason: "no /dev/dri/renderD* node detected; falling back to software H.264",
        };
    };
    if !has_vaapi_driver {
        return VaapiProbeResult {
            backend: VideoAccelBackend::SoftwareFallback,
            render_node: Some(first_node.clone()),
            reason: "DRM render node found but no VAAPI driver library detected; falling back to software H.264",
        };
    }
    VaapiProbeResult {
        backend: VideoAccelBackend::Vaapi,
        render_node: Some(first_node.clone()),
        reason: "DRM render node and VAAPI driver library detected",
    }
}

/// Lists sorted `/dev/dri/renderD*` nodes without spawning subprocesses.
pub fn list_drm_render_nodes() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir("/dev/dri") else {
        return Vec::new();
    };
    let mut nodes: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|s| s.starts_with("renderD"))
        })
        .collect();
    nodes.sort();
    nodes
}

/// Checks common Linux library search paths for a VAAPI runtime (`libva.so.2`).
pub fn has_system_libva() -> bool {
    const CANDIDATES: &[&str] = &[
        "/usr/lib/libva.so.2",
        "/usr/lib64/libva.so.2",
        "/usr/lib/x86_64-linux-gnu/libva.so.2",
        "/usr/lib/aarch64-linux-gnu/libva.so.2",
    ];
    CANDIDATES.iter().any(|p| std::path::Path::new(p).exists())
}

/// Probes Linux VAAPI availability, returning [`VideoAccelBackend::SoftwareFallback`] on any miss.
pub fn probe_linux_vaapi() -> VaapiProbeResult {
    let nodes = list_drm_render_nodes();
    let has_va = has_system_libva();
    select_linux_video_accel(&nodes, has_va)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn selects_vaapi_only_when_render_node_and_driver_exist() {
        let node = PathBuf::from("/dev/dri/renderD128");
        let ok = select_linux_video_accel(std::slice::from_ref(&node), true);
        assert_eq!(ok.backend, VideoAccelBackend::Vaapi);
        assert_eq!(ok.render_node.as_ref(), Some(&node));

        let no_driver = select_linux_video_accel(std::slice::from_ref(&node), false);
        assert_eq!(no_driver.backend, VideoAccelBackend::SoftwareFallback);
        assert_eq!(no_driver.render_node.as_ref(), Some(&node));

        let no_node = select_linux_video_accel(&[], true);
        assert_eq!(no_node.backend, VideoAccelBackend::SoftwareFallback);
        assert!(no_node.render_node.is_none());
    }
}
