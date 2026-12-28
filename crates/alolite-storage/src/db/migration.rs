use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::SqlCipherKey;

use super::fs_private::{
    is_plaintext_sqlite_file, remove_sqlite_sidecars_best_effort, PrivateTempFile,
};
use super::open::open_encrypted_connection;
use crate::migrations::check_supported_schema_version;

// Serializes one-time plaintext->SQLCipher migration I/O across threads in the same process;
// paired with an OS-level exclusive file lock in `MigrationFileLock` for cross-process safety.
static MIGRATION_LOCK: Mutex<()> = Mutex::new(());

pub(super) struct MigrationFileLock {
    _process_guard: std::sync::MutexGuard<'static, ()>,
    _file: std::fs::File,
}

impl MigrationFileLock {
    pub(super) fn acquire(db_path: &Path) -> Result<Self> {
        let process_guard = MIGRATION_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut lock_os = db_path.as_os_str().to_os_string();
        lock_os.push(".sqlcipher.lock");
        let lock_path = PathBuf::from(lock_os);
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = opts.open(&lock_path).with_context(|| {
            format!(
                "failed to open SQLCipher migration lock file: {}",
                lock_path.display()
            )
        })?;
        file.lock().with_context(|| {
            format!(
                "failed to acquire exclusive lock for SQLCipher migration: {}",
                lock_path.display()
            )
        })?;
        Ok(Self {
            _process_guard: process_guard,
            _file: file,
        })
    }
}

pub(super) fn migrate_plaintext_db_to_sqlcipher(path: &Path, key: &SqlCipherKey) -> Result<()> {
    let lock = MigrationFileLock::acquire(path)?;
    migrate_plaintext_db_locked(path, key, &lock)
}

pub(super) fn migrate_plaintext_db_locked(
    path: &Path,
    key: &SqlCipherKey,
    _lock: &MigrationFileLock,
) -> Result<()> {
    if !is_plaintext_sqlite_file(path) {
        return Ok(());
    }

    let tmp_path = PathBuf::from(format!(
        "{}.sqlcipher.{}.tmp",
        path.display(),
        std::process::id()
    ));
    let tmp_str = tmp_path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("đường dẫn cơ sở dữ liệu không phải UTF-8 hợp lệ"))?
        .to_string();

    let exported_user_version: i64;
    let tmp_file = {
        let src = Connection::open(path)
            .with_context(|| format!("không thể mở DB plaintext để migrate: {}", path.display()))?;
        src.execute_batch("PRAGMA busy_timeout = 5000;")
            .context("không thể đặt busy_timeout trước khi migrate SQLCipher")?;

        let user_version: i64 = src.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        check_supported_schema_version(user_version)?;
        exported_user_version = user_version;

        let (busy, _log_frames, _checkpointed): (i64, i64, i64) = src
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .context("không thể checkpoint WAL trước khi mã hóa SQLCipher")?;
        if busy != 0 {
            anyhow::bail!(
                "WAL checkpoint was busy (busy={busy}) while migrating {}; close other readers and retry",
                path.display()
            );
        }

        let tmp_file = PrivateTempFile::create_empty_at(tmp_path)?;

        let tmp_escaped = tmp_str.replace('\'', "''");
        let attach = key.attach_encrypted_sql(&tmp_escaped);
        src.execute_batch(&attach)?;
        let export_res = (|| -> Result<()> {
            src.execute_batch("SELECT sqlcipher_export('encrypted');")?;
            src.execute_batch(&format!("PRAGMA encrypted.user_version = {user_version};"))?;
            Ok(())
        })();
        // Always attempt DETACH so SQLite closes the attached temp handle before verification or cleanup;
        // preserve `export_res` as the primary failure if export already errored.
        let detach_res = src.execute_batch("DETACH DATABASE encrypted;");
        export_res?;
        detach_res.context("failed to detach encrypted database after sqlcipher_export")?;
        tmp_file
    };

    // Verify encrypted DB opens with the derived key and preserved user_version before replacing plaintext.
    {
        let verify = open_encrypted_connection(
            tmp_file.path(),
            key,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let verified_version: i64 = verify.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if verified_version != exported_user_version {
            anyhow::bail!(
                "SQLCipher migration verification mismatch: expected user_version={exported_user_version}, got {verified_version}"
            );
        }
    }

    tmp_file.persist_rename(path)?;
    remove_sqlite_sidecars_best_effort(path, "stale SQLite sidecar after migration");
    Ok(())
}

pub fn collect_history_db_paths(paths: &AppPaths) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let legacy = paths.legacy_history_db();
    if legacy.exists() {
        candidates.push(legacy);
    }
    let accounts_dir = paths.accounts_dir();
    if let Ok(entries) = std::fs::read_dir(&accounts_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_history_db = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with("_history.db"));
            if is_history_db && path.is_file() {
                candidates.push(path);
            }
        }
    }
    candidates
}
