use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::media_resources::MediaError;
use alolite_common::logger::log_error;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

pub(super) fn is_regular_non_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| !meta.file_type().is_symlink() && meta.is_file())
        .unwrap_or(false)
}

pub(super) fn read_private_regular_bytes(path: &Path, max_len: u64) -> Result<Vec<u8>, MediaError> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(MediaError::Io);
    }
    if meta.len() > max_len {
        return Err(MediaError::TooLarge);
    }
    Ok(std::fs::read(path)?)
}

pub(super) fn read_private_regular_string(path: &Path, max_len: u64) -> Result<String, MediaError> {
    let bytes = read_private_regular_bytes(path, max_len)?;
    String::from_utf8(bytes).map_err(|_err| MediaError::Io)
}

pub(super) fn remove_file_best_effort(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort CAS entry cleanup"
    )]
    let _ = std::fs::remove_file(path);
}

pub(super) fn ensure_private_dir_tree(root: &Path, leaf: &Path) -> Result<(), MediaError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(leaf)?;
    enforce_private_dir_permissions(root);
    let mut cursor = leaf;
    while cursor != root {
        enforce_private_dir_permissions(cursor);
        let Some(parent) = cursor.parent() else {
            break;
        };
        cursor = parent;
    }
    Ok(())
}

pub(super) fn enforce_private_dir_permissions(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort private permission hardening on CAS directory"
        )]
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

pub(super) fn temp_file_path(dest: &Path) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cas_obj");
    dest.with_file_name(format!(".{file_name}.{}.{seq}.tmp", std::process::id()))
}

pub(super) fn write_temp_file(tmp_path: &Path, bytes: &[u8]) -> Result<(), MediaError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn write_atomic_if_absent(dest: &Path, bytes: &[u8]) -> Result<bool, MediaError> {
    if is_regular_non_symlink(dest) {
        return Ok(false);
    }
    let tmp = temp_file_path(dest);
    if let Err(err) = write_temp_file(&tmp, bytes) {
        remove_file_best_effort(&tmp);
        return Err(err);
    }
    match std::fs::rename(&tmp, dest) {
        Ok(()) => Ok(true),
        Err(err) => {
            remove_file_best_effort(&tmp);
            if is_regular_non_symlink(dest) {
                Ok(false)
            } else {
                log_error("CAS blob atomic rename", &err.to_string());
                Err(MediaError::Io)
            }
        }
    }
}

pub(super) fn write_atomic_replace(dest: &Path, bytes: &[u8]) -> Result<(), MediaError> {
    let tmp = temp_file_path(dest);
    if let Err(err) = write_temp_file(&tmp, bytes) {
        remove_file_best_effort(&tmp);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp, dest) {
        remove_file_best_effort(&tmp);
        log_error("CAS ref atomic rename", &err.to_string());
        return Err(MediaError::Io);
    }
    Ok(())
}
