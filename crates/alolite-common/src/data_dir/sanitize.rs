//! Account ID, media cache stem, and Unix IPC socket path sanitization.

use anyhow::{bail, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub fn validate_account_id(uin: &str) -> Result<&str> {
    if uin.is_empty()
        || uin == "."
        || uin.contains("..")
        || uin.contains('/')
        || uin.contains('\\')
        || uin.contains('\0')
    {
        bail!("Mã tài khoản (UIN) không hợp lệ");
    }
    Ok(uin)
}

pub(super) fn safe_account_segment(uin: &str) -> String {
    if validate_account_id(uin).is_ok() {
        return uin.to_string();
    }
    let sanitized: String = uin
        .chars()
        .map(|c| match c {
            '/' | '\\' | '.' | '\0' => '_',
            _ => c,
        })
        .collect();
    if sanitized.is_empty() {
        "invalid".to_string()
    } else {
        sanitized
    }
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn safe_media_cache_stem(key: &str) -> String {
    let valid_allowlist = !key.is_empty()
        && key.len() <= 96
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !is_windows_reserved_stem(key);
    if valid_allowlist {
        key.to_string()
    } else {
        format!("h_{}", crate::hex_lower(&Sha256::digest(key.as_bytes())))
    }
}

// Conservative `sun_path` ceiling (macOS limit is 104 bytes including NUL; Linux is 108).
pub(super) const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;

pub(super) fn non_empty_path(path: Option<&Path>) -> Option<&Path> {
    path.filter(|p| !p.as_os_str().is_empty())
}

pub(super) fn resolve_core_ipc_socket_file(
    data_dir: &Path,
    xdg_runtime_dir: Option<&Path>,
    xdg_cache_home: Option<&Path>,
    home: Option<&Path>,
) -> PathBuf {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_err| data_dir.to_path_buf());
    let hash = crate::hex_lower(&Sha256::digest(canonical.as_os_str().as_encoded_bytes()));
    let short = hash.get(..16).unwrap_or("0000000000000000");

    // 1. Prefer `$XDG_RUNTIME_DIR/alolite/<hash>/s.sock` (per-user runtime tmpfs, 0o700).
    if let Some(runtime_dir) = non_empty_path(xdg_runtime_dir).filter(|d| d.is_absolute()) {
        let candidate = runtime_dir.join("alolite").join(short).join("s.sock");
        if candidate.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return candidate;
        }
        let compact = runtime_dir.join(format!("al-{short}")).join("s.sock");
        if compact.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return compact;
        }
    }

    // 2. Private runtime subdirectory inside `data_dir` (created with 0o700 by IPC listener).
    let in_data_dir = data_dir.join("run").join("core-ipc.sock");
    if in_data_dir.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return in_data_dir;
    }

    // 3. User-private cache/home fallback when `data_dir` exceeds `sun_path` limits (never `/tmp`).
    if let Some(cache_home) = non_empty_path(xdg_cache_home).filter(|d| d.is_absolute()) {
        let candidate = cache_home
            .join("alolite")
            .join(format!("ipc-{short}"))
            .join("s.sock");
        if candidate.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return candidate;
        }
    }
    if let Some(home_dir) = non_empty_path(home).filter(|d| d.is_absolute()) {
        let cache_candidate = home_dir
            .join(".cache")
            .join("alolite")
            .join(format!("ipc-{short}"))
            .join("s.sock");
        if cache_candidate.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return cache_candidate;
        }
        let short_home = home_dir.join(format!(".alolite-{short}")).join("s.sock");
        if short_home.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return short_home;
        }
    }

    // Last resort: stay inside `data_dir` rather than falling back to world-writable `/tmp`.
    in_data_dir
}
