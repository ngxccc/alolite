use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::{MasterKeyStore, SqlCipherKey};

use super::migrations::{bootstrap_and_migrate, check_supported_schema_version};
use super::models::MessageStore;

const SQLITE_PLAINTEXT_HEADER: &[u8] = b"SQLite format 3\0";

// Serializes one-time plaintext->SQLCipher migration I/O across threads in the same process;
// paired with an OS-level exclusive file lock in `MigrationFileLock` for cross-process safety.
static MIGRATION_LOCK: Mutex<()> = Mutex::new(());

fn is_plaintext_sqlite_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 16];
    f.read_exact(&mut header).is_ok() && header == SQLITE_PLAINTEXT_HEADER
}

fn enforce_private_db_permissions(path: &Path) -> Result<()> {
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

fn open_private_new_file(path: &Path) -> Result<std::fs::File> {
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

fn create_private_empty_file(path: &Path) -> Result<()> {
    let _file = open_private_new_file(path)?;
    Ok(())
}

fn remove_file_best_effort(path: &Path, context_label: &str) {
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

fn remove_sqlite_sidecars_best_effort(path: &Path, context_label: &str) {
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

fn open_encrypted_connection(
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

struct MigrationFileLock {
    _process_guard: std::sync::MutexGuard<'static, ()>,
    _file: std::fs::File,
}

impl MigrationFileLock {
    fn acquire(db_path: &Path) -> Result<Self> {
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

fn migrate_plaintext_db_to_sqlcipher(path: &Path, key: &SqlCipherKey) -> Result<()> {
    let lock = MigrationFileLock::acquire(path)?;
    migrate_plaintext_db_locked(path, key, &lock)
}

fn migrate_plaintext_db_locked(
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

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use crate::migrations::CURRENT_SCHEMA_VERSION;
    use crate::models::StoredThread;
    use alolite_common::keyring_store::{InMemoryKeyringBackend, KeyringError, MasterKeyBackend};
    use std::sync::{Arc, Barrier};
    use zeroize::Zeroizing;

    #[test]
    fn encrypted_db_lacks_plaintext_header_when_created() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("encrypted_header.db");
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

        let mut ms = MessageStore::open_with_keyring(&db_path, &store).unwrap();
        ms.upsert_thread(&StoredThread {
            thread_id: "t1".into(),
            name: "Secret Chat".into(),
            is_group: false,
            last_ts: 1000,
        })
        .unwrap();
        drop(ms);

        let raw = std::fs::read(&db_path).unwrap();
        assert!(!raw.starts_with(b"SQLite format 3"));
    }

    #[test]
    fn encrypted_db_rejects_plaintext_or_wrong_key_when_reopened() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("encrypted_reject.db");
        let store_a = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        {
            let mut ms = MessageStore::open_with_keyring(&db_path, &store_a).unwrap();
            ms.upsert_thread(&StoredThread {
                thread_id: "t1".into(),
                name: "Secret Chat".into(),
                is_group: false,
                last_ts: 1000,
            })
            .unwrap();
        }

        let raw_conn = Connection::open(&db_path).unwrap();
        assert!(raw_conn
            .query_row("SELECT count(*) FROM sqlite_master", [], |r| r
                .get::<_, i64>(0))
            .is_err());

        let store_b = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        assert!(MessageStore::open_with_keyring(&db_path, &store_b).is_err());
    }

    #[test]
    fn encrypted_db_roundtrips_with_same_keyring_when_reopened() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("encrypted_roundtrip.db");
        let store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        {
            let mut ms = MessageStore::open_with_keyring(&db_path, &store).unwrap();
            ms.upsert_thread(&StoredThread {
                thread_id: "t1".into(),
                name: "Secret Chat".into(),
                is_group: false,
                last_ts: 1000,
            })
            .unwrap();
        }

        let reopened = MessageStore::open_with_keyring(&db_path, &store).unwrap();
        let threads = reopened.all_threads().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].name, "Secret Chat");
    }

    #[test]
    fn plaintext_db_migrates_to_sqlcipher_when_opened_with_keyring() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("legacy_history.db");

        {
            let mut plain = MessageStore::open_unencrypted_rw_for_test(&db_path).unwrap();
            plain
                .upsert_thread(&StoredThread {
                    thread_id: "t_legacy".into(),
                    name: "Legacy Thread".into(),
                    is_group: false,
                    last_ts: 2000,
                })
                .unwrap();
        }
        assert!(std::fs::read(&db_path)
            .unwrap()
            .starts_with(b"SQLite format 3"));

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let migrated = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        assert!(!std::fs::read(&db_path)
            .unwrap()
            .starts_with(b"SQLite format 3"));

        let threads = migrated.all_threads().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].name, "Legacy Thread");
    }

    #[test]
    fn migrate_all_history_dbs_encrypts_legacy_and_account_dbs_when_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::create_dir_all(paths.accounts_dir()).unwrap();

        let targets = [
            paths.legacy_history_db(),
            paths.account_history_db("111"),
            paths.account_history_db("222"),
        ];
        for (idx, p) in targets.iter().enumerate() {
            let mut plain = MessageStore::open_unencrypted_rw_for_test(p).unwrap();
            plain
                .upsert_thread(&StoredThread {
                    thread_id: format!("t_{idx}"),
                    name: format!("Thread {idx}"),
                    is_group: false,
                    last_ts: 1000 + idx as i64,
                })
                .unwrap();
            assert!(std::fs::read(p).unwrap().starts_with(b"SQLite format 3"));
        }

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let count = MessageStore::migrate_all_history_dbs_with_keyring(&paths, &key_store).unwrap();
        assert_eq!(count, 3);
        assert_eq!(
            MessageStore::migrate_all_history_dbs_with_keyring(&paths, &key_store).unwrap(),
            0
        );

        for (idx, p) in targets.iter().enumerate() {
            assert!(!std::fs::read(p).unwrap().starts_with(b"SQLite format 3"));
            let store = MessageStore::open_with_keyring(p, &key_store).unwrap();
            let threads = store.all_threads().unwrap();
            assert_eq!(threads.len(), 1);
            assert_eq!(threads[0].name, format!("Thread {idx}"));
        }
    }

    #[test]
    fn open_with_keyring_fails_cleanly_without_creating_files_when_keyring_unavailable() {
        struct FailingBackend;
        impl MasterKeyBackend for FailingBackend {
            fn get_password(
                &self,
                _: &str,
                _: &str,
            ) -> Result<Option<Zeroizing<String>>, KeyringError> {
                Err(KeyringError::Unavailable("offline".into()))
            }
            fn set_password(&self, _: &str, _: &str, _: &str) -> Result<(), KeyringError> {
                Err(KeyringError::Unavailable("offline".into()))
            }
            fn delete_password(&self, _: &str, _: &str) -> Result<(), KeyringError> {
                Err(KeyringError::Unavailable("offline".into()))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("failing_keyring.db");
        let failing_store = MasterKeyStore::with_backend(Arc::new(FailingBackend));

        assert!(MessageStore::open_with_keyring(&db_path, &failing_store).is_err());
        assert!(!db_path.exists());
    }

    #[test]
    fn open_unencrypted_is_strictly_read_only_and_never_mutates_backup() {
        let dir = tempfile::tempdir().unwrap();
        let backup_path = dir.path().join("backup.db");
        {
            let conn = Connection::open(&backup_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE threads (thread_id TEXT PRIMARY KEY, name TEXT, is_group INTEGER, last_ts INTEGER);
                 INSERT INTO threads VALUES ('t_ro', 'Backup', 0, 123);",
            )
            .unwrap();
        }
        let bytes_before = std::fs::read(&backup_path).unwrap();

        let store = MessageStore::open_unencrypted(&backup_path).unwrap();
        let write_res = store
            .conn
            .execute("INSERT INTO threads VALUES ('t2', 'Mutate', 0, 456)", []);
        assert!(write_res.is_err());
        drop(store);

        let bytes_after = std::fs::read(&backup_path).unwrap();
        assert_eq!(bytes_before, bytes_after);
    }

    #[cfg(unix)]
    #[test]
    fn encrypted_db_enforces_0600_permissions_on_create_and_migration() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

        let fresh_path = dir.path().join("fresh.db");
        let _fresh = MessageStore::open_with_keyring(&fresh_path, &key_store).unwrap();
        let fresh_mode = std::fs::metadata(&fresh_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(fresh_mode, 0o600);

        let legacy_path = dir.path().join("legacy_perm.db");
        {
            let _plain = MessageStore::open_unencrypted_rw_for_test(&legacy_path).unwrap();
        }
        std::fs::set_permissions(&legacy_path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _migrated = MessageStore::open_with_keyring(&legacy_path, &key_store).unwrap();
        let migrated_mode = std::fs::metadata(&legacy_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(migrated_mode, 0o600);
    }

    #[test]
    fn concurrent_plaintext_migration_succeeds_without_leaking_tmp_files() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("concurrent_migrate.db");
        {
            let mut plain = MessageStore::open_unencrypted_rw_for_test(&db_path).unwrap();
            plain
                .upsert_thread(&StoredThread {
                    thread_id: "t_conc".into(),
                    name: "Concurrent".into(),
                    is_group: false,
                    last_ts: 42,
                })
                .unwrap();
        }

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let barrier = Arc::new(Barrier::new(6));
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let p = db_path.clone();
                let ks = key_store.clone();
                let b = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    b.wait();
                    let ms = MessageStore::open_with_keyring(&p, &ks).unwrap();
                    ms.all_threads().unwrap()
                })
            })
            .collect();

        for h in handles {
            let threads = h.join().unwrap();
            assert_eq!(threads.len(), 1);
            assert_eq!(threads[0].name, "Concurrent");
        }

        let leftover_tmps: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftover_tmps.is_empty());
    }

    #[test]
    fn bulk_migration_continues_past_failing_db_and_migrates_remaining_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let bad_future = dir.path().join("100_history.db");
        {
            let conn = Connection::open(&bad_future).unwrap();
            conn.execute_batch(&format!(
                "CREATE TABLE messages (msg_id TEXT PRIMARY KEY); PRAGMA user_version = {};",
                CURRENT_SCHEMA_VERSION + 9
            ))
            .unwrap();
        }
        let good_db = dir.path().join("200_history.db");
        {
            let mut plain = MessageStore::open_unencrypted_rw_for_test(&good_db).unwrap();
            plain
                .upsert_thread(&StoredThread {
                    thread_id: "t_good".into(),
                    name: "Good".into(),
                    is_group: false,
                    last_ts: 99,
                })
                .unwrap();
        }

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let count = MessageStore::migrate_history_db_paths_with_keyring(
            &[bad_future.clone(), good_db.clone()],
            &key_store,
        )
        .unwrap();
        assert_eq!(count, 1);
        assert!(std::fs::read(&bad_future)
            .unwrap()
            .starts_with(b"SQLite format 3"));
        assert!(!std::fs::read(&good_db)
            .unwrap()
            .starts_with(b"SQLite format 3"));
    }

    #[test]
    fn with_immediate_tx_rolls_back_on_error_and_preserves_primary_error() {
        let mut store = MessageStore::open_in_memory().unwrap();
        let err = store
            .with_immediate_tx(|s| -> Result<()> {
                s.upsert_thread(&StoredThread {
                    thread_id: "t_rollback".into(),
                    name: "Should Rollback".into(),
                    is_group: false,
                    last_ts: 100,
                })?;
                anyhow::bail!("primary write failure")
            })
            .unwrap_err();
        assert!(err.to_string().contains("primary write failure"));
        assert!(store.is_autocommit());
        assert!(store.all_threads().unwrap().is_empty());
    }

    #[test]
    fn with_immediate_tx_rolls_back_on_panic_and_rejects_nested_tx() {
        let mut store = MessageStore::open_in_memory().unwrap();
        let nested_err = store
            .with_immediate_tx(|s| s.with_immediate_tx(|_| Ok(())))
            .unwrap_err();
        assert!(nested_err.to_string().contains("nested"));
        assert!(store.is_autocommit());

        let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            store.with_immediate_tx(|s| -> Result<()> {
                s.upsert_thread(&StoredThread {
                    thread_id: "t_panic".into(),
                    name: "Should Rollback On Panic".into(),
                    is_group: false,
                    last_ts: 200,
                })?;
                #[allow(clippy::panic, reason = "explicit panic-rollback test")]
                {
                    panic!("simulated panic inside tx");
                }
            })
        }));
        assert!(panic_res.is_err());
        assert!(store.is_autocommit());
        assert!(store.all_threads().unwrap().is_empty());
    }

    #[test]
    fn open_readonly_snapshot_opens_wal_mode_db_without_sidecars() {
        let dir = tempfile::tempdir().unwrap();
        let src_path = dir.path().join("wal_source.db");
        {
            let conn = Connection::open(&src_path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE items (id TEXT PRIMARY KEY, val TEXT);
                 INSERT INTO items VALUES ('k1', 'v1');
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        }
        let raw_bytes = std::fs::read(&src_path).unwrap();
        let tmp = PrivateTempFile::from_bytes("wal_snap", &raw_bytes).unwrap();
        let tmp_path = tmp.path().to_path_buf();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&tmp_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        {
            let conn = open_readonly_snapshot(tmp.path()).unwrap();
            let val: String = conn
                .query_row("SELECT val FROM items WHERE id = 'k1'", [], |r| r.get(0))
                .unwrap();
            assert_eq!(val, "v1");
            assert!(conn
                .execute("INSERT INTO items VALUES ('k2', 'v2')", [])
                .is_err());
        }
        drop(tmp);
        assert!(!tmp_path.exists());
    }
}
