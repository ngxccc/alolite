use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

use anyhow::Result;

use crate::common::keyring_store::MasterKeyStore;
use crate::storage::MessageStore;

const MAX_READ_CONNECTIONS: usize = 4;

struct ReadPoolState {
    idle: Vec<MessageStore>,
    active: usize,
}

/// Separates one dedicated read-write SQLite/SQLCipher connection from a bounded pool of read-only connections.
pub struct SqliteStorePool {
    path: PathBuf,
    key_store: MasterKeyStore,
    is_memory: bool,
    initialized: AtomicBool,
    writer: Mutex<Option<MessageStore>>,
    readers: Mutex<ReadPoolState>,
    read_cv: Condvar,
}

impl SqliteStorePool {
    pub fn new(path: impl Into<PathBuf>, key_store: MasterKeyStore) -> Self {
        let path = path.into();
        let is_memory = path == Path::new(":memory:");
        Self {
            path,
            key_store,
            is_memory,
            initialized: AtomicBool::new(false),
            writer: Mutex::new(None),
            readers: Mutex::new(ReadPoolState {
                idle: Vec::with_capacity(MAX_READ_CONNECTIONS),
                active: 0,
            }),
            read_cv: Condvar::new(),
        }
    }

    /// Runs a write (or read-modify-write) closure on the dedicated write connection.
    pub fn write<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&mut MessageStore) -> Result<T>,
    {
        let mut guard = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            let store = MessageStore::open_with_keyring(&self.path, &self.key_store)?;
            *guard = Some(store);
            self.initialized.store(true, Ordering::Release);
        }
        let store = guard
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("write connection missing after open"))?;
        f(store)
    }

    /// Runs a read-only closure on a pooled read-only connection without waiting on `writer`.
    pub fn read<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&MessageStore) -> Result<T>,
    {
        if self.is_memory {
            let mut guard = self
                .writer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.is_none() {
                let store = MessageStore::open_with_keyring(&self.path, &self.key_store)?;
                *guard = Some(store);
                self.initialized.store(true, Ordering::Release);
            }
            let store = guard
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("in-memory connection missing after open"))?;
            return f(store);
        }

        self.ensure_initialized()?;

        let mut pooled = self.acquire_reader()?;
        let store = pooled.store()?;
        let res = f(store);
        if res.is_err() {
            pooled.discard();
        }
        res
    }

    /// Drops all cached write and read-only connections (used before wiping or replacing the DB file).
    pub fn invalidate(&self) {
        self.initialized.store(false, Ordering::Release);
        {
            let mut w = self
                .writer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *w = None;
        }
        {
            let mut r = self
                .readers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            r.idle.clear();
        }
    }

    fn ensure_initialized(&self) -> Result<()> {
        if self.initialized.load(Ordering::Acquire) {
            return Ok(());
        }
        self.write(|_store| Ok(()))
    }

    fn acquire_reader(&self) -> Result<ReaderGuard<'_>> {
        let existing = {
            let mut state = self
                .readers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while state.idle.is_empty() && state.active >= MAX_READ_CONNECTIONS {
                state = self
                    .read_cv
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            state.active += 1;
            state.idle.pop()
        };

        let store = match existing {
            Some(s) => s,
            None => match MessageStore::open_with_keyring_readonly(&self.path, &self.key_store) {
                Ok(s) => s,
                Err(err) => {
                    let mut state = self
                        .readers
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.active = state.active.saturating_sub(1);
                    self.read_cv.notify_one();
                    return Err(err);
                }
            },
        };

        Ok(ReaderGuard {
            pool: self,
            store: Some(store),
        })
    }
}

struct ReaderGuard<'a> {
    pool: &'a SqliteStorePool,
    store: Option<MessageStore>,
}

