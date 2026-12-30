use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::{MasterKeyStore, SqlCipherKey};

use super::fs_private::{
    create_private_empty_file, enforce_private_db_permissions, is_plaintext_sqlite_file,
};
use super::migration::{
    collect_history_db_paths, migrate_plaintext_db_locked, migrate_plaintext_db_to_sqlcipher,
    MigrationFileLock,
};
use crate::migrations::bootstrap_and_migrate;
use crate::models::MessageStore;

fn sqlite_immutable_uri(path: &Path) -> Result<String> {
    let abs = if path.is_relative() {
        std::env::current_dir()?.join(path)
    } else {
        path.to_path_buf()
    };
    let raw = abs
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("database path is not valid UTF-8"))?;
    let normalized = raw.replace('\\', "/");
    let mut encoded = String::with_capacity(normalized.len() + 24);
    encoded.push_str("file:");
    if !normalized.starts_with('/') {
        encoded.push('/');
    }
    for ch in normalized.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3F"),
            '#' => encoded.push_str("%23"),
            other => encoded.push(other),
        }
    }
    encoded.push_str("?immutable=1");
    Ok(encoded)
}

// Opens a static snapshot (decrypted backup or unpacked archive) read-only with `immutable=1`
// so WAL-mode SQLite files without `-wal`/`-shm` sidecars still open cleanly without mutation.
pub(crate) fn open_readonly_snapshot(path: &Path) -> Result<Connection> {
    let uri = sqlite_immutable_uri(path)?;
    let conn = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI,
    )?;
    Ok(conn)
}

struct ConnTxGuard<'a> {
    conn: &'a Connection,
    committed: bool,
}

impl Drop for ConnTxGuard<'_> {
    fn drop(&mut self) {
        if !self.committed && !self.conn.is_autocommit() {
            if let Err(err) = self.conn.execute_batch("ROLLBACK") {
                alolite_common::logger::log_tag(
                    "store",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("best-effort SQLite ROLLBACK failed: {err}"),
                );
            }
        }
    }
}

pub(crate) fn with_immediate_tx_on_conn<T, F>(conn: &Connection, f: F) -> Result<T>
where
    F: FnOnce(&Connection) -> Result<T>,
{
    if !conn.is_autocommit() {
        anyhow::bail!("nested SQLite transaction is not supported");
    }
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let mut guard = ConnTxGuard {
        conn,
        committed: false,
    };
    let res = f(guard.conn);
    if res.is_ok() {
        guard.conn.execute_batch("COMMIT")?;
        guard.committed = true;
    }
    res
}

struct StoreTxGuard<'a> {
    store: &'a mut MessageStore,
    committed: bool,
}

impl Drop for StoreTxGuard<'_> {
    fn drop(&mut self) {
        if !self.committed && !self.store.conn.is_autocommit() {
            if let Err(err) = self.store.conn.execute_batch("ROLLBACK") {
                alolite_common::logger::log_tag(
                    "store",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("best-effort SQLite ROLLBACK failed: {err}"),
                );
            }
        }
    }
}

pub(super) fn open_encrypted_connection(
    path: &Path,
    key: &SqlCipherKey,
    flags: OpenFlags,
) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, flags)?;
    let pragma = key.pragma_key_sql();
    conn.execute_batch(&pragma)?;
    // Set busy_timeout before touching sqlite_master or switching journal_mode so concurrent openers wait instead of failing with SQLITE_BUSY.
    conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
    let _: i64 = conn
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
        .context("không thể giải mã cơ sở dữ liệu lịch sử bằng khóa OS Keyring")?;
    Ok(conn)
}

pub(crate) fn is_in_memory_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.is_empty() || s == ":memory:" || s.starts_with("file::memory:")
}

fn configure_connection_pragmas(conn: &Connection, read_only: bool) -> Result<()> {
    // Default capacity (16) evicts hot statements once reads, writes, and hydration share a connection.
    conn.set_prepared_statement_cache_capacity(64);
    if read_only {
        // SQLCipher disables mmap I/O; keep per-reader cache bounded (~4 MiB).
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA query_only = ON;
             PRAGMA cache_size = -4000;
             PRAGMA temp_store = MEMORY;",
        )?;
    } else {
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA cache_size = -16000;
             PRAGMA temp_store = MEMORY;",
        )?;
        let current_mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        if !current_mode.eq_ignore_ascii_case("wal") {
            let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
            let lower = mode.to_ascii_lowercase();
            if lower != "wal" && lower != "memory" {
                alolite_common::logger::log_tag(
                    "storage",
                    alolite_common::logger::LogLevel::Warn,
                    &format!("SQLite journal_mode fell back to '{mode}' instead of WAL"),
                );
            }
        }
    }
    Ok(())
}

