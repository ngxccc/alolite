//! Cross-platform data directory resolution and CLI initialization.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

use super::fs_ops::prepare;
use super::sanitize::non_empty_path;
use super::AppPaths;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPlatform {
    Linux,
    MacOs,
    Windows,
}

#[derive(Debug, Clone, Copy)]
pub struct StorageEnv<'a> {
    pub platform: TargetPlatform,
    pub cwd: &'a Path,
    pub executable: &'a Path,
    pub home: Option<&'a Path>,
    pub xdg_data_home: Option<&'a Path>,
    pub local_app_data: Option<&'a Path>,
    pub app_data: Option<&'a Path>,
}

fn is_absolute_for_platform(path: &Path, platform: TargetPlatform) -> bool {
    if path.is_absolute() {
        return true;
    }
    let Some(raw) = path.to_str() else {
        return false;
    };
    match platform {
        TargetPlatform::Linux | TargetPlatform::MacOs => raw.starts_with('/'),
        TargetPlatform::Windows => {
            let bytes = raw.as_bytes();
            raw.starts_with(r"\\")
                || (bytes.len() >= 3
                    && bytes[0].is_ascii_alphabetic()
                    && bytes[1] == b':'
                    && (bytes[2] == b'\\' || bytes[2] == b'/'))
        }
    }
}

pub fn resolve(args: &[String], env: &StorageEnv<'_>) -> Result<(PathBuf, bool)> {
    let mut explicit = None;
    let mut profile_name = None;
    let mut i = 0;
    while i < args.len() {
        let value = if args[i] == "--data-dir" {
            i += 1;
            Some(
                args.get(i)
                    .filter(|value| !value.starts_with('-'))
                    .context("--data-dir yêu cầu đường dẫn")?
                    .as_str(),
            )
        } else {
            args[i].strip_prefix("--data-dir=")
        };
        if let Some(value) = value {
            if value.is_empty() {
                bail!("--data-dir yêu cầu đường dẫn không rỗng");
            }
            if explicit.is_some() {
                bail!("--data-dir chỉ được chỉ định một lần");
            }
            explicit = Some(PathBuf::from(value));
            i += 1;
            continue;
        }
        let prof_val = if args[i] == "--profile" {
            i += 1;
            Some(
                args.get(i)
                    .filter(|value| !value.starts_with('-'))
                    .context("--profile yêu cầu tên hồ sơ tài khoản")?
                    .as_str(),
            )
        } else {
            args[i].strip_prefix("--profile=")
        };
        if let Some(prof) = prof_val {
            let safe: String = prof
                .trim()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if safe.is_empty() {
                bail!("--profile chỉ chấp nhận ký tự chữ, số, '-' hoặc '_'");
            }
            profile_name = Some(safe);
        }
        i += 1;
    }
    if let Some(path) = explicit {
        return Ok((
            if is_absolute_for_platform(&path, env.platform) {
                path
            } else {
                env.cwd.join(path)
            },
            true,
        ));
    }
    let bundled = env
        .executable
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "MacOS"))
        .and_then(Path::parent)
        .filter(|p| p.file_name().is_some_and(|n| n == "Contents"))
        .and_then(Path::parent)
        .is_some_and(|p| p.extension().is_some_and(|e| e == "app"));
    let (base, is_private) = match env.platform {
        TargetPlatform::Windows => {
            if let Some(dir) =
                non_empty_path(env.local_app_data).or_else(|| non_empty_path(env.app_data))
            {
                (dir.join("alolite"), true)
            } else {
                (env.cwd.to_path_buf(), false)
            }
        }
        TargetPlatform::MacOs if bundled => {
            let home =
                non_empty_path(env.home).context("Cần HOME để xác định Application Support")?;
            if !is_absolute_for_platform(home, TargetPlatform::MacOs) {
                bail!("HOME phải là đường dẫn tuyệt đối");
            }
            (home.join("Library/Application Support/alolite"), true)
        }
        TargetPlatform::MacOs => (env.cwd.to_path_buf(), false),
        TargetPlatform::Linux => {
            if let Some(xdg_data) = non_empty_path(env.xdg_data_home) {
                (xdg_data.join("alolite"), true)
            } else if let Some(home) = non_empty_path(env.home) {
                (home.join(".local/share").join("alolite"), true)
            } else {
                (env.cwd.to_path_buf(), false)
            }
        }
    };
    if let Some(prof) = profile_name {
        return Ok((base.join("profiles").join(prof), true));
    }
    Ok((base, is_private))
}

pub fn initialize(args: &[String]) -> Result<AppPaths> {
    let cwd = std::env::current_dir().context("Không xác định được thư mục làm việc")?;
    let executable =
        std::env::current_exe().context("Không xác định được đường dẫn chương trình")?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let app_data = std::env::var_os("APPDATA").map(PathBuf::from);
    let platform = if cfg!(target_os = "windows") {
        TargetPlatform::Windows
    } else if cfg!(target_os = "macos") {
        TargetPlatform::MacOs
    } else {
        TargetPlatform::Linux
    };
    let env = StorageEnv {
        platform,
        cwd: &cwd,
        executable: &executable,
        home: home.as_deref(),
        xdg_data_home: xdg_data_home.as_deref(),
        local_app_data: local_app_data.as_deref(),
        app_data: app_data.as_deref(),
    };
    let (path, private) = resolve(args, &env)?;
    prepare(&path, private)?;
    Ok(AppPaths::new(path))
}
