use anyhow::{Context, Result};

use crate::common::data_dir::AppPaths;
use crate::common::keyring_store::{MasterKeyStore, SqlCipherKey};
use rusqlite::{Connection, OpenFlags};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub mod importer;
pub mod messages;
pub mod models;
pub mod pool;
pub mod sync_ingest;
pub mod thread_cache;
pub mod threads;

pub use importer::*;
pub use models::*;
pub use pool::SqliteStorePool;
pub use sync_ingest::{
    commit_conv_archives_to_store, commit_mobile_backup_in_store, commit_phone_sync_in_store,
    commit_sync_v2_messages_in_store, extract_conv_archives_from_entries,
    persist_resolved_thread_names_in_store, ConvArchive, RawArchiveRow,
};
pub use thread_cache::{load_threads_cache, save_threads_cache};
pub use threads::{
    persist_threads, persist_threads_with_poll_state, persist_threads_with_ws_state,
};

pub const CURRENT_SCHEMA_VERSION: i64 = 4;

const SQLITE_PLAINTEXT_HEADER: &[u8] = b"SQLite format 3\0";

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

fn create_private_empty_file(path: &Path) -> Result<()> {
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
    })?;
    Ok(())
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

fn check_supported_schema_version(user_version: i64) -> Result<()> {
    if user_version > CURRENT_SCHEMA_VERSION {
        anyhow::bail!(
            "Cơ sở dữ liệu SQLite có phiên bản schema ({user_version}) mới hơn phiên bản ứng dụng hỗ trợ ({CURRENT_SCHEMA_VERSION}). Vui lòng nâng cấp AloLite."
        );
    }
    Ok(())
}

// Serializes one-time plaintext->SQLCipher migration I/O across threads in the same process;
// paired with an OS-level exclusive file lock in `MigrationFileLock` for cross-process safety.
static MIGRATION_LOCK: Mutex<()> = Mutex::new(());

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

struct TempFileGuard {
    path: Option<PathBuf>,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            if let Err(err) = std::fs::remove_file(&path) {
                if err.kind() != ErrorKind::NotFound {
                    crate::logger::log_tag(
                        "store",
                        crate::logger::LogLevel::Warn,
                        &format!(
                            "failed to remove temporary SQLCipher migration file {}: {err}",
                            path.display()
                        ),
                    );
                }
            }
        }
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
    match std::fs::remove_file(&tmp_path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| {
                format!(
                    "failed to remove stale SQLCipher migration temp file: {}",
                    tmp_path.display()
                )
            });
        }
    }
    let tmp_str = tmp_path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("đường dẫn cơ sở dữ liệu không phải UTF-8 hợp lệ"))?;

    let mut tmp_guard = TempFileGuard::new(tmp_path.clone());
    let exported_user_version: i64;

    {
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

        create_private_empty_file(&tmp_path)?;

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
    }

    // Verify encrypted DB opens with the derived key and preserved user_version before replacing plaintext.
    {
        let verify = open_encrypted_connection(
            &tmp_path,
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

    enforce_private_db_permissions(&tmp_path)?;
    std::fs::rename(&tmp_path, path)?;
    tmp_guard.disarm();

    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        let sidecar_path = PathBuf::from(sidecar);
        // Best-effort cleanup of stale plaintext WAL/SHM sidecars after atomic rename; missing files are expected.
        if let Err(err) = std::fs::remove_file(&sidecar_path) {
            if err.kind() != ErrorKind::NotFound {
                crate::logger::log_tag(
                    "store",
                    crate::logger::LogLevel::Warn,
                    &format!(
                        "failed to remove stale SQLite sidecar {} after migration: {err}",
                        sidecar_path.display()
                    ),
                );
            }
        }
    }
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
                crate::logger::log_tag(
                    "storage",
                    crate::logger::LogLevel::Warn,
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
        Self::open_with_keyring(path, &MasterKeyStore::default())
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
                    crate::logger::log_tag(
                        "store",
                        crate::logger::LogLevel::Warn,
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

    /// Opens an unencrypted SQLite backup strictly read-only without running WAL or schema migrations.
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

        let user_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        check_supported_schema_version(user_version)?;

        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS messages (
                msg_id TEXT PRIMARY KEY,
                thread_id TEXT NOT NULL,
                sender_id TEXT,
                sender_name TEXT,
                text TEXT,
                msg_type TEXT,
                ts INTEGER,
                is_outgoing INTEGER,
                raw_json TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_thread_ts ON messages(thread_id, ts);
            CREATE TABLE IF NOT EXISTS threads (
                thread_id TEXT PRIMARY KEY,
                name TEXT,
                is_group INTEGER,
                last_ts INTEGER
            );",
        )?;
        if user_version < 1 {
            conn.execute_batch(
                "BEGIN;
                 DELETE FROM messages WHERE text = 'sendBubbleMessage';
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        if user_version < 2 {
            migrate_v2(&conn)?;
        }
        if user_version < 3 {
            migrate_v3(&conn)?;
        }
        if user_version < 4 {
            migrate_v4(&conn)?;
        }

        Ok(Self { conn })
    }
}

fn migrate_v2(conn: &Connection) -> Result<()> {
    let mut existing_cols = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(threads)")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
        for name in rows {
            existing_cols.insert(name?);
        }
    }

    conn.execute_batch("BEGIN")?;
    let res = (|| -> Result<()> {
        for (col, def) in [
            ("last_seen_id", "TEXT"),
            ("unread_ids_json", "TEXT NOT NULL DEFAULT '[]'"),
            ("mention_ids_json", "TEXT NOT NULL DEFAULT '[]'"),
            ("is_marked_unread", "INTEGER NOT NULL DEFAULT 0"),
            ("is_muted", "INTEGER NOT NULL DEFAULT 0"),
            ("muted_until", "INTEGER"),
        ] {
            if !existing_cols.contains(col) {
                conn.execute_batch(&format!("ALTER TABLE threads ADD COLUMN {col} {def};"))?;
            }
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sync_state (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL
            );
            PRAGMA user_version = 2;",
        )?;
        Ok(())
    })();
    if res.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort rollback must not mask migration error"
        )]
        let _ = conn.execute_batch("ROLLBACK");
    }
    res
}

