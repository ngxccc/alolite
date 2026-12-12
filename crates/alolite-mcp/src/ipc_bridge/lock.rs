use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};

use alolite_common::data_dir::AppPaths;
use alolite_common::logger::{self, LogLevel};

fn in_process_locks() -> &'static Mutex<HashSet<PathBuf>> {
    static LOCKS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(super) fn canonical_or_owned(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_err| path.to_path_buf())
}

pub(super) fn ensure_private_dir(dir: &Path) -> Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            anyhow::bail!(
                "refusing to use non-directory or symlink IPC directory {}",
                dir.display()
            );
        }
    } else {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(dir)
            .with_context(|| format!("failed to create IPC data directory {}", dir.display()))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = std::fs::symlink_metadata(dir)
            .with_context(|| format!("failed to stat IPC directory {}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            anyhow::bail!(
                "refusing to use symlink or non-directory IPC path {}",
                dir.display()
            );
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("failed to enforce 0700 permissions on {}", dir.display()))?;
        let refreshed = std::fs::symlink_metadata(dir)?;
        if refreshed.file_type().is_symlink()
            || !refreshed.is_dir()
            || refreshed.uid() != meta.uid()
        {
            anyhow::bail!(
                "IPC directory ownership or type changed for {}",
                dir.display()
            );
        }
    }
    Ok(())
}

/// Deterministic OS-local IPC endpoint descriptor scoped to a single `AppPaths::data_dir()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcEndpoint {
    UnixSocket(PathBuf),
    WindowsNamedPipe(String),
}

impl IpcEndpoint {
    #[must_use]
    pub fn for_paths(paths: &AppPaths) -> Self {
        #[cfg(unix)]
        {
            Self::UnixSocket(paths.core_ipc_socket_file())
        }
        #[cfg(windows)]
        {
            use sha2::{Digest, Sha256};
            let canonical = canonical_or_owned(paths.data_dir());
            let hash = alolite_common::hex_lower(&Sha256::digest(
                canonical.as_os_str().as_encoded_bytes(),
            ));
            let short = hash.get(..24).unwrap_or("000000000000000000000000");
            Self::WindowsNamedPipe(format!(r"\\.\pipe\alolite-core-{short}"))
        }
    }
}

struct InProcessKeyGuard {
    key: PathBuf,
}

impl InProcessKeyGuard {
    fn try_acquire(key: PathBuf) -> Option<Self> {
        let mut guard = in_process_locks()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.contains(&key) {
            return None;
        }
        guard.insert(key.clone());
        Some(Self { key })
    }
}

impl Drop for InProcessKeyGuard {
    fn drop(&mut self) {
        let mut guard = in_process_locks()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remove(&self.key);
    }
}

/// Exclusive single-owner lock per `data_dir` across both processes and in-process threads.
pub struct CoreOwnerLock {
    // Field drop order is load-bearing (ADR-0013): Rust drops fields in declaration order,
    // so `_file` closes the OS flock/LockFileEx handle BEFORE `_key_guard` releases the
    // in-process key.
    _file: std::fs::File,
    _key_guard: InProcessKeyGuard,
}

impl CoreOwnerLock {
    /// Attempts a non-blocking exclusive owner lock for `paths.data_dir()`.
    /// Returns `Ok(None)` if another owner already holds the lock.
    pub fn try_acquire(paths: &AppPaths) -> Result<Option<Self>> {
        ensure_private_dir(paths.data_dir())?;
        let lock_path = paths.core_owner_lock_file();
        if let Ok(meta) = std::fs::symlink_metadata(&lock_path) {
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "refusing to open symlink or non-file owner lock {}",
                    lock_path.display()
                );
            }
        }
        let lock_key = canonical_or_owned(paths.data_dir()).join("core-owner.lock");
        let Some(key_guard) = InProcessKeyGuard::try_acquire(lock_key) else {
            return Ok(None);
        };

        let mut opts = std::fs::OpenOptions::new();
        opts.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts
            .open(&lock_path)
            .with_context(|| format!("failed to open owner lock file {}", lock_path.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let path_meta = std::fs::symlink_metadata(&lock_path)
                .with_context(|| format!("failed to stat owner lock {}", lock_path.display()))?;
            let fd_meta = file.metadata().with_context(|| {
                format!("failed to inspect owner lock fd {}", lock_path.display())
            })?;
            if path_meta.file_type().is_symlink()
                || !fd_meta.is_file()
                || path_meta.dev() != fd_meta.dev()
                || path_meta.ino() != fd_meta.ino()
            {
                anyhow::bail!(
                    "owner lock path changed or is a symlink: {}",
                    lock_path.display()
                );
            }
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .with_context(|| {
                    format!(
                        "failed to enforce 0600 permissions on {}",
                        lock_path.display()
                    )
                })?;
        }

        match file.try_lock() {
            Ok(()) => {
                if let Err(err) = file.set_len(0).and_then(|()| {
                    writeln!(file, "pid={}", std::process::id())?;
                    file.flush()
                }) {
                    logger::log_tag(
                        "ipc",
                        LogLevel::Debug,
                        &format!("failed to write owner lock metadata: {err}"),
                    );
                }
                Ok(Some(Self {
                    _file: file,
                    _key_guard: key_guard,
                }))
            }
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(err)) => Err(err).with_context(|| {
                format!("failed to acquire owner lock on {}", lock_path.display())
            }),
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "unit tests assert on temporary filesystem fixtures"
)]
mod tests {
    use super::*;

    #[test]
    fn canonical_or_owned_falls_back_cleanly_for_missing_paths() {
        let p = PathBuf::from("/nonexistent/alolite/ipc/test-path");
        assert_eq!(canonical_or_owned(&p), p);
    }

    #[cfg(unix)]
    #[test]
    fn owner_lock_rejects_symlink_and_releases_in_process_key_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let target = dir.path().join("target.txt");
        std::fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, paths.core_owner_lock_file()).unwrap();

        let err = CoreOwnerLock::try_acquire(&paths).err().unwrap();
        assert!(err.to_string().contains("symlink"));

        std::fs::remove_file(paths.core_owner_lock_file()).unwrap();
        let acquired = CoreOwnerLock::try_acquire(&paths).unwrap();
        assert!(acquired.is_some());
    }
}
