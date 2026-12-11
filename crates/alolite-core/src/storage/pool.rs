use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

use anyhow::Result;

use crate::common::keyring_store::MasterKeyStore;
use crate::storage::{is_in_memory_path, MessageStore};

const MAX_READ_CONNECTIONS: usize = 4;

struct ReadPoolState {
    idle: Vec<MessageStore>,
    active: usize,
    generation: u64,
    draining: bool,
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
        let is_memory = is_in_memory_path(&path);
        Self {
            path,
            key_store,
            is_memory,
            initialized: AtomicBool::new(false),
            writer: Mutex::new(None),
            readers: Mutex::new(ReadPoolState {
                idle: Vec::with_capacity(MAX_READ_CONNECTIONS),
                active: 0,
                generation: 0,
                draining: false,
            }),
            read_cv: Condvar::new(),
        }
    }

    /// Runs a write (or read-modify-write) closure on the dedicated write connection.
    /// Discards the cached connection if the closure errors, panics, or leaves an open transaction.
    pub fn write<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&mut MessageStore) -> Result<T>,
    {
        let mut guard = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut store = match guard.take() {
            Some(s) => s,
            None => {
                let s = MessageStore::open_with_keyring(&self.path, &self.key_store)?;
                self.initialized.store(true, Ordering::Release);
                s
            }
        };

        let res = f(&mut store);
        if res.is_ok() && store.is_autocommit() {
            *guard = Some(store);
        }
        res
    }

    /// Runs a read-only closure on a pooled read-only connection without waiting on `writer`.
    pub fn read<T, F>(&self, f: F) -> Result<T>
    where
        F: FnOnce(&MessageStore) -> Result<T>,
    {
        if self.is_memory {
            return self.write(|store| f(store));
        }

        self.ensure_initialized()?;

        let mut pooled = self.acquire_reader()?;
        let store = pooled.store()?;
        let res = f(store);
        if res.is_ok() && store.is_autocommit() {
            pooled.keep();
        }
        res
    }

    /// Drains active readers, checkpoints WAL, and drops all cached connections.
    /// Safe to call before deleting, wiping, or replacing the underlying database file on Windows.
    pub fn invalidate(&self) {
        // 1. Block new readers, bump generation so in-flight guards discard on drop, and wait for active == 0.
        {
            let mut r = self
                .readers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            r.draining = true;
            r.generation = r.generation.wrapping_add(1);
            r.idle.clear();
            while r.active > 0 {
                r = self
                    .read_cv
                    .wait(r)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }

        // 2. With zero readers open, checkpoint and close the writer last, clearing `initialized` under lock.
        {
            let mut w = self
                .writer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(store) = w.take() {
                store.checkpoint_truncate_best_effort();
            }
            self.initialized.store(false, Ordering::Release);
        }

        // 3. Re-open reader admission for future operations.
        {
            let mut r = self
                .readers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            r.draining = false;
            self.read_cv.notify_all();
        }
    }

    fn ensure_initialized(&self) -> Result<()> {
        if self.initialized.load(Ordering::Acquire) {
            return Ok(());
        }
        self.write(|_store| Ok(()))
    }

    fn acquire_reader(&self) -> Result<ReaderGuard<'_>> {
        let (existing, generation) = {
            let mut state = self
                .readers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while state.draining || state.active >= MAX_READ_CONNECTIONS {
                state = self
                    .read_cv
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            state.active += 1;
            (state.idle.pop(), state.generation)
        };

        // Construct RAII guard before opening so any error or panic decrements `active` and notifies waiters.
        let mut guard = ReaderGuard {
            pool: self,
            store: existing,
            generation,
            keep: false,
        };
        if guard.store.is_none() {
            let store = MessageStore::open_with_keyring_readonly(&self.path, &self.key_store)?;
            guard.store = Some(store);
        }
        Ok(guard)
    }

    /// Releases idle reader connections and asks the writer connection to shed its SQLite page
    /// cache (`PRAGMA shrink_memory`) without blocking if a write is currently in progress.
    pub fn shrink_memory(&self) {
        if let Ok(mut r) = self.readers.try_lock() {
            r.idle.clear();
        }
        if let Ok(w) = self.writer.try_lock() {
            if let Some(store) = w.as_ref() {
                store.shrink_memory_best_effort();
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

struct ReaderGuard<'a> {
    pool: &'a SqliteStorePool,
    store: Option<MessageStore>,
    generation: u64,
    keep: bool,
}

impl ReaderGuard<'_> {
    fn store(&self) -> Result<&MessageStore> {
        self.store
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("reader connection missing from guard"))
    }

    fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        let mut state = self
            .pool
            .readers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.keep {
            if let Some(store) = self.store.take() {
                if self.generation == state.generation
                    && !state.draining
                    && state.idle.len() < MAX_READ_CONNECTIONS
                {
                    state.idle.push(store);
                }
            }
        } else {
            drop(self.store.take());
        }
        state.active = state.active.saturating_sub(1);
        self.pool.read_cv.notify_all();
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
    use crate::common::keyring_store::InMemoryKeyringBackend;
    use crate::storage::{StoredMessage, StoredThread};
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn temp_db_path(name: &str) -> (PathBuf, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("alolite_pool_test_{name}_{nonce}"));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("history.db");
        (dir, db)
    }

    fn sample_thread(id: &str, name: &str, ts: i64) -> StoredThread {
        StoredThread {
            thread_id: id.into(),
            name: name.into(),
            is_group: false,
            last_ts: ts,
        }
    }

    fn test_key_store() -> MasterKeyStore {
        MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()))
    }

    #[test]
    fn pragmas_are_configured_on_write_and_readonly_connections() {
        let (dir, db_path) = temp_db_path("pragmas");
        let pool = SqliteStorePool::new(&db_path, test_key_store());

        pool.write(|store| {
            let jm: String = store
                .conn
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            let sync_mode: i64 = store
                .conn
                .query_row("PRAGMA synchronous", [], |r| r.get(0))?;
            let busy: i64 = store
                .conn
                .query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
            let fk: i64 = store
                .conn
                .query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
            let cache: i64 = store
                .conn
                .query_row("PRAGMA cache_size", [], |r| r.get(0))?;
            let temp_store: i64 = store
                .conn
                .query_row("PRAGMA temp_store", [], |r| r.get(0))?;
            let query_only: i64 = store
                .conn
                .query_row("PRAGMA query_only", [], |r| r.get(0))?;

            assert_eq!(jm.to_ascii_lowercase(), "wal");
            assert_eq!(sync_mode, 1); // NORMAL
            assert_eq!(busy, 5000);
            assert_eq!(fk, 1);
            assert_eq!(cache, -16000);
            assert_eq!(temp_store, 2); // MEMORY
            assert_eq!(query_only, 0);
            Ok(())
        })
        .unwrap();

        pool.read(|store| {
            let query_only: i64 = store
                .conn
                .query_row("PRAGMA query_only", [], |r| r.get(0))?;
            let busy: i64 = store
                .conn
                .query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
            let cache: i64 = store
                .conn
                .query_row("PRAGMA cache_size", [], |r| r.get(0))?;
            let temp_store: i64 = store
                .conn
                .query_row("PRAGMA temp_store", [], |r| r.get(0))?;

            assert_eq!(query_only, 1);
            assert_eq!(busy, 5000);
            assert_eq!(cache, -4000);
            assert_eq!(temp_store, 2);
            Ok(())
        })
        .unwrap();

        pool.invalidate();
        drop(std::fs::remove_dir_all(dir));
    }

    #[test]
    fn concurrent_reads_do_not_block_while_write_transaction_is_active() {
        let (dir, db_path) = temp_db_path("concurrent_rw");
        let pool = Arc::new(SqliteStorePool::new(&db_path, test_key_store()));

        pool.write(|store| {
            store.upsert_thread(&sample_thread("t1", "Alice", 1_000))?;
            let msg = StoredMessage {
                msg_id: "m1".into(),
                thread_id: "t1".into(),
                sender_name: "Alice".into(),
                sender_id: "u1".into(),
                text: "hello".into(),
                ts: 1_000,
                is_outgoing: false,
                msg_type: "text".into(),
                raw_json: "{}".into(),
                is_recalled: false,
            };
            store.upsert_message(&msg)?;
            Ok(())
        })
        .unwrap();

        let (tx_in_write, rx_in_write) = mpsc::channel::<()>();
        let (tx_release_write, rx_release_write) = mpsc::channel::<()>();

        let writer_pool = Arc::clone(&pool);
        let writer_thread = std::thread::spawn(move || {
            writer_pool
                .write(|store| {
                    store.conn.execute_batch("BEGIN IMMEDIATE;")?;
                    store.upsert_thread(&sample_thread("t2", "Bob", 2_000))?;
                    tx_in_write.send(()).unwrap();
                    rx_release_write
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap();
                    store.conn.execute_batch("COMMIT;")?;
                    Ok(())
                })
                .unwrap();
        });

        rx_in_write.recv_timeout(Duration::from_secs(5)).unwrap();

        let threads = pool.read(|store| store.all_threads()).unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].thread_id, "t1");

        tx_release_write.send(()).unwrap();
        writer_thread.join().unwrap();

        let threads_after = pool.read(|store| store.all_threads()).unwrap();
        assert_eq!(threads_after.len(), 2);

        pool.invalidate();
        drop(std::fs::remove_dir_all(dir));
    }

    #[test]
    fn in_memory_pool_shares_state_across_write_and_read() {
        let pool = SqliteStorePool::new(":memory:", test_key_store());
        pool.write(|store| {
            store.upsert_thread(&sample_thread("mem1", "InMem", 1_000))?;
            Ok(())
        })
        .unwrap();

        let threads = pool.read(|store| store.all_threads()).unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].thread_id, "mem1");
    }

    #[test]
    fn invalidate_drains_in_flight_readers_and_discards_stale_connections() {
        let (dir, db_path) = temp_db_path("invalidate_drain");
        let pool = Arc::new(SqliteStorePool::new(&db_path, test_key_store()));
        pool.write(|store| {
            store.upsert_thread(&sample_thread("t1", "Alice", 1_000))?;
            Ok(())
        })
        .unwrap();

        let (tx_started, rx_started) = mpsc::channel::<()>();
        let (tx_finish_read, rx_finish_read) = mpsc::channel::<()>();

        let reader_pool = Arc::clone(&pool);
        let reader_handle = std::thread::spawn(move || {
            reader_pool
                .read(|store| {
                    tx_started.send(()).unwrap();
                    rx_finish_read.recv_timeout(Duration::from_secs(5)).unwrap();
                    store.all_threads()
                })
                .unwrap()
        });

        rx_started.recv_timeout(Duration::from_secs(5)).unwrap();

        let inv_pool = Arc::clone(&pool);
        let (tx_inv_done, rx_inv_done) = mpsc::channel::<()>();
        let inv_handle = std::thread::spawn(move || {
            inv_pool.invalidate();
            tx_inv_done.send(()).unwrap();
        });

        // invalidate() must block while the reader is still active.
        assert!(rx_inv_done.recv_timeout(Duration::from_millis(80)).is_err());

        tx_finish_read.send(()).unwrap();
        let _ = reader_handle.join().unwrap();
        rx_inv_done.recv_timeout(Duration::from_secs(5)).unwrap();
        inv_handle.join().unwrap();

        // Stale reader must NOT have been returned to idle.
        let r = pool.readers.lock().unwrap();
        assert!(r.idle.is_empty());
        assert_eq!(r.active, 0);
        drop(r);

        drop(std::fs::remove_dir_all(dir));
    }

    #[test]
    fn panic_in_read_or_write_does_not_leak_slots_or_poison_transactions() {
        let (dir, db_path) = temp_db_path("panic_safety");
        let pool = SqliteStorePool::new(&db_path, test_key_store());
        pool.write(|store| {
            store.upsert_thread(&sample_thread("t1", "Alice", 1_000))?;
            Ok(())
        })
        .unwrap();

        // Panic inside write after BEGIN IMMEDIATE must discard the dirty connection.
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drop(pool.write::<(), _>(|store| {
                store.conn.execute_batch("BEGIN IMMEDIATE;")?;
                panic!("boom inside write");
            }));
        }));
        assert!(res.is_err());

        // Subsequent write succeeds cleanly with a fresh connection.
        pool.write(|store| {
            store.upsert_thread(&sample_thread("t2", "Bob", 2_000))?;
            Ok(())
        })
        .unwrap();

        // Repeated panics inside read must never leak reader slots (more than MAX_READ_CONNECTIONS).
        for _ in 0..(MAX_READ_CONNECTIONS + 2) {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                drop(pool.read::<(), _>(|_store| {
                    panic!("boom inside read");
                }));
            }));
            assert!(res.is_err());
        }

        let threads = pool.read(|store| store.all_threads()).unwrap();
        assert_eq!(threads.len(), 2);

        pool.invalidate();
        drop(std::fs::remove_dir_all(dir));
    }
}