fn migrate_v3(conn: &Connection) -> Result<()> {
    let mut existing_cols = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(messages)")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
        for name in rows {
            existing_cols.insert(name?);
        }
    }

    conn.execute_batch("BEGIN")?;
    let res = (|| -> Result<()> {
        for (col, def) in [
            ("text_folded", "TEXT NOT NULL DEFAULT ''"),
            ("sender_name_folded", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if !existing_cols.contains(col) {
                conn.execute_batch(&format!("ALTER TABLE messages ADD COLUMN {col} {def};"))?;
            }
        }

        // Backfill folded columns for any pre-existing messages before rebuilding the FTS5 index.
        let mut rows_to_backfill: Vec<(i64, String, String)> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT rowid, COALESCE(text, ''), COALESCE(sender_name, '')
                 FROM messages
                 WHERE (text_folded = '' AND text <> '')
                    OR (sender_name_folded = '' AND sender_name <> '')",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            for row in rows {
                rows_to_backfill.push(row?);
            }
        }
        if !rows_to_backfill.is_empty() {
            let mut upd = conn.prepare(
                "UPDATE messages SET text_folded = ?1, sender_name_folded = ?2 WHERE rowid = ?3",
            )?;
            for (rowid, text, sender_name) in rows_to_backfill {
                let tf = crate::common::strip_vn_diacritics(&text);
                let sf = crate::common::strip_vn_diacritics(&sender_name);
                upd.execute(rusqlite::params![tf, sf, rowid])?;
            }
        }

        conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                text_folded,
                sender_name_folded,
                content='messages',
                content_rowid='rowid',
                tokenize='unicode61'
            );
            CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(rowid, text_folded, sender_name_folded)
                VALUES (new.rowid, new.text_folded, new.sender_name_folded);
            END;
            CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, text_folded, sender_name_folded)
                VALUES ('delete', old.rowid, old.text_folded, old.sender_name_folded);
            END;
            CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE OF text_folded, sender_name_folded ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, text_folded, sender_name_folded)
                VALUES ('delete', old.rowid, old.text_folded, old.sender_name_folded);
                INSERT INTO messages_fts(rowid, text_folded, sender_name_folded)
                VALUES (new.rowid, new.text_folded, new.sender_name_folded);
            END;
            INSERT INTO messages_fts(messages_fts) VALUES('rebuild');
            PRAGMA user_version = 3;",
        )?;
        Ok(())
    })();
    if res.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort rollback must not mask migration error"
        )]
        let _ = conn.execute_batch("ROLLBACK");
    }
    res
}

