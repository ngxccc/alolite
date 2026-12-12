use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::logger::{log_tag, LogLevel};

pub const UPDATE_WAIT_PID_ARG: &str = "--wait-for-pid";
const WAIT_PID_POLL_INTERVAL: Duration = Duration::from_millis(50);
const WAIT_PID_SOCKET_GRACE: Duration = Duration::from_millis(100);
#[cfg(not(target_os = "linux"))]
const WAIT_PID_FALLBACK_SLEEP: Duration = Duration::from_millis(1200);

/// Builds CLI arguments for relaunching a replaced portable binary, stripping any stale
/// `--wait-for-pid` flags and appending the current process PID so the new instance waits
/// for the exiting process to release its single-instance lock.
pub fn build_restart_args(current_args: &[String], current_pid: u32) -> Vec<String> {
    let mut out = Vec::with_capacity(current_args.len() + 1);
    let mut skip_next = false;
    for arg in current_args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if arg == UPDATE_WAIT_PID_ARG {
            skip_next = true;
            continue;
        }
        if arg
            .strip_prefix(UPDATE_WAIT_PID_ARG)
            .is_some_and(|rest| rest.starts_with('='))
        {
            continue;
        }
        out.push(arg.clone());
    }
    if current_pid > 0 {
        out.push(format!("{UPDATE_WAIT_PID_ARG}={current_pid}"));
    }
    out
}

/// Parses `--wait-for-pid=<pid>` or `--wait-for-pid <pid>` from CLI arguments.
pub fn parse_wait_for_pid_arg(args: &[String]) -> Option<u32> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let raw = if arg == UPDATE_WAIT_PID_ARG {
            iter.next().map(String::as_str)
        } else {
            arg.strip_prefix(UPDATE_WAIT_PID_ARG)
                .and_then(|rest| rest.strip_prefix('='))
        };
        if let Some(val) = raw {
            if let Ok(pid) = val.parse::<u32>() {
                if pid > 0 {
                    return Some(pid);
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn is_linux_pid_alive(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.trim_start().chars().next());
    !matches!(state, Some('Z' | 'X' | 'x'))
}

/// Waits briefly for the previous process PID to exit before registering single-instance
/// locks or opening SQLCipher databases during an in-place portable self-update.
pub fn wait_for_parent_exit(pid: u32, timeout: Duration) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let deadline = Instant::now() + timeout;
        while is_linux_pid_alive(pid) && Instant::now() < deadline {
            std::thread::sleep(WAIT_PID_POLL_INTERVAL);
        }
        std::thread::sleep(WAIT_PID_SOCKET_GRACE);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (WAIT_PID_POLL_INTERVAL, WAIT_PID_SOCKET_GRACE);
        let _ = Instant::now();
        std::thread::sleep(timeout.min(WAIT_PID_FALLBACK_SLEEP));
    }
}


use super::download::{download_release, DownloadLimits, DownloadRequest};
use super::install::{install_release, InstallTarget};

static NEXT_INSTALLER_DIR: AtomicU64 = AtomicU64::new(0);

fn ensure_private_base_dir(base_dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        if let Err(err) = fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(base_dir)
        {
            if err.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(format!("Không thể tạo thư mục tạm cập nhật: {err}"));
            }
        }
        let meta = fs::symlink_metadata(base_dir)
            .map_err(|err| format!("Không thể kiểm tra thư mục tạm cập nhật: {err}"))?;
        if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
            return Err("Thư mục tạm cập nhật không hợp lệ".into());
        }
        fs::set_permissions(base_dir, fs::Permissions::from_mode(0o700)).map_err(|err| {
            format!("Không thể đặt quyền riêng tư cho thư mục tạm cập nhật: {err}")
        })?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(base_dir)
            .map_err(|err| format!("Không thể tạo thư mục tạm cập nhật: {err}"))?;
        let meta = fs::symlink_metadata(base_dir)
            .map_err(|err| format!("Không thể kiểm tra thư mục tạm cập nhật: {err}"))?;
        if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
            return Err("Thư mục tạm cập nhật không hợp lệ".into());
        }
        Ok(())
    }
}

fn create_unique_subdir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(path)
    }
}

