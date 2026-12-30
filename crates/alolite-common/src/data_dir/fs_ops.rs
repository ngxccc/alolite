//! Private directory creation, atomic file writes, and sidecar SHA-256 verification.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

pub fn ensure_parent_dir(path: &Path) -> Result<()> {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .with_context(|| format!("Không tạo được thư mục {}", parent.display()))?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(parent)
        .with_context(|| format!("Không tạo được thư mục {}", parent.display()))?;
    Ok(())
}

pub fn prepare(path: &Path, private: bool) -> Result<()> {
    if private {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            let mut builder = std::fs::DirBuilder::new();
            builder
                .recursive(true)
                .mode(0o700)
                .create(path)
                .with_context(|| format!("Không tạo được thư mục dữ liệu {}", path.display()))?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).with_context(
                || format!("Không đặt được quyền thư mục dữ liệu {}", path.display()),
            )?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(path)
            .with_context(|| format!("Không tạo được thư mục dữ liệu {}", path.display()))?;
    }
    let (probe_path, probe) = create_private_file(path, ".storage-probe")
        .with_context(|| format!("Thư mục dữ liệu không ghi được: {}", path.display()))?;
    drop(probe);
    std::fs::remove_file(&probe_path).context("Không xóa được tệp kiểm tra quyền ghi")?;
    Ok(())
}

pub(super) fn ensure_private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = std::fs::DirBuilder::new();
        builder
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("Không tạo được thư mục {}", dir.display()))?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("Không đặt được quyền thư mục {}", dir.display()))?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)
        .with_context(|| format!("Không tạo được thư mục {}", dir.display()))?;
    Ok(())
}

fn create_private_file(parent: &Path, prefix: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    for _ in 0..100 {
        let path = parent.join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "Không tạo được tệp kiểm tra quyền ghi",
    ))
}

pub fn write_private_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let (temporary, mut file) = create_private_file(parent, ".session-tmp")
        .with_context(|| format!("Cannot create temporary session in {}", parent.display()))?;
    let result = (|| -> Result<()> {
        file.write_all(contents).context("Cannot write session")?;
        file.sync_all().context("Cannot flush session")?;
        drop(file);
        std::fs::rename(&temporary, path)
            .with_context(|| format!("Cannot replace session {}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        // Preserve the original failure if best-effort temporary cleanup also fails.
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort temp cleanup must not mask primary error"
        )]
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(unix)]
fn current_effective_uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Ensures `dir` exists as a private (0700 on Unix), non-symlink directory owned by the current user.
pub fn ensure_private_dir_strict(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        if let Err(err) = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
        {
            if err.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(format!("failed to create private directory: {err}"));
            }
        }
        let meta = std::fs::symlink_metadata(dir)
            .map_err(|err| format!("failed to stat private directory: {err}"))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err("private directory path is invalid or a symlink".to_string());
        }
        if let Some(uid) = current_effective_uid() {
            if meta.uid() != uid {
                return Err("private directory is not owned by the current user".to_string());
            }
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|err| format!("failed to set private directory permissions: {err}"))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
            .map_err(|err| format!("failed to create private directory: {err}"))
    }
}

/// Resolves and ensures a private per-user temporary subdirectory (`$XDG_RUNTIME_DIR/<subdir>`,
/// `$HOME/.cache/<subdir>`, or `$TMPDIR/<subdir>-<uid>` on Unix; `%TEMP%/<subdir>` on Windows).
pub fn ensure_private_user_temp_dir(subdir: &str) -> Result<PathBuf, String> {
    #[cfg(unix)]
    let dir = {
        if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
            if !runtime_dir.is_empty() {
                PathBuf::from(runtime_dir).join(subdir)
            } else if let Some(home) = std::env::var_os("HOME") {
                if !home.is_empty() {
                    PathBuf::from(home).join(".cache").join(subdir)
                } else {
                    let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
                    std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
                }
            } else {
                let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
                std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
            }
        } else if let Some(home) = std::env::var_os("HOME") {
            if !home.is_empty() {
                PathBuf::from(home).join(".cache").join(subdir)
            } else {
                let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
                std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
            }
        } else {
            let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
            std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
        }
    };
    #[cfg(not(unix))]
    let dir = std::env::temp_dir().join(subdir);

    ensure_private_dir_strict(&dir)?;
    Ok(dir)
}

/// Creates a new private (`0600` on Unix) temporary file exclusively inside `dir`.
pub fn create_private_temp_file_in(dir: &Path, file_name: &str) -> std::io::Result<PathBuf> {
    let path = dir.join(file_name);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(&path)?;
    Ok(path)
}

/// Removes a file, ignoring errors (used in Drop fallbacks).
pub fn remove_file_best_effort(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort temp file cleanup"
    )]
    let _ = std::fs::remove_file(path);
}

/// Returns true if `path` exists and is a regular file.
pub fn is_regular_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file())
        .unwrap_or(false)
}

/// Verifies that `file_path` is a non-symlink regular file whose SHA-256 matches `sha256_sidecar_path`
/// and (when provided) whose archive marker sidecar matches `expected_archive_sha256`.
pub fn verify_regular_file_with_sidecar_sha256(
    file_path: &Path,
    archive_marker: Option<(&Path, &str)>,
    sha256_sidecar_path: &Path,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let meta = std::fs::symlink_metadata(file_path)
        .map_err(|err| format!("failed to stat file: {err}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("target path is not a regular file".to_string());
    }

    if let Some((marker_path, expected_archive_sha)) = archive_marker {
        let marker_meta = std::fs::symlink_metadata(marker_path)
            .map_err(|err| format!("missing archive marker: {err}"))?;
        if marker_meta.file_type().is_symlink() || !marker_meta.is_file() {
            return Err("archive marker is not a regular file".to_string());
        }
        let marker_val = std::fs::read_to_string(marker_path)
            .map_err(|err| format!("failed to read archive marker: {err}"))?;
        if marker_val.trim() != expected_archive_sha {
            return Err("archive marker mismatch".to_string());
        }
    }

    let sha_meta = std::fs::symlink_metadata(sha256_sidecar_path)
        .map_err(|err| format!("missing sha256 sidecar: {err}"))?;
    if sha_meta.file_type().is_symlink() || !sha_meta.is_file() {
        return Err("sha256 sidecar is not a regular file".to_string());
    }
    let expected_sha = std::fs::read_to_string(sha256_sidecar_path)
        .map_err(|err| format!("failed to read sha256 sidecar: {err}"))?;
    let expected_sha = expected_sha.trim();
    if expected_sha.len() != 64 || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid sha256 sidecar value".to_string());
    }

    let bytes = std::fs::read(file_path)
        .map_err(|err| format!("failed to read file for verification: {err}"))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let actual_sha: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !actual_sha.eq_ignore_ascii_case(expected_sha) {
        return Err("sha256 integrity verification failed".to_string());
    }
    Ok(())
}