fn migrate_v4(conn: &Connection) -> Result<()> {
    // Supports cursor-based history pagination:
    // WHERE thread_id = ?1 AND (ts, msg_id) < (?2, ?3) ORDER BY ts DESC, msg_id DESC LIMIT ?4
    conn.execute_batch(
        "BEGIN;
         CREATE INDEX IF NOT EXISTS idx_messages_thread_ts_id
             ON messages(thread_id, ts DESC, msg_id DESC);
         PRAGMA user_version = 4;
         COMMIT;",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Thread;

    #[test]
    fn local_time_when_hydrating_seconds_and_milliseconds() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "thread-1".into(),
                name: "Example".into(),
                is_group: false,
                last_ts: 1793467800000,
            })
            .unwrap();
        for (id, ts) in [("msg-0001", 1793467800), ("msg-0002", 1793467800000)] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "thread-1".into(),
                    sender_id: "user-1".into(),
                    sender_name: "Example".into(),
                    text: "hello".into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }
        let mut threads = Vec::new();
        assert_eq!(store.hydrate_threads(&mut threads, 10).unwrap(), 2);
        let expected = crate::clock::message_time(1793467800000);
        assert_eq!(threads[0].time, expected);
        for message in &threads[0].messages {
            assert_eq!(message.time, expected);
        }
        assert_eq!(
            store.messages_for("thread-1", 10).unwrap()[0].ts,
            1793467800
        );
    }

    #[test]
    fn test_insert_twice_returns_false() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let msg = StoredMessage {
            msg_id: "m_1001".into(),
            thread_id: "thread_1".into(),
            sender_id: "u_1".into(),
            sender_name: "Alice".into(),
            text: "Hello".into(),
            msg_type: "chat.text".into(),
            ts: 1700000000,
            is_outgoing: false,
            raw_json: String::new(),
        };

        assert!(store.upsert_message(&msg).unwrap());
        assert!(!store.upsert_message(&msg).unwrap());

        let loaded = store.messages_for("thread_1", 10).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, "Hello");
    }

    #[test]
    fn test_messages_for_returns_ordered_rows() {
        let mut store = MessageStore::open(":memory:").unwrap();
        for i in 1..=5 {
            store
                .upsert_message(&StoredMessage {
                    msg_id: format!("m_{i}"),
                    thread_id: "t_test".into(),
                    sender_id: "u_1".into(),
                    sender_name: "Alice".into(),
                    text: format!("msg {i}"),
                    msg_type: "chat.text".into(),
                    ts: 1000 + i,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }

        let loaded = store.messages_for("t_test", 3).unwrap();
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0].msg_id, "m_3");
        assert_eq!(loaded[1].msg_id, "m_4");
        assert_eq!(loaded[2].msg_id, "m_5");
    }

    #[test]
    fn oldest_msg_id_skips_local_ids_and_last_ts_never_goes_back() {
        let mut store = MessageStore::open(":memory:").unwrap();

        let thread_id = "t_oldest_order";
        let msgs = [
            ("out_client_001", 1000_i64),
            ("1002", 1002),
            ("1005", 1005),
            ("t_oldest_order_1003", 1003),
            ("1001", 1001),
        ];
        for (id, ts) in msgs {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: thread_id.into(),
                    sender_id: "u_1".into(),
                    sender_name: "User".into(),
                    text: "t".into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }

        assert_eq!(store.oldest_msg_id(thread_id).as_deref(), Some("1001"));

        store
            .upsert_thread(&StoredThread {
                thread_id: thread_id.into(),
                name: "Topic".into(),
                is_group: false,
                last_ts: 5000,
            })
            .unwrap();

        store
            .upsert_thread(&StoredThread {
                thread_id: thread_id.into(),
                name: "Topic Renamed".into(),
                is_group: false,
                last_ts: 2000,
            })
            .unwrap();

        let all = store.all_threads().unwrap();
        let loaded = all.iter().find(|t| t.thread_id == thread_id).unwrap();
        assert_eq!(loaded.name, "Topic Renamed");
        assert_eq!(loaded.last_ts, 5000);
    }

    #[test]
    fn test_persist_threads_and_upsert_thread() {
        use crate::protocol::messaging::{ChatMessage, Thread};

        let mut store = MessageStore::open(":memory:").unwrap();

        let t1 = Thread {
            id: "123".into(),
            name: "Alice".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "m_1".into(),
                sender: "Alice".into(),
                text: "Hi".into(),
                time: "10:00".into(),
                is_outgoing: false,
                ts: 1000,
                ..Default::default()
            }],
            ..Default::default()
        };

        let t2 = Thread {
            id: "456".into(),
            name: "Nhóm bạn".into(),
            is_group: true,
            messages: vec![
                ChatMessage {
                    id: "m_2".into(),
                    sender: "Bob".into(),
                    text: "Alo".into(),
                    time: "10:01".into(),
                    is_outgoing: false,
                    ts: 2000,
                    ..Default::default()
                },
                ChatMessage {
                    id: "m_skip".into(),
                    sender: "Tôi".into(),
                    text: "sendBubbleMessage".into(),
                    time: "10:02".into(),
                    is_outgoing: true,
                    ts: 3000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let new_msgs = persist_threads(&mut store, &[t1, t2]).unwrap();
        assert_eq!(new_msgs, 2);

        let threads = store.all_threads().unwrap();
        assert_eq!(threads.len(), 2);
        assert_eq!(threads[0].thread_id, "456");
        assert_eq!(threads[0].last_ts, 2000);
        assert!(threads[0].is_group);

        assert_eq!(threads[1].thread_id, "123");
        assert_eq!(threads[1].last_ts, 1000);
        assert!(!threads[1].is_group);
    }

    #[test]
    fn test_persist_and_load_client_message_id() {
        use crate::protocol::messaging::{ChatMessage, Thread};
        let mut store = MessageStore::open(":memory:").unwrap();
        let t = Thread {
            id: "user_99".into(),
            name: "Test Client Msg ID".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "srv_99".into(),
                client_message_id: "cli_123456789".into(),
                sender: "Peer".into(),
                text: "Hello with cli id".into(),
                time: "12:00".into(),
                is_outgoing: false,
                ts: 1731215400000,
                ..Default::default()
            }],
            ..Default::default()
        };
        persist_threads(&mut store, std::slice::from_ref(&t)).unwrap();
        let mut loaded = vec![Thread {
            id: "user_99".into(),
            name: "Test Client Msg ID".into(),
            is_group: false,
            ..Default::default()
        }];
        store.hydrate_threads(&mut loaded, 10).unwrap();
        assert_eq!(loaded[0].messages.len(), 1);
        assert_eq!(loaded[0].messages[0].client_message_id, "cli_123456789");
    }

    #[test]
    fn persist_and_hydrate_roundtrips_mentions_from_wire_ref_and_mention_info() {
        use crate::protocol::messaging::{ChatMessage, Thread, WireMessageRef};
        let mut store = MessageStore::open(":memory:").unwrap();

        let mut live_wire = WireMessageRef::default();
        live_wire.fields.insert(
            "mentions".into(),
            serde_json::json!([{ "uid": "user-1", "pos": 0, "len": 18, "type": 0 }]),
        );

        let mut string_wire = WireMessageRef::default();
        string_wire.fields.insert(
            "mentionInfo".into(),
            serde_json::json!(r#"[{"uid":"-1","pos":0,"len":4,"type":1}]"#),
        );

        let t = Thread {
            id: "group_42".into(),
            name: "Group Mentions".into(),
            is_group: true,
            messages: vec![
                ChatMessage {
                    id: "srv_m1".into(),
                    sender: "Duy Lam".into(),
                    text: "@Nguyễn Quốc Đương nộp báo cáo".into(),
                    time: "10:51".into(),
                    is_outgoing: false,
                    ts: 1_731_215_400_000,
                    wire_ref: live_wire,
                    ..Default::default()
                },
                ChatMessage {
                    id: "srv_m2".into(),
                    sender: "Tôi".into(),
                    text: "@all vào họp".into(),
                    time: "10:52".into(),
                    is_outgoing: true,
                    ts: 1_731_215_460_000,
                    wire_ref: string_wire,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        persist_threads(&mut store, std::slice::from_ref(&t)).unwrap();
        let mut loaded = vec![Thread {
            id: "group_42".into(),
            name: "Group Mentions".into(),
            is_group: true,
            ..Default::default()
        }];
        store.hydrate_threads(&mut loaded, 10).unwrap();
        assert_eq!(loaded[0].messages.len(), 2);
        assert_eq!(
            loaded[0].messages[0].wire_ref.fields.get("mentions"),
            Some(&serde_json::json!([{ "uid": "user-1", "pos": 0, "len": 18, "type": 0 }]))
        );
        assert_eq!(
            loaded[0].messages[1].wire_ref.fields.get("mentions"),
            Some(&serde_json::json!([{ "uid": "-1", "pos": 0, "len": 4, "type": 1 }]))
        );
    }

    #[test]
    fn delete_thread_and_search_messages_work() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let t = StoredThread {
            thread_id: "t_del".into(),
            name: "Hội thoại xóa".into(),
            is_group: false,
            last_ts: 1000,
        };
        store.upsert_thread(&t).unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m_del_1".into(),
                thread_id: "t_del".into(),
                sender_id: "u_1".into(),
                sender_name: "Ngọc".into(),
                text: "Cần tìm kiếm keyword đặc biệt".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: String::new(),
            })
            .unwrap();

        let hits = store.search_messages("keyword đặc biệt", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].msg_id, "m_del_1");

        let name_hits = store.search_messages("ngọc", 10).unwrap();
        assert_eq!(name_hits.len(), 1);

        store.delete_thread("t_del").unwrap();
        assert!(store.messages_for("t_del", 10).unwrap().is_empty());
        assert!(!store
            .all_threads()
            .unwrap()
            .iter()
            .any(|th| th.thread_id == "t_del"));
        assert!(store
            .search_messages("keyword đặc biệt", 10)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn import_history_from_path_migrates_sqlite_and_json_directory() {
        use crate::protocol::messaging::{ChatMessage, Thread};

        let temp_dir =
            std::env::temp_dir().join(format!("test_store_import_{}", std::process::id()));
        drop(std::fs::remove_dir_all(&temp_dir));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let src_json = temp_dir.join("threads_cache.json");
        let sample_threads = vec![Thread {
            id: "t_json".into(),
            name: "From JSON".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "m_j1".into(),
                sender: "Alice".into(),
                text: "Text from JSON".into(),
                time: "12:00".into(),
                is_outgoing: false,
                ts: 1000,
                ..Default::default()
            }],
            ..Default::default()
        }];
        std::fs::write(
            &src_json,
            serde_json::to_string_pretty(&sample_threads).unwrap(),
        )
        .unwrap();

        let dst_db = temp_dir.join("imported.db");
        let rep = import_history_from_path(&temp_dir, dst_db.to_str().unwrap()).unwrap();

        assert_eq!(rep.threads_imported, 1);
        assert_eq!(rep.messages_imported, 1);

        let store = MessageStore::open(dst_db.to_str().unwrap()).unwrap();
        let loaded = store.messages_for("t_json", 10).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, "Text from JSON");

        drop(std::fs::remove_dir_all(&temp_dir));
    }

    #[test]
    fn jxl_to_jpg_url_and_decode_zalo_cipher_payload_work() {
        let jxl = "https://example.com/jxl/sample.jxl?jxlstatus=1&token=abc";
        let jpg = jxl_to_jpg_url(jxl);
        assert_eq!(jpg, "https://example.com/jpg/sample.jpg?token=abc");

        let plain = "Hello world";
        let key = "de039414865b856ea650d3305b1f387f";
        let key_chars: Vec<char> = key.chars().collect();
        let enc: String = plain
            .chars()
            .enumerate()
            .map(|(i, c)| {
                let k = key_chars[i % key_chars.len()] as u32;
                char::from_u32(c as u32 ^ k).unwrap_or(c)
            })
            .collect();

        let json_enc = serde_json::Value::String(enc).to_string();
        let dec = decode_zalo_cipher_payload(&json_enc, key);
        assert_eq!(dec, plain);
    }

    #[test]
    fn upsert_thread_preserves_real_name_when_incoming_is_generic() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Team AloLite".into(),
                is_group: true,
                last_ts: 1000,
            })
            .unwrap();

        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Nhóm 123456".into(),
                is_group: true,
                last_ts: 2000,
            })
            .unwrap();

        let threads = store.all_threads().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].name, "Team AloLite");
        assert_eq!(threads[0].last_ts, 2000);

        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Team AloLite V2".into(),
                is_group: true,
                last_ts: 3000,
            })
            .unwrap();

        let threads = store.all_threads().unwrap();
        assert_eq!(threads[0].name, "Team AloLite V2");
    }

    #[test]
    fn commit_conv_archives_preserves_sqlite_name_when_cache_is_empty() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "998877".into(),
                name: "Dev Core".into(),
                is_group: true,
                last_ts: 100,
            })
            .unwrap();

        let mut cached_threads: Vec<Thread> = Vec::new();
        let archives = vec![ConvArchive {
            stem_fid: None,
            stem_gid: Some(1),
            rows: vec![RawArchiveRow {
                sender_id_num: 10,
                cli_msg_id: 500,
                glb_msg_id: 9001,
                msg_type_num: 1,
                ts: 2000,
                content_opt: Some("xin chao".into()),
                bin_net_opt: None,
            }],
        }];
        let mut fid_map = std::collections::HashMap::new();
        fid_map.insert(10, "2000001".into());
        let mut gid_map = std::collections::HashMap::new();
        gid_map.insert(1, "998877".into());

        let imported = commit_conv_archives_to_store(
            &mut store,
            &mut cached_threads,
            archives,
            &fid_map,
            &gid_map,
            "1000001",
            "Me",
            None,
        )
        .unwrap();
        assert_eq!(imported, 1);

        let stored = store.all_threads().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].name, "Dev Core");
        assert_eq!(cached_threads.len(), 1);
        assert_eq!(cached_threads[0].name, "Dev Core");
    }

    #[test]
    fn commit_conv_archives_resolves_prefixed_group_name_when_cache_uses_g_prefix() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "554433".into(),
                name: "Product Sync".into(),
                is_group: true,
                last_ts: 100,
            })
            .unwrap();

        let mut cached_threads = vec![Thread {
            id: "g554433".into(),
            name: "Nhóm g554433".into(),
            is_group: true,
            ..Default::default()
        }];
        let archives = vec![ConvArchive {
            stem_fid: None,
            stem_gid: Some(2),
            rows: vec![RawArchiveRow {
                sender_id_num: 10,
                cli_msg_id: 501,
                glb_msg_id: 9002,
                msg_type_num: 1,
                ts: 2500,
                content_opt: Some("hello".into()),
                bin_net_opt: None,
            }],
        }];
        let fid_map = std::collections::HashMap::new();
        let mut gid_map = std::collections::HashMap::new();
        gid_map.insert(2, "554433".into());

        commit_conv_archives_to_store(
            &mut store,
            &mut cached_threads,
            archives,
            &fid_map,
            &gid_map,
            "1000001",
            "Me",
            None,
        )
        .unwrap();

        assert_eq!(cached_threads.len(), 1);
        assert_eq!(cached_threads[0].name, "Product Sync");
    }

    #[test]
    fn persist_resolved_thread_names_updates_sqlite_when_restarted() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "776655".into(),
                name: "Nhóm 776655".into(),
                is_group: true,
                last_ts: 1000,
            })
            .unwrap();

        let resolved = vec![
            Thread {
                id: "776655".into(),
                name: "Nhóm Dự Án".into(),
                is_group: true,
                ..Default::default()
            },
            Thread {
                id: "889900".into(),
                name: "Nhóm 889900".into(),
                is_group: true,
                ..Default::default()
            },
        ];
        persist_resolved_thread_names_in_store(&mut store, &resolved).unwrap();

        let mut fresh: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut fresh, 10).unwrap();
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].id, "776655");
        assert_eq!(fresh[0].name, "Nhóm Dự Án");
    }

    #[test]
    fn unread_last_seen_id_is_monotonic_across_hydrate_and_persist_inv6() {
        use crate::protocol::messaging::unread::UnreadState;
        use crate::protocol::messaging::ChatMessage;

        let mut store = MessageStore::open(":memory:").unwrap();
        let mut unread = UnreadState::default();
        unread.advance_seen("100");
        unread.observe(&[ChatMessage {
            id: "105".into(),
            sender: "Alice".into(),
            text: "New msg".into(),
            ts: 1700000105,
            is_outgoing: false,
            ..Default::default()
        }]);
        assert_eq!(unread.count(), 1);

        let thread = Thread {
            id: "u_10".into(),
            name: "Alice".into(),
            unread,
            messages: vec![ChatMessage {
                id: "105".into(),
                sender: "Alice".into(),
                text: "New msg".into(),
                ts: 1700000105,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        persist_threads(&mut store, &[thread]).unwrap();

        store.mark_thread_seen("u_10", "105").unwrap();
        let mut restarted: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut restarted, 20).unwrap();
        assert_eq!(restarted.len(), 1);
        assert_eq!(restarted[0].unread.last_seen_id.as_deref(), Some("105"));
        assert_eq!(restarted[0].unread.count(), 0);

        let mut older_unread = UnreadState::default();
        older_unread.advance_seen("90");
        let older_thread = Thread {
            id: "u_10".into(),
            name: "Alice".into(),
            unread: older_unread,
            ..Default::default()
        };
        persist_threads(&mut store, &[older_thread]).unwrap();

        let mut after_older: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut after_older, 20).unwrap();
        assert_eq!(after_older[0].unread.last_seen_id.as_deref(), Some("105"));
    }

    #[test]
    fn unread_cursor_and_poll_state_commit_atomically_inv6() {
        use crate::protocol::messaging::polling::PollState;
        use crate::protocol::messaging::ChatMessage;

        let mut store = MessageStore::open(":memory:").unwrap();
        let ps = PollState {
            last_action_id: "999888777".into(),
            last_action_id_other: "111222333".into(),
            ..Default::default()
        };

        let mut t = Thread {
            id: "g_55".into(),
            name: "Core".into(),
            is_group: true,
            messages: vec![ChatMessage {
                id: "500".into(),
                sender: "Bob".into(),
                text: "Hello".into(),
                ts: 1700000500,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        t.unread.advance_seen("500");

        persist_threads_with_poll_state(&mut store, &[t], Some(&ps)).unwrap();

        let loaded_ps = store.load_poll_state().unwrap().unwrap();
        assert_eq!(loaded_ps.last_action_id, "999888777");
        assert_eq!(loaded_ps.last_action_id_other, "111222333");
    }

    #[test]
    fn ws_queue_state_persists_atomically_and_roundtrips() {
        let mut store = MessageStore::open(":memory:").unwrap();
        assert_eq!(store.load_ws_queue_state().unwrap(), None);

        let mut ws = crate::protocol::socket::WsQueueState::default();
        ws.update_from_payload(
            510,
            1,
            &serde_json::json!({
                "data": {
                    "lastActionId": "14762018147282",
                    "queueStatus": {
                        "510_1": { "lastId": "14762018147282", "ids": ["14762018147282"] }
                    }
                }
            }),
        );

        let t = Thread {
            id: "peer_ws".into(),
            name: "Alice".into(),
            messages: vec![crate::protocol::ChatMessage {
                id: "14762018147282".into(),
                sender: "Alice".into(),
                text: "Realtime".into(),
                ts: 1700000900,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };

        let inserted = persist_threads_with_ws_state(&mut store, &[t], Some(&ws)).unwrap();
        assert_eq!(inserted, 1);

        let loaded_ws = store.load_ws_queue_state().unwrap().unwrap();
        assert_eq!(loaded_ws, ws);
        assert_eq!(
            loaded_ws.cursor_for(510, 1).0,
            serde_json::json!("14762018147282")
        );
    }

    #[test]
    fn migration_v2_upgrades_v1_db_and_rejects_future_schema() {
        let dir = std::env::temp_dir().join(format!(
            "alolite_mig_v2_{}_{}",
            std::process::id(),
            crate::clock::unix_now()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");
        let db_str = db_path.to_str().unwrap();

        {
            let conn = rusqlite::Connection::open(db_str).unwrap();
            conn.execute_batch(
                "CREATE TABLE messages (
                    msg_id TEXT PRIMARY KEY,
                    thread_id TEXT NOT NULL,
                    sender_id TEXT,
                    sender_name TEXT,
                    text TEXT,
                    msg_type TEXT,
                    ts INTEGER,
                    is_outgoing INTEGER,
                    raw_json TEXT
                );
                CREATE TABLE threads (
                    thread_id TEXT PRIMARY KEY,
                    name TEXT,
                    is_group INTEGER,
                    last_ts INTEGER
                );
                INSERT INTO threads (thread_id, name, is_group, last_ts) VALUES ('t1', 'Legacy', 0, 100);
                PRAGMA user_version = 1;",
            )
            .unwrap();
        }

        let store = MessageStore::open(db_str).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);
        let unreads = store.load_thread_unreads().unwrap();
        assert!(unreads.contains_key("t1"));
        assert_eq!(unreads["t1"].last_seen_id, None);

        store
            .conn
            .execute_batch("PRAGMA user_version = 99;")
            .unwrap();
        drop(store);

        let err = MessageStore::open(db_str).err().unwrap();
        assert!(err.to_string().contains("99"));
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn call_message_roundtrips_outcome_and_duration_without_extra_schema_columns() {
        use crate::protocol::messaging::{CallOutcome, ChatMessage, MessageKind};

        let mut store = MessageStore::open(":memory:").unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            ver, CURRENT_SCHEMA_VERSION,
            "schema version should match CURRENT_SCHEMA_VERSION"
        );

        let call_msg = ChatMessage {
            id: "call_9001".into(),
            kind: MessageKind::Call,
            sender: "Tôi".into(),
            sender_id: Some("0".into()),
            text: "Cuộc gọi thoại (01:23)".into(),
            time: "12:00".into(),
            is_outgoing: true,
            ts: 1_700_000_000_000,
            call_outcome: Some(CallOutcome::Completed),
            call_duration_secs: Some(83),
            ..Default::default()
        };

        let mut sm = StoredMessage::from(&call_msg);
        sm.thread_id = "peer-1".into();
        assert_eq!(sm.msg_type, "chat.call");

        assert!(store.upsert_message(&sm).unwrap());
        assert!(!store.upsert_message(&sm).unwrap());

        let mut threads = vec![Thread {
            id: "peer-1".into(),
            name: "Bạn bè".into(),
            ..Default::default()
        }];
        store.hydrate_threads(&mut threads, 20).unwrap();

        assert_eq!(threads[0].messages.len(), 1);
        let hydrated = &threads[0].messages[0];
        assert_eq!(hydrated.id, "call_9001");
        assert_eq!(hydrated.kind, MessageKind::Call);
        assert_eq!(hydrated.call_outcome, Some(CallOutcome::Completed));
        assert_eq!(hydrated.call_duration_secs, Some(83));
    }

    #[test]
    fn encrypted_db_lacks_plaintext_header_when_created() {
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::Arc;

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
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::Arc;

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
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::Arc;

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
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::Arc;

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
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::Arc;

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
        use crate::common::keyring_store::{KeyringError, MasterKeyBackend};
        use std::sync::Arc;
        use zeroize::Zeroizing;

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
    fn plaintext_db_with_newer_schema_version_is_rejected_before_migration() {
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::Arc;

        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("future_schema.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(&format!(
                "CREATE TABLE messages (msg_id TEXT PRIMARY KEY); PRAGMA user_version = {};",
                CURRENT_SCHEMA_VERSION + 5
            ))
            .unwrap();
        }
        assert!(std::fs::read(&db_path)
            .unwrap()
            .starts_with(b"SQLite format 3"));

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let err = MessageStore::open_with_keyring(&db_path, &key_store)
            .err()
            .expect("future schema DB must be rejected");
        assert!(err.to_string().contains("schema"));
        // File must remain untouched plaintext (not destructively migrated).
        assert!(std::fs::read(&db_path)
            .unwrap()
            .starts_with(b"SQLite format 3"));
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
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Arc;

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
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::{Arc, Barrier};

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
        use crate::common::keyring_store::InMemoryKeyringBackend;
        use std::sync::Arc;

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
}