/// Creates a dedicated private temporary directory for staging and launching
/// downloaded installers, avoiding shared locations such as `~/Downloads` or `.`.
fn create_private_installer_dir() -> Result<PathBuf, String> {
    let base_dir = std::env::temp_dir().join("alolite-updater");
    ensure_private_base_dir(&base_dir)?;

    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    for _ in 0..100 {
        let seq = NEXT_INSTALLER_DIR.fetch_add(1, Ordering::Relaxed);
        let candidate = base_dir.join(format!("stage-{pid}-{nanos}-{seq}"));
        match create_unique_subdir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Không thể tạo thư mục tạm riêng cho trình cài đặt: {err}"
                ));
            }
        }
    }

    Err("Không thể tạo thư mục tạm duy nhất cho trình cài đặt".into())
}

/// Resolves the writable portable binary path to replace during self-update.
/// On Linux AppImage builds, `current_exe()` points inside the read-only FUSE mount,
/// so `APPIMAGE` takes precedence when non-empty.
pub fn resolve_portable_target_path(
    target_os: &str,
    appimage_env: Option<&OsStr>,
    current_exe: Option<&Path>,
) -> Option<PathBuf> {
    if target_os == "linux" {
        if let Some(appimage) = appimage_env.filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(appimage));
        }
    }
    current_exe.map(Path::to_path_buf)
}

/// Determines the command-line flags and whether the running app should exit
/// immediately after spawning a Windows installer so it can overwrite locked binaries.
///
/// Tauri NSIS installers (`*-setup*.exe`) support `/P` (passive progress bar without
/// interactive wizard prompts).
pub fn windows_installer_launch_plan(asset_name: &str) -> (&'static [&'static str], bool) {
    let name_low = asset_name.to_ascii_lowercase();
    if name_low.ends_with(".exe") && name_low.contains("setup") {
        (&["/P"], true)
    } else {
        (&[], false)
    }
}