impl MessageStore {
    #[cfg(test)]
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        static TEST_BACKEND: std::sync::LazyLock<
            std::sync::Arc<dyn alolite_common::keyring_store::MasterKeyBackend>,
        > = std::sync::LazyLock::new(|| {
            std::sync::Arc::new(alolite_common::keyring_store::InMemoryKeyringBackend::default())
        });
        let store = MasterKeyStore::with_backend(std::sync::Arc::clone(&*TEST_BACKEND));
        Self::open_with_keyring(path, &store)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init_connection(Connection::open_in_memory()?)
    }

    pub fn open_with_keyring(path: impl AsRef<Path>, key_store: &MasterKeyStore) -> Result<Self> {
        let path = path.as_ref();
        if is_in_memory_path(path) {
            return Self::init_connection(Connection::open_in_memory()?);
        }

        let key = key_store
            .sqlcipher_key()
            .context("không thể lấy khóa SQLCipher từ OS Keyring")?;

        // Serialize migration, WAL mode switch, and schema bootstrap across concurrent openers
        // so SQLite never hits a SHARED->EXCLUSIVE lock-upgrade SQLITE_BUSY deadlock.
        let open_lock = MigrationFileLock::acquire(path)?;
        if is_plaintext_sqlite_file(path) {
            migrate_plaintext_db_locked(path, &key, &open_lock)?;
        }

        let is_new_file = !path.exists();
        if is_new_file {
            create_private_empty_file(path)?;
        }
        let conn = open_encrypted_connection(
            path,
            &key,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        enforce_private_db_permissions(path)?;
        Self::init_connection(conn)
    }

    pub(crate) fn open_with_keyring_readonly(
        path: impl AsRef<Path>,
        key_store: &MasterKeyStore,
    ) -> Result<Self> {
        let key = key_store
            .sqlcipher_key()
            .context("không thể lấy khóa SQLCipher từ OS Keyring")?;
        let conn = open_encrypted_connection(
            path.as_ref(),
            &key,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        configure_connection_pragmas(&conn, true)?;
        Ok(Self { conn })
    }

    pub fn with_immediate_tx<T, F>(&mut self, f: F) -> Result<T>
    where
        F: FnOnce(&mut Self) -> Result<T>,
    {
        if !self.conn.is_autocommit() {
            anyhow::bail!("nested SQLite transaction is not supported");
        }
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let mut guard = StoreTxGuard {
            store: self,
            committed: false,
        };
        let res = f(guard.store);
        if res.is_ok() {
            guard.store.conn.execute_batch("COMMIT")?;
            guard.committed = true;
        }
        res
    }

    pub fn schema_version(&self) -> Result<i64> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        Ok(version)
    }

    #[doc(hidden)]
    pub fn has_index(&self, name: &str) -> Result<bool> {
        let exists: i64 = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
            rusqlite::params![name],
            |r| r.get(0),
        )?;
        Ok(exists != 0)
    }

    pub(crate) fn is_autocommit(&self) -> bool {
        self.conn.is_autocommit()
    }

    pub(crate) fn checkpoint_truncate_best_effort(&self) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort WAL checkpoint on idle/teardown"
        )]
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    pub(crate) fn shrink_memory_best_effort(&self) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort SQLite page-cache release"
        )]
        let _ = self.conn.execute_batch("PRAGMA shrink_memory;");
    }

    pub fn migrate_all_history_dbs(paths: &AppPaths) -> Result<usize> {
        Self::migrate_all_history_dbs_with_keyring(paths, &MasterKeyStore::default())
    }

    pub fn migrate_all_history_dbs_with_keyring(
        paths: &AppPaths,
        key_store: &MasterKeyStore,
    ) -> Result<usize> {
        let candidates = collect_history_db_paths(paths);
        Self::migrate_history_db_paths_with_keyring(&candidates, key_store)
    }

    /// Migrates every plaintext SQLite history DB in `candidates` to SQLCipher.
    /// Per-file errors are logged and skipped so one corrupted DB never blocks other accounts.
    pub fn migrate_history_db_paths_with_keyring(
        candidates: &[PathBuf],
        key_store: &MasterKeyStore,
    ) -> Result<usize> {
        let plaintext_paths: Vec<&PathBuf> = candidates
            .iter()
            .filter(|p| is_plaintext_sqlite_file(p))
            .collect();
        if plaintext_paths.is_empty() {
            return Ok(0);
        }

        let key = key_store
            .sqlcipher_key()
            .context("không thể lấy khóa SQLCipher từ OS Keyring")?;
        let mut migrated = 0usize;
        let mut last_err: Option<anyhow::Error> = None;
        for path in plaintext_paths {
            match migrate_plaintext_db_to_sqlcipher(path, &key) {
                Ok(()) => migrated += 1,
                Err(err) => {
                    alolite_common::logger::log_tag(
                        "store",
                        alolite_common::logger::LogLevel::Warn,
                        &format!(
                            "failed to migrate plaintext history DB {} to SQLCipher: {err}",
                            path.display()
                        ),
                    );
                    last_err = Some(err);
                }
            }
        }
        if migrated == 0 {
            if let Some(err) = last_err {
                return Err(err);
            }
        }
        Ok(migrated)
    }

    // Opens an unencrypted SQLite backup strictly read-only without running WAL or schema migrations.
    pub(crate) fn open_unencrypted(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path.as_ref(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub(crate) fn open_unencrypted_rw_for_test(path: impl AsRef<Path>) -> Result<Self> {
        Self::init_connection(Connection::open(path.as_ref())?)
    }

    fn init_connection(conn: Connection) -> Result<Self> {
        configure_connection_pragmas(&conn, false)?;
        bootstrap_and_migrate(&conn)?;
        Ok(Self { conn })
    }
}
