use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const SQLITE_PLAINTEXT_HEADER: &[u8] = b"SQLite format 3\0";

pub(super) fn is_plaintext_sqlite_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 16];
    f.read_exact(&mut header).is_ok() && header == SQLITE_PLAINTEXT_HEADER
}

pub(super) fn enforce_private_db_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).with_context(
            || {
                format!(
                    "failed to enforce 0600 permissions on database file: {}",
                    path.display()
                )
            },
        )?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

pub(super) fn open_private_new_file(path: &Path) -> Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path).with_context(|| {
        format!(
            "failed to create private temporary database file: {}",
            path.display()
        )
    })
}

pub(super) fn create_private_empty_file(path: &Path) -> Result<()> {
    let _file = open_private_new_file(path)?;
    Ok(())
}

pub(super) fn remove_file_best_effort(path: &Path, context_label: &str) {
    if let Err(err) = std::fs::remove_file(path) {
        if err.kind() != ErrorKind::NotFound {
            alolite_common::logger::log_tag(
                "store",
                alolite_common::logger::LogLevel::Warn,
                &format!("failed to remove {context_label} {}: {err}", path.display()),
            );
        }
    }
}

pub(super) fn remove_sqlite_sidecars_best_effort(path: &Path, context_label: &str) {
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        remove_file_best_effort(&PathBuf::from(sidecar), context_label);
    }
}

pub(crate) struct PrivateTempFile {
    path: Option<PathBuf>,
}

impl PrivateTempFile {
    pub(crate) fn create_empty_at(path: PathBuf) -> Result<Self> {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| {
                    format!(
                        "failed to remove stale temporary database file: {}",
                        path.display()
                    )
                });
            }
        }
        create_private_empty_file(&path)?;
        Ok(Self { path: Some(path) })
    }

    pub(crate) fn from_bytes(prefix: &str, bytes: &[u8]) -> Result<Self> {
        Self::from_bytes_in(&std::env::temp_dir(), prefix, bytes)
    }

    pub(crate) fn from_bytes_in(dir: &Path, prefix: &str, bytes: &[u8]) -> Result<Self> {
        let name = format!(
            "{prefix}_{}_{}.db",
            std::process::id(),
            alolite_protocol::param_cipher::random_hex(8)
        );
        let path = dir.join(name);
        let mut file = open_private_new_file(&path)?;
        // Register guard before writing so partial writes are cleaned up on error.
        let guard = Self { path: Some(path) };
        file.write_all(bytes).with_context(|| {
            format!(
                "failed to write private temporary database file: {}",
                guard.path().display()
            )
        })?;
        // Close handle immediately so SQLite (especially on Windows) can open and unlink cleanly.
        drop(file);
        Ok(guard)
    }

    pub(crate) fn path(&self) -> &Path {
        self.path.as_deref().unwrap_or_else(|| Path::new(""))
    }

    pub(crate) fn persist_rename(mut self, dst: &Path) -> Result<()> {
        let src = self
            .path
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("temporary file already disarmed"))?;
        enforce_private_db_permissions(src)?;
        std::fs::rename(src, dst)?;
        self.path = None;
        Ok(())
    }
}

impl Drop for PrivateTempFile {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            remove_file_best_effort(&path, "temporary database file");
            remove_sqlite_sidecars_best_effort(&path, "temporary SQLite sidecar");
        }
    }
}

pub struct PrivateTempDir {
    path: PathBuf,
}

impl PrivateTempDir {
    pub fn new(prefix: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "{prefix}_{}_{}",
            std::process::id(),
            alolite_protocol::param_cipher::random_hex(8)
        ));
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut b = std::fs::DirBuilder::new();
            b.mode(0o700);
            b
        };
        #[cfg(not(unix))]
        let builder = std::fs::DirBuilder::new();
        builder.create(&path).with_context(|| {
            format!(
                "failed to create private temporary directory: {}",
                path.display()
            )
        })?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write_private_file(&self, file_name: &str, bytes: &[u8]) -> Result<PathBuf> {
        let path = self.path.join(file_name);
        let mut file = open_private_new_file(&path)?;
        file.write_all(bytes).with_context(|| {
            format!("failed to write private temporary file: {}", path.display())
        })?;
        drop(file);
        Ok(path)
    }
}

impl Drop for PrivateTempDir {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_dir_all(&self.path) {
            if err.kind() != ErrorKind::NotFound {
                alolite_common::logger::log_tag(
                    "store",
                    alolite_common::logger::LogLevel::Warn,
                    &format!(
                        "failed to remove temporary directory {}: {err}",
                        self.path.display()
                    ),
                );
            }
        }
    }
}
