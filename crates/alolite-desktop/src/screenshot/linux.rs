use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use alolite_core::logger;
use tokio::process::Command;
use tokio::time::timeout;
use url::Url;
use zbus::export::futures_core::Stream;
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

use super::CAPTURE_TIMEOUT;

static PORTAL_SCREENSHOT_UNAVAILABLE: AtomicBool = AtomicBool::new(false);
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisplaySession {
    Wayland,
    X11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortalResponse {
    Success,
    Cancelled,
    Error(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BackendOutcome {
    Captured(Vec<u8>),
    Cancelled,
    Unavailable(String),
    Failed(String),
}

fn detect_display_session(
    wayland_display: Option<&str>,
    xdg_session_type: Option<&str>,
) -> DisplaySession {
    if wayland_display.is_some_and(|v| !v.trim().is_empty()) {
        return DisplaySession::Wayland;
    }
    if xdg_session_type.is_some_and(|v| v.trim().eq_ignore_ascii_case("wayland")) {
        return DisplaySession::Wayland;
    }
    DisplaySession::X11
}

fn prefers_wlroots_slurp_grim(
    niri_socket: Option<&str>,
    hyprland_sig: Option<&str>,
    swaysock: Option<&str>,
) -> bool {
    [niri_socket, hyprland_sig, swaysock]
        .into_iter()
        .flatten()
        .any(|v| !v.trim().is_empty())
}

fn classify_portal_response(code: u32) -> PortalResponse {
    match code {
        0 => PortalResponse::Success,
        1 | 2 => PortalResponse::Cancelled,
        other => PortalResponse::Error(other),
    }
}

fn decode_portal_file_uri(uri: &str) -> Result<PathBuf, String> {
    let parsed = Url::parse(uri).map_err(|err| format!("URI ảnh chụp không hợp lệ: {err}"))?;
    if parsed.scheme() != "file" {
        return Err(format!("Scheme URI không được hỗ trợ: {}", parsed.scheme()));
    }
    parsed
        .to_file_path()
        .map_err(|()| "Không thể chuyển đổi file:// URI sang đường dẫn cục bộ.".to_string())
}

fn current_effective_uid() -> Option<u32> {
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

fn resolve_private_temp_dir() -> PathBuf {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !runtime_dir.is_empty() {
            return PathBuf::from(runtime_dir).join("alolite-tmp");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".cache").join("alolite-tmp");
        }
    }
    let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
    std::env::temp_dir().join(format!("alolite-tmp-{owner_tag}"))
}

fn ensure_private_temp_dir() -> Result<PathBuf, String> {
    let dir = resolve_private_temp_dir();
    if let Err(err) = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
    {
        if err.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(format!("Không thể tạo thư mục tạm ảnh chụp: {err}"));
        }
    }

    let meta = std::fs::symlink_metadata(&dir)
        .map_err(|err| format!("Không thể kiểm tra thư mục tạm ảnh chụp: {err}"))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("Đường dẫn thư mục tạm ảnh chụp không hợp lệ.".to_string());
    }
    if let Some(uid) = current_effective_uid() {
        if meta.uid() != uid {
            return Err("Thư mục tạm ảnh chụp không thuộc quyền sở hữu của người dùng hiện tại.".to_string());
        }
    }

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|err| format!("Không thể đặt quyền truy cập thư mục tạm ảnh chụp: {err}"))?;
    Ok(dir)
}

fn create_private_temp_png_path(prefix: &str) -> Result<PathBuf, String> {
    let dir = ensure_private_temp_dir()?;
    let pid = std::process::id();

    for _ in 0..8 {
        let nanos = alolite_core::clock::now_nanos();
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("alolite_{prefix}_{pid}_{nanos}_{seq}.png"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(_file) => return Ok(path),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("Không thể tạo tệp tạm ảnh chụp: {err}")),
        }
    }

    Err("Không thể tạo tên tệp tạm ảnh chụp duy nhất.".to_string())
}