impl ReaderGuard<'_> {
    fn store(&self) -> Result<&MessageStore> {
        self.store
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("reader connection missing from guard"))
    }

    fn discard(&mut self) {
        self.store = None;
    }
}

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        let mut state = self
            .pool
            .readers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(store) = self.store.take() {
            if state.idle.len() < MAX_READ_CONNECTIONS {
                state.idle.push(store);
            }
        }
        state.active = state.active.saturating_sub(1);
        self.pool.read_cv.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::keyring_store::InMemoryKeyringBackend;
    use crate::protocol::messaging::ChatMessage;
    use crate::storage::StoredMessage;
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn temp_db_path(name: &str) -> (PathBuf, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "alolite_pool_test_{name}_{}_{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("history.db");
        (dir, db)
    }

    #[test]
    fn pragmas_are_configured_on_write_and_readonly_connections() {
        let (dir, db_path) = temp_db_path("pragmas");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let pool = SqliteStorePool::new(&db_path, key_store);

        pool.write(|store| {
            let conn = &store.conn;
            let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            let sync: i64 = conn.query_row("PRAGMA synchronous", [], |r| r.get(0))?;
            let cache: i64 = conn.query_row("PRAGMA cache_size", [], |r| r.get(0))?;
            let temp_store: i64 = conn.query_row("PRAGMA temp_store", [], |r| r.get(0))?;
            let busy: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
            let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
            let _mmap: i64 = conn.query_row("PRAGMA mmap_size", [], |r| r.get(0))?;

            assert_eq!(journal.to_ascii_lowercase(), "wal");
            assert_eq!(sync, 1); // NORMAL
            assert_eq!(cache, -64000);
            assert_eq!(temp_store, 2); // MEMORY
            assert_eq!(busy, 5000);
            assert_eq!(fk, 1);
            Ok(())
        })
        .unwrap();

        pool.read(|store| {
            let conn = &store.conn;
            let query_only: i64 = conn.query_row("PRAGMA query_only", [], |r| r.get(0))?;
            let cache: i64 = conn.query_row("PRAGMA cache_size", [], |r| r.get(0))?;
            let temp_store: i64 = conn.query_row("PRAGMA temp_store", [], |r| r.get(0))?;
            let busy: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
            assert_eq!(query_only, 1);
            assert_eq!(cache, -64000);
            assert_eq!(temp_store, 2);
            assert_eq!(busy, 5000);
            Ok(())
        })
        .unwrap();

        pool.invalidate();
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn concurrent_reads_do_not_block_while_write_transaction_is_active() {
        let (dir, db_path) = temp_db_path("concurrent_rw");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let pool = Arc::new(SqliteStorePool::new(&db_path, key_store));

        pool.write(|store| {
            let mut sm = StoredMessage::from(&ChatMessage {
                id: "m1".into(),
                sender: "Alice".into(),
                text: "committed-before-write".into(),
                ts: 1000,
                ..Default::default()
            });
            sm.thread_id = "thread-1".into();
            store.upsert_message(&sm)?;
            Ok(())
        })
        .unwrap();

        let (tx_started, rx_started) = mpsc::channel();
        let (tx_release, rx_release) = mpsc::channel();

        let writer_pool = Arc::clone(&pool);
        let writer_handle = std::thread::spawn(move || {
            writer_pool
                .write(|store| {
                    store.conn.execute_batch("BEGIN IMMEDIATE;")?;
                    store.conn.execute(
                        "INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
                         VALUES (?1, ?2, '', 'Bob', ?3, 'text', ?4, 0, '{}')",
                        rusqlite::params!["m2", "thread-1", "in-flight-uncommitted", 2000_i64],
                    )?;
                    tx_started.send(()).unwrap();
                    rx_release.recv_timeout(Duration::from_secs(15)).unwrap();
                    store.conn.execute_batch("COMMIT;")?;
                    Ok(())
                })
                .unwrap();
        });

        rx_started.recv_timeout(Duration::from_secs(5)).unwrap();

        // Read must complete immediately without waiting for the active write transaction to commit.
        let (tx_read_done, rx_read_done) = mpsc::channel();
        let reader_pool = Arc::clone(&pool);
        let reader_handle = std::thread::spawn(move || {
            let msgs = reader_pool
                .read(|store| store.messages_for("thread-1", 10))
                .unwrap();
            tx_read_done.send(msgs).unwrap();
        });

        let snapshot_while_writing = rx_read_done
            .recv_timeout(Duration::from_secs(5))
            .expect("read-only pool stalled waiting on active write transaction");
        assert_eq!(snapshot_while_writing.len(), 1);
        assert_eq!(snapshot_while_writing[0].msg_id, "m1");
        reader_handle.join().unwrap();

        tx_release.send(()).unwrap();
        writer_handle.join().unwrap();

        let after_commit = pool
            .read(|store| store.messages_for("thread-1", 10))
            .unwrap();
        assert_eq!(after_commit.len(), 2);

        pool.invalidate();
        drop(std::fs::remove_dir_all(&dir));
    }
}
