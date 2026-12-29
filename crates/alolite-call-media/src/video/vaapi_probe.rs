//! Lightweight Linux VAAPI H.264 hardware-acceleration probe with software fallback (Refs #460).

use std::path::{Path, PathBuf};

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

/// Pure selector choosing VAAPI only when a DRM render node, `libva`, and a VAAPI driver exist.
pub fn select_linux_video_accel(
    render_nodes: &[PathBuf],
    has_libva_loader: bool,
    has_vaapi_driver: bool,
) -> VaapiProbeResult {
    let Some(first_node) = render_nodes.first() else {
        return VaapiProbeResult {
            backend: VideoAccelBackend::SoftwareFallback,
            render_node: None,
            reason: "no /dev/dri/renderD* node detected; falling back to software H.264",
        };
    };
    if !has_libva_loader {
        return VaapiProbeResult {
            backend: VideoAccelBackend::SoftwareFallback,
            render_node: Some(first_node.clone()),
            reason:
                "DRM render node found but libva.so.2 is missing; falling back to software H.264",
        };
    }
    if !has_vaapi_driver {
        return VaapiProbeResult {
            backend: VideoAccelBackend::SoftwareFallback,
            render_node: Some(first_node.clone()),
            reason: "DRM render node and libva.so.2 found but no *_drv_video.so driver detected; falling back to software H.264",
        };
    }
    VaapiProbeResult {
        backend: VideoAccelBackend::Vaapi,
        render_node: Some(first_node.clone()),
        reason: "DRM render node, libva.so.2 loader, and VAAPI driver detected",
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

/// Checks common Linux library search paths for the `libva.so.2` runtime loader.
pub fn has_system_libva() -> bool {
    const CANDIDATES: &[&str] = &[
        "/usr/lib/libva.so.2",
        "/usr/lib64/libva.so.2",
        "/usr/lib/x86_64-linux-gnu/libva.so.2",
        "/usr/lib/aarch64-linux-gnu/libva.so.2",
    ];
    CANDIDATES.iter().any(|p| Path::new(p).exists())
}

fn is_vaapi_driver_file(name: &str) -> bool {
    name.ends_with("_drv_video.so")
}

/// Checks `LIBVA_DRIVERS_PATH` and standard DRI directories for a `*_drv_video.so` driver.
pub fn has_vaapi_driver() -> bool {
    const DEFAULT_DIRS: &[&str] = &[
        "/usr/lib/dri",
        "/usr/lib64/dri",
        "/usr/lib/x86_64-linux-gnu/dri",
        "/usr/lib/aarch64-linux-gnu/dri",
    ];

    let env_dirs = std::env::var_os("LIBVA_DRIVERS_PATH")
        .map(|raw| std::env::split_paths(&raw).collect::<Vec<_>>())
        .unwrap_or_default();

    let all_dirs = env_dirs
        .iter()
        .map(PathBuf::as_path)
        .chain(DEFAULT_DIRS.iter().map(Path::new));

    for dir in all_dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        if entries
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_str().is_some_and(is_vaapi_driver_file))
        {
            return true;
        }
    }
    false
}

/// Probes Linux VAAPI availability, returning [`VideoAccelBackend::SoftwareFallback`] on any miss.
pub fn probe_linux_vaapi() -> VaapiProbeResult {
    let nodes = list_drm_render_nodes();
    select_linux_video_accel(&nodes, has_system_libva(), has_vaapi_driver())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_vaapi_only_when_render_node_loader_and_driver_exist() {
        let node = PathBuf::from("/dev/dri/renderD128");
        let ok = select_linux_video_accel(std::slice::from_ref(&node), true, true);
        assert_eq!(ok.backend, VideoAccelBackend::Vaapi);
        assert_eq!(ok.render_node.as_ref(), Some(&node));

        let no_driver = select_linux_video_accel(std::slice::from_ref(&node), true, false);
        assert_eq!(no_driver.backend, VideoAccelBackend::SoftwareFallback);
        assert_eq!(no_driver.render_node.as_ref(), Some(&node));

        let no_loader = select_linux_video_accel(std::slice::from_ref(&node), false, true);
        assert_eq!(no_loader.backend, VideoAccelBackend::SoftwareFallback);
        assert_eq!(no_loader.render_node.as_ref(), Some(&node));

        let no_node = select_linux_video_accel(&[], true, true);
        assert_eq!(no_node.backend, VideoAccelBackend::SoftwareFallback);
        assert!(no_node.render_node.is_none());
    }

    #[test]
    fn matches_standard_vaapi_driver_filenames() {
        assert!(is_vaapi_driver_file("iHD_drv_video.so"));
        assert!(is_vaapi_driver_file("radeonsi_drv_video.so"));
        assert!(!is_vaapi_driver_file("libva.so.2"));
    }
}