async fn cleanup_temp_file(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of AloLite-owned temporary screenshot file"
    )]
    // Ignore missing-file errors when user cancelled before the tool wrote output.
    let _ = tokio::fs::remove_file(path).await;
}

async fn next_signal(stream: &mut zbus::proxy::SignalStream<'_>) -> Option<zbus::Message> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

async fn capture_via_xdg_portal() -> BackendOutcome {
    if PORTAL_SCREENSHOT_UNAVAILABLE.load(Ordering::Acquire) {
        return BackendOutcome::Unavailable(
            "XDG Screenshot portal previously unavailable".to_string(),
        );
    }

    let outcome = capture_via_xdg_portal_uncached().await;
    if matches!(outcome, BackendOutcome::Unavailable(_)) {
        PORTAL_SCREENSHOT_UNAVAILABLE.store(true, Ordering::Release);
    }
    outcome
}

async fn capture_via_xdg_portal_uncached() -> BackendOutcome {
    let Some(conn) = crate::linux_dbus::session_connection(std::time::Duration::from_secs(3)).await
    else {
        return BackendOutcome::Unavailable("D-Bus session unavailable".to_string());
    };

    let Some(unique_name) = conn.unique_name() else {
        return BackendOutcome::Unavailable("D-Bus connection missing unique name".to_string());
    };
    let sender_segment = unique_name
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let nanos = alolite_core::clock::now_nanos();
    let handle_token = format!("alolite_cap_{}_{nanos}", std::process::id());
    let request_path =
        format!("/org/freedesktop/portal/desktop/request/{sender_segment}/{handle_token}");

    let request_proxy = match zbus::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        request_path.as_str(),
        "org.freedesktop.portal.Request",
    )
    .await
    {
        Ok(p) => p,
        Err(err) => {
            return BackendOutcome::Unavailable(format!("Portal Request proxy error: {err}"))
        }
    };

    let mut response_stream = match request_proxy.receive_signal("Response").await {
        Ok(s) => s,
        Err(err) => {
            return BackendOutcome::Unavailable(format!(
                "Portal Response subscription error: {err}"
            ));
        }
    };

    let screenshot_proxy = match zbus::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Screenshot",
    )
    .await
    {
        Ok(p) => p,
        Err(err) => {
            return BackendOutcome::Unavailable(format!("Portal Screenshot proxy error: {err}"));
        }
    };

    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(handle_token.as_str()));
    options.insert("modal", Variant::from(true));
    options.insert("interactive", Variant::from(true));

    let call_res: zbus::Result<OwnedObjectPath> =
        screenshot_proxy.call("Screenshot", &("", options)).await;
    if let Err(err) = call_res {
        return BackendOutcome::Unavailable(format!("XDG Screenshot portal unavailable: {err}"));
    }

    let signal_msg = match timeout(CAPTURE_TIMEOUT, next_signal(&mut response_stream)).await {
        Ok(Some(msg)) => msg,
        Ok(None) => {
            return BackendOutcome::Failed(
                "Kênh phản hồi XDG Screenshot Portal đã đóng.".to_string(),
            );
        }
        Err(_elapsed) => {
            return BackendOutcome::Failed(
                "Quá thời gian chờ chụp màn hình (60 giây).".to_string(),
            );
        }
    };

    let (response_code, results): (u32, HashMap<String, OwnedVariant>) =
        match signal_msg.body().deserialize() {
            Ok(parsed) => parsed,
            Err(err) => {
                return BackendOutcome::Failed(format!(
                    "Không thể giải mã phản hồi XDG Screenshot Portal: {err}"
                ));
            }
        };

    match classify_portal_response(response_code) {
        PortalResponse::Cancelled => BackendOutcome::Cancelled,
        PortalResponse::Error(code) => {
            BackendOutcome::Failed(format!("XDG Screenshot Portal trả về mã lỗi {code}."))
        }
        PortalResponse::Success => {
            let uri = results
                .get("uri")
                .and_then(|v| String::try_from(v.clone()).ok());
            let Some(uri) = uri else {
                return BackendOutcome::Failed(
                    "XDG Screenshot Portal không trả về đường dẫn ảnh.".to_string(),
                );
            };
            let path = match decode_portal_file_uri(&uri) {
                Ok(p) => p,
                Err(err) => return BackendOutcome::Failed(err),
            };
            // Never unlink Portal-returned paths: GNOME and KDE store captures in Pictures.
            match tokio::fs::read(&path).await {
                Ok(bytes) if !bytes.is_empty() => BackendOutcome::Captured(bytes),
                Ok(_) => BackendOutcome::Cancelled,
                Err(err) => BackendOutcome::Failed(format!("Không thể đọc ảnh từ Portal: {err}")),
            }
        }
    }
}