pub fn notify_os_new_update(latest_version: &str, current_version: &str, release_title: &str) {
    let title = format!("AloLite — Có bản cập nhật mới v{latest_version}");
    let body = if release_title.trim().is_empty() {
        format!("Phiên bản mới v{latest_version} đã sẵn sàng trên GitHub (hiện tại: v{current_version}). Mở ứng dụng để cập nhật tự động.")
    } else {
        format!("{release_title} đã sẵn sàng trên GitHub (hiện tại: v{current_version}). Mở ứng dụng để cập nhật ngay!")
    };

    #[cfg(target_os = "macos")]
    {
        let esc_title = title.replace('\\', "\\\\").replace('"', "\\\"");
        let esc_body = body.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "display notification \"{esc_body}\" with title \"{esc_title}\" sound name \"Glass\""
        );
        let _ = std::process::Command::new("osascript")
            .args(["-e", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    #[cfg(target_os = "linux")]
    {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort desktop update notification"
        )]
        let _ = std::process::Command::new("notify-send")
            .args([
                "-a",
                "AloLite",
                "-i",
                "software-update-available",
                &title,
                &body,
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const PS_SCRIPT: &str =
            "Add-Type -AssemblyName System.Windows.Forms;              $n = New-Object System.Windows.Forms.NotifyIcon;              $n.Icon = [System.Drawing.SystemIcons]::Information;              $n.BalloonTipTitle = $env:ALOLITE_NOTIFY_TITLE;              $n.BalloonTipText = $env:ALOLITE_NOTIFY_BODY;              $n.Visible = $true;              $n.ShowBalloonTip(6000);              Start-Sleep -Seconds 6;              $n.Dispose();";
        let _ = std::process::Command::new("powershell")
            .env("ALOLITE_NOTIFY_TITLE", &title)
            .env("ALOLITE_NOTIFY_BODY", &body)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                PS_SCRIPT,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

pub async fn apply_github_release_update<F>(
    download_url: &str,
    asset_name: &str,
    target_version: &str,
    expected_sha256: Option<&str>,
    mut on_progress: F,
) -> Result<bool, String>
where
    F: FnMut(u64, u64),
{
    super::download::validate_release_download_url(download_url)?;
    let current_ver = env!("CARGO_PKG_VERSION");
    if !super::discovery::is_newer_semver(target_version, current_ver) {
        return Err(format!(
            "Từ chối hạ cấp hoặc cài đè phiên bản không mới hơn (hiện tại: v{current_ver}, mục tiêu: v{target_version})"
        ));
    }
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.stop();
        }
        if super::download::validate_release_download_url(attempt.url().as_str()).is_err() {
            return attempt.error("blocked redirect to untrusted update host");
        }
        attempt.follow()
    });
    let client = reqwest::Client::builder()
        .cookie_store(false)
        .redirect(redirect_policy)
        .user_agent(format!("alolite/{target_version}"))
        .timeout(Duration::from_secs(240))
        .build()
        .map_err(|e| format!("Khởi tạo HTTP client thất bại: {e}"))?;

    let req = DownloadRequest {
        url: download_url,
        asset_name,
        expected_sha256,
        expected_size: None,
        limits: DownloadLimits::default(),
    };

    let bytes = download_release(&client, &req, |downloaded, total| {
        on_progress(downloaded, total);
    })
    .await?;

    let name_low = asset_name.to_lowercase();
    let is_portable_bin =
        (cfg!(target_os = "windows") && name_low.ends_with(".exe") && !name_low.contains("setup"))
            || (cfg!(target_os = "linux") && name_low.ends_with(".appimage"));

    if is_portable_bin {
        let current_exe = std::env::current_exe().ok();
        let appimage_env = std::env::var_os("APPIMAGE");
        let has_appimage_env = appimage_env.as_deref().is_some_and(|v| !v.is_empty());
        let raw_args: Vec<String> = std::env::args().skip(1).collect();
        let restart_args = build_restart_args(&raw_args, std::process::id());
        if let Some(exe_path) = resolve_portable_target_path(
            std::env::consts::OS,
            appimage_env.as_deref(),
            current_exe.as_deref(),
        ) {
            if !has_appimage_env && cfg!(target_os = "linux") && name_low.ends_with(".appimage") {
                log_tag(
                    "updater",
                    LogLevel::Warn,
                    "APPIMAGE env is unset; staging downloaded AppImage instead of replacing current_exe",
                );
            } else {
                match install_release(
                    &bytes,
                    &InstallTarget::Portable(exe_path.clone()),
                    |installed_path| {
                        std::process::Command::new(installed_path)
                            .args(&restart_args)
                            .spawn()
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                ) {
                    Ok(()) => return Ok(true),
                    Err(err) => {
                        if cfg!(target_os = "linux") && name_low.ends_with(".appimage") {
                            log_tag(
                                "updater",
                                LogLevel::Warn,
                                &format!(
                                    "appimage self-update failed for {}: {err}",
                                    exe_path.display()
                                ),
                            );
                            return Err(format!(
                                "Không thể tự cập nhật AppImage tại {}: {err}. Hãy kiểm tra quyền ghi hoặc di chuyển file AppImage vào thư mục cá nhân (ví dụ ~/Applications).",
                                exe_path.display()
                            ));
                        }
                        log_tag(
                            "updater",
                            LogLevel::Warn,
                            &format!(
                                "portable self-update failed for {}: {err}; falling back to private staging dir",
                                exe_path.display()
                            ),
                        );
                    }
                }
            }
        }
    }

    let dl_dir = create_private_installer_dir()?;
    let dest_path = dl_dir.join(asset_name);

    #[cfg(target_os = "windows")]
    let (win_args, should_exit_after_spawn) = windows_installer_launch_plan(asset_name);
    #[cfg(not(target_os = "windows"))]
    let should_exit_after_spawn = false;

    install_release(
        &bytes,
        &InstallTarget::Installer(dest_path),
        |installer_path| {
            #[cfg(target_os = "windows")]
            {
                std::process::Command::new(installer_path)
                    .current_dir(&dl_dir)
                    .args(win_args)
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
            #[cfg(target_os = "macos")]
            {
                std::process::Command::new("open")
                    .arg(installer_path)
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            {
                std::process::Command::new("xdg-open")
                    .arg(installer_path)
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
        },
    )?;
    Ok(should_exit_after_spawn)
}