async fn capture_via_slurp_grim() -> BackendOutcome {
    let mut slurp = Command::new("slurp");
    slurp.kill_on_drop(true);
    let slurp_out = match timeout(CAPTURE_TIMEOUT, slurp.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            return BackendOutcome::Unavailable("slurp not found".to_string());
        }
        Ok(Err(err)) => return BackendOutcome::Failed(format!("slurp error: {err}")),
        Err(_elapsed) => {
            return BackendOutcome::Failed(
                "Quá thời gian chờ chọn vùng chụp (60 giây).".to_string(),
            );
        }
    };

    if !slurp_out.status.success() {
        return BackendOutcome::Cancelled;
    }

    let geometry = String::from_utf8_lossy(&slurp_out.stdout)
        .trim()
        .to_string();
    if geometry.is_empty() {
        return BackendOutcome::Cancelled;
    }

    let mut grim = Command::new("grim");
    grim.arg("-g").arg(&geometry).arg("-").kill_on_drop(true);

    let grim_out = match timeout(CAPTURE_TIMEOUT, grim.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            return BackendOutcome::Unavailable("grim not found".to_string());
        }
        Ok(Err(err)) => {
            return BackendOutcome::Failed(format!("grim error: {err}"));
        }
        Err(_elapsed) => {
            return BackendOutcome::Failed(
                "Quá thời gian chờ chụp màn hình (60 giây).".to_string(),
            );
        }
    };

    if !grim_out.status.success() {
        return BackendOutcome::Failed("grim không thể chụp vùng đã chọn.".to_string());
    }

    if grim_out.stdout.is_empty() {
        BackendOutcome::Cancelled
    } else {
        BackendOutcome::Captured(grim_out.stdout)
    }
}

async fn run_cli_to_temp_file<I, S>(program: &str, args: I, tmp_path: &Path) -> BackendOutcome
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = Command::new(program);
    cmd.args(args).kill_on_drop(true);

    let output = match timeout(CAPTURE_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            cleanup_temp_file(tmp_path).await;
            return BackendOutcome::Unavailable(format!("{program} not found"));
        }
        Ok(Err(err)) => {
            cleanup_temp_file(tmp_path).await;
            return BackendOutcome::Failed(format!("Không thể chạy {program}: {err}"));
        }
        Err(_elapsed) => {
            cleanup_temp_file(tmp_path).await;
            return BackendOutcome::Failed(
                "Quá thời gian chờ chụp màn hình (60 giây).".to_string(),
            );
        }
    };

    let data = tokio::fs::read(tmp_path).await;
    cleanup_temp_file(tmp_path).await;

    match data {
        Ok(bytes) if !bytes.is_empty() && output.status.success() => {
            BackendOutcome::Captured(bytes)
        }
        _ => BackendOutcome::Cancelled,
    }
}

async fn run_common_desktop_cli_fallbacks() -> BackendOutcome {
    let candidates: [(&str, &[&str]); 3] = [
        ("spectacle", &["-r", "-b", "-n", "-o"]),
        ("gnome-screenshot", &["-a", "-f"]),
        ("xfce4-screenshooter", &["-r", "-s"]),
    ];

    for (prog, prefix_args) in candidates {
        let tmp_path = match create_private_temp_png_path(prog) {
            Ok(path) => path,
            Err(err) => return BackendOutcome::Failed(err),
        };
        let mut args: Vec<std::ffi::OsString> =
            prefix_args.iter().map(std::ffi::OsString::from).collect();
        args.push(tmp_path.as_os_str().to_os_string());
        let outcome = run_cli_to_temp_file(prog, args, &tmp_path).await;
        if !matches!(outcome, BackendOutcome::Unavailable(_)) {
            return outcome;
        }
    }

    BackendOutcome::Unavailable("no desktop screenshot CLI available".to_string())
}

pub async fn capture_region_png() -> Result<Option<Vec<u8>>, String> {
    let wayland_env = std::env::var("WAYLAND_DISPLAY").ok();
    let session_type_env = std::env::var("XDG_SESSION_TYPE").ok();
    let session = detect_display_session(wayland_env.as_deref(), session_type_env.as_deref());

    match session {
        DisplaySession::Wayland => {
            let niri_socket = std::env::var("NIRI_SOCKET").ok();
            let hyprland_sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
            let swaysock = std::env::var("SWAYSOCK").ok();
            let prefer_slurp_grim = prefers_wlroots_slurp_grim(
                niri_socket.as_deref(),
                hyprland_sig.as_deref(),
                swaysock.as_deref(),
            );

            if prefer_slurp_grim {
                match capture_via_slurp_grim().await {
                    BackendOutcome::Captured(bytes) => return Ok(Some(bytes)),
                    BackendOutcome::Cancelled => return Ok(None),
                    BackendOutcome::Failed(err) => return Err(err),
                    BackendOutcome::Unavailable(reason) => {
                        logger::log_tag(
                            "screenshot",
                            logger::LogLevel::Info,
                            &format!(
                                "slurp/grim unavailable on wlroots/niri ({reason}); falling back to XDG portal"
                            ),
                        );
                    }
                }
            }

            let portal = capture_via_xdg_portal().await;
            match portal {
                BackendOutcome::Captured(bytes) => return Ok(Some(bytes)),
                BackendOutcome::Cancelled => return Ok(None),
                BackendOutcome::Failed(err) => return Err(err),
                BackendOutcome::Unavailable(reason) => {
                    logger::log_tag(
                        "screenshot",
                        logger::LogLevel::Info,
                        &format!(
                            "XDG portal unavailable on Wayland ({reason}); trying CLI fallbacks"
                        ),
                    );
                }
            }

            if !prefer_slurp_grim {
                match capture_via_slurp_grim().await {
                    BackendOutcome::Captured(bytes) => return Ok(Some(bytes)),
                    BackendOutcome::Cancelled => return Ok(None),
                    BackendOutcome::Failed(err) => return Err(err),
                    BackendOutcome::Unavailable(_) => {}
                }
            }

            match run_common_desktop_cli_fallbacks().await {
                BackendOutcome::Captured(bytes) => Ok(Some(bytes)),
                BackendOutcome::Cancelled => Ok(None),
                BackendOutcome::Failed(err) => Err(err),
                BackendOutcome::Unavailable(_) => Err(
                    "Không tìm thấy công cụ chụp màn hình Wayland. Vui lòng bật XDG Desktop Portal hoặc cài `grim` + `slurp`."
                        .to_string(),
                ),
            }
        }
        DisplaySession::X11 => {
            let x11_tools: [(&str, &[&str]); 2] = [("maim", &["-s"]), ("scrot", &["-s"])];
            for (prog, prefix_args) in x11_tools {
                let tmp_path = create_private_temp_png_path(prog)?;
                let mut args: Vec<std::ffi::OsString> =
                    prefix_args.iter().map(std::ffi::OsString::from).collect();
                args.push(tmp_path.as_os_str().to_os_string());
                match run_cli_to_temp_file(prog, args, &tmp_path).await {
                    BackendOutcome::Captured(bytes) => return Ok(Some(bytes)),
                    BackendOutcome::Cancelled => return Ok(None),
                    BackendOutcome::Failed(err) => return Err(err),
                    BackendOutcome::Unavailable(_) => {}
                }
            }

            match run_common_desktop_cli_fallbacks().await {
                BackendOutcome::Captured(bytes) => return Ok(Some(bytes)),
                BackendOutcome::Cancelled => return Ok(None),
                BackendOutcome::Failed(err) => return Err(err),
                BackendOutcome::Unavailable(_) => {}
            }

            let import_tmp = create_private_temp_png_path("import")?;
            match run_cli_to_temp_file("import", [import_tmp.as_os_str()], &import_tmp).await {
                BackendOutcome::Captured(bytes) => return Ok(Some(bytes)),
                BackendOutcome::Cancelled => return Ok(None),
                BackendOutcome::Failed(err) => return Err(err),
                BackendOutcome::Unavailable(_) => {}
            }

            match capture_via_xdg_portal().await {
                BackendOutcome::Captured(bytes) => Ok(Some(bytes)),
                BackendOutcome::Cancelled => Ok(None),
                BackendOutcome::Failed(err) => Err(err),
                BackendOutcome::Unavailable(_) => Err(
                    "Không tìm thấy công cụ chụp màn hình X11. Vui lòng cài `maim`, `scrot`, `spectacle`, hoặc `gnome-screenshot`."
                        .to_string(),
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_display_session_prefers_wayland_when_env_set() {
        assert_eq!(
            detect_display_session(Some("wayland-0"), Some("x11")),
            DisplaySession::Wayland
        );
        assert_eq!(
            detect_display_session(None, Some("wayland")),
            DisplaySession::Wayland
        );
        assert_eq!(
            detect_display_session(Some(""), Some("x11")),
            DisplaySession::X11
        );
        assert_eq!(detect_display_session(None, None), DisplaySession::X11);
    }

    #[test]
    fn prefers_wlroots_slurp_grim_checks_compositor_sockets() {
        assert!(prefers_wlroots_slurp_grim(
            Some("/run/user/1000/niri.sock"),
            None,
            None
        ));
        assert!(prefers_wlroots_slurp_grim(None, Some("abc"), None));
        assert!(prefers_wlroots_slurp_grim(
            None,
            None,
            Some("/tmp/sway.sock")
        ));
        assert!(!prefers_wlroots_slurp_grim(Some("  "), None, None));
        assert!(!prefers_wlroots_slurp_grim(None, None, None));
    }

    #[test]
    fn classify_portal_response_maps_success_cancel_and_error() {
        assert_eq!(classify_portal_response(0), PortalResponse::Success);
        assert_eq!(classify_portal_response(1), PortalResponse::Cancelled);
        assert_eq!(classify_portal_response(2), PortalResponse::Cancelled);
        assert_eq!(classify_portal_response(9), PortalResponse::Error(9));
    }

    #[test]
    fn decode_portal_file_uri_handles_percent_encoding_and_rejects_non_file_schemes() {
        let decoded = decode_portal_file_uri("file:///tmp/My%20Pictures/shot%201.png");
        assert_eq!(decoded, Ok(PathBuf::from("/tmp/My Pictures/shot 1.png")));
        assert!(decode_portal_file_uri("https://example.com/shot.png").is_err());
        assert!(decode_portal_file_uri("not a uri").is_err());
    }

    #[tokio::test]
    async fn cleanup_temp_file_removes_owned_file_and_ignores_missing() {
        let path = match create_private_temp_png_path("unit_cleanup") {
            Ok(p) => p,
            Err(err) => panic!("failed to create private temp png path: {err}"),
        };
        if let Some(parent) = path.parent() {
            let dir_mode = std::fs::symlink_metadata(parent)
                .map(|m| m.permissions().mode() & 0o777)
                .unwrap_or(0);
            assert_eq!(dir_mode, 0o700);
        }
        let file_mode = std::fs::symlink_metadata(&path)
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or(0);
        assert_eq!(file_mode, 0o600);
        assert!(tokio::fs::write(&path, b"tmp").await.is_ok());
        assert!(tokio::fs::try_exists(&path).await.unwrap_or(false));
        cleanup_temp_file(&path).await;
        assert!(!tokio::fs::try_exists(&path).await.unwrap_or(true));
        cleanup_temp_file(&path).await;
    }
}
