mod cache;
mod messages;
mod pin;
mod state;
mod sync;
mod threads;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use alolite_common::data_dir::AppPaths;
use alolite_common::keyring_store::MasterKeyStore;
use alolite_protocol::messaging::{RecallPolicy, Thread};
use alolite_storage::{db_path_for_account, MessageStore, SqliteStorePool};
use cache::CacheWriteTracker;

fn log_store_err<T, E: std::fmt::Display>(op: &str, res: Result<T, E>) {
    if let Err(err) = res {
        alolite_common::logger::log_error("core::store", &format!("{op}: {err}"));
    }
}

#[derive(Debug)]
struct StoreLocation {
    paths: AppPaths,
    explicit_path: Option<String>,
    active_uin: String,
    epoch: u64,
    delete_seq: u64,
    deleted_aliases: Vec<(u64, String)>,
    deleted_messages: Vec<(u64, String, String, i64)>,
}

#[derive(Debug)]
pub enum StoreError {
    StaleEpoch,
    Storage(anyhow::Error),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleEpoch => f.write_str("store epoch changed before persistence completed"),
            Self::Storage(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::StaleEpoch => None,
            Self::Storage(e) => Some(e.as_ref()),
        }
    }
}

impl From<anyhow::Error> for StoreError {
    fn from(err: anyhow::Error) -> Self {
        Self::Storage(err)
    }
}

/// Runs blocking SQLite work on `spawn_blocking` (`INV-3`) and rejects writes whose epoch went stale across account switches or wipes.
#[derive(Clone)]
pub struct StoreHandle {
    inner: Arc<StdMutex<StoreLocation>>,
    key_store: MasterKeyStore,
    // Serializes multi-step SQLite + threads_cache/filesystem mutations inside `spawn_blocking`
    // and guards the epoch-scoped threads_cache write-elision tracker without adding a new lock.
    // Global lock order: write_lock -> inner -> pools -> SqliteStorePool::{readers, writer} -> CACHE_LOCK.
    write_lock: Arc<StdMutex<CacheWriteTracker>>,
    pools: Arc<StdMutex<HashMap<PathBuf, Arc<SqliteStorePool>>>>,
    preserve_recalled: Arc<AtomicBool>,
}

fn hydrate_with_repairs(
    pool: &SqliteStorePool,
    threads: &mut Vec<Thread>,
    limit: usize,
) -> anyhow::Result<usize> {
    let (loaded, repairs) = pool.read(|store| store.hydrate_threads_readonly(threads, limit))?;
    if !repairs.is_empty() {
        log_store_err(
            "apply_hydrate_repairs",
            pool.write(|store| {
                store.apply_hydrate_repairs(&repairs);
                Ok(())
            }),
        );
    }
    Ok(loaded)
}

pub(super) fn remove_db_and_sidecars(db_path: &Path) {
    let mut wal = db_path.as_os_str().to_os_string();
    wal.push("-wal");
    let mut shm = db_path.as_os_str().to_os_string();
    shm.push("-shm");
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of SQLite db and sidecar files"
    )]
    {
        let _ = std::fs::remove_file(db_path);
        let _ = std::fs::remove_file(wal);
        let _ = std::fs::remove_file(shm);
    }
}

impl StoreHandle {
    pub(super) const PRELOAD_MSGS: usize = MessageStore::PRELOAD_MSGS;

    pub fn new(
        paths: AppPaths,
        explicit_path: Option<String>,
        active_uin: impl Into<String>,
    ) -> Self {
        Self::with_key_store(paths, explicit_path, active_uin, MasterKeyStore::default())
    }

    pub fn with_key_store(
        paths: AppPaths,
        explicit_path: Option<String>,
        active_uin: impl Into<String>,
        key_store: MasterKeyStore,
    ) -> Self {
        Self {
            inner: Arc::new(StdMutex::new(StoreLocation {
                paths,
                explicit_path,
                active_uin: active_uin.into(),
                epoch: 0,
                delete_seq: 0,
                deleted_aliases: Vec::new(),
                deleted_messages: Vec::new(),
            })),
            key_store,
            write_lock: Arc::new(StdMutex::new(CacheWriteTracker::default())),
            pools: Arc::new(StdMutex::new(HashMap::new())),
            preserve_recalled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Drops idle SQLite reader connections and runs `PRAGMA shrink_memory` on active pools.
    pub fn shrink_memory(&self) {
        let pools: Vec<Arc<SqliteStorePool>> = self
            .pools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for pool in pools {
            pool.shrink_memory();
        }
    }

    pub fn set_preserve_recalled(&self, preserve: bool) {
        self.preserve_recalled.store(preserve, Ordering::Relaxed);
    }

    pub fn recall_policy(&self) -> RecallPolicy {
        RecallPolicy::from_preserve(self.preserve_recalled.load(Ordering::Relaxed))
    }

    fn pool_for(&self, db_path: &Path) -> Arc<SqliteStorePool> {
        let mut guard = self
            .pools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .entry(db_path.to_path_buf())
            .or_insert_with(|| Arc::new(SqliteStorePool::new(db_path, self.key_store.clone())))
            .clone()
    }

    fn detach_all_pools(&self) -> Vec<Arc<SqliteStorePool>> {
        let mut guard = self
            .pools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.drain().map(|(_, p)| p).collect()
    }

    fn detach_pool(&self, db_path: &Path) -> Option<Arc<SqliteStorePool>> {
        let mut guard = self
            .pools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remove(db_path)
    }

    /// Detaches all pools and drains/invalidates them off async worker threads (`INV-3`).
    fn invalidate_pools_detached(&self) {
        let detached = self.detach_all_pools();
        if detached.is_empty() {
            return;
        }
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn_blocking(move || {
                for pool in detached {
                    pool.invalidate();
                }
            });
        } else {
            for pool in detached {
                pool.invalidate();
            }
        }
    }

    /// Synchronously drains and invalidates the pool for `uin` under `write_lock` (call on blocking thread or sync API).
    pub(super) fn invalidate_pool_for_uin_blocking(&self, uin: &str) {
        let _write_guard = self
            .write_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let db_path = self.db_path_for_uin(uin);
        if let Some(pool) = self.detach_pool(&db_path) {
            pool.invalidate();
        }
    }

    /// Drains readers, checkpoints WAL, and closes all cached SQLite pools during graceful shutdown.
    pub(super) async fn shutdown(&self) {
        let handle = self.clone();
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort SQLite pool drain and WAL checkpoint on shutdown"
        )]
        let _ = tokio::task::spawn_blocking(move || {
            let _write_guard = handle
                .write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for pool in handle.detach_all_pools() {
                pool.invalidate();
            }
        })
        .await;
    }

    pub async fn migrate_all_history_dbs(&self) -> anyhow::Result<usize> {
        let key_store = self.key_store.clone();
        if self.is_in_memory() {
            return Ok(0);
        }
        let paths = self.lock_inner().paths.clone();
        let handle = self.clone();
        tokio::task::spawn_blocking(move || {
            let _write_guard = handle
                .write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for pool in handle.detach_all_pools() {
                pool.invalidate();
            }
            let migrated = MessageStore::migrate_all_history_dbs_with_keyring(&paths, &key_store)?;
            for pool in handle.detach_all_pools() {
                pool.invalidate();
            }
            Ok(migrated)
        })
        .await?
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, StoreLocation> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn db_path_for_uin(&self, uin: &str) -> PathBuf {
        let g = self.lock_inner();
        if let Some(p) = &g.explicit_path {
            PathBuf::from(p)
        } else {
            db_path_for_account(&g.paths, uin).unwrap_or_else(|err| {
                alolite_common::logger::log_error(
                    "core::store",
                    &format!("db_path_for_uin: {err}"),
                );
                PathBuf::new()
            })
        }
    }

    pub fn active_db_path(&self) -> PathBuf {
        let g = self.lock_inner();
        if let Some(p) = &g.explicit_path {
            PathBuf::from(p)
        } else {
            db_path_for_account(&g.paths, &g.active_uin).unwrap_or_else(|err| {
                alolite_common::logger::log_error("core::store", &format!("active_db_path: {err}"));
                PathBuf::new()
            })
        }
    }

    pub(super) fn snapshot_location(&self) -> (AppPaths, String, PathBuf, u64) {
        let g = self.lock_inner();
        let path = if let Some(p) = &g.explicit_path {
            PathBuf::from(p)
        } else {
            db_path_for_account(&g.paths, &g.active_uin).unwrap_or_else(|err| {
                alolite_common::logger::log_error(
                    "core::store",
                    &format!("snapshot_location: {err}"),
                );
                PathBuf::new()
            })
        };
        (g.paths.clone(), g.active_uin.clone(), path, g.epoch)
    }

    fn paths_and_uin(&self) -> (AppPaths, String) {
        let g = self.lock_inner();
        (g.paths.clone(), g.active_uin.clone())
    }

    pub fn snapshot_epoch(&self) -> (PathBuf, u64) {
        let (_, _, path, epoch) = self.snapshot_location();
        (path, epoch)
    }

    pub fn current_epoch(&self) -> u64 {
        self.lock_inner().epoch
    }

    pub fn active_uin(&self) -> String {
        self.lock_inner().active_uin.clone()
    }

    pub fn matches_account_epoch(&self, uin: &str, expected_epoch: u64) -> bool {
        let g = self.lock_inner();
        g.epoch == expected_epoch && g.active_uin == uin
    }

    fn is_in_memory(&self) -> bool {
        self.lock_inner().explicit_path.as_deref() == Some(":memory:")
    }

    pub fn delete_seq(&self) -> u64 {
        self.lock_inner().delete_seq
    }

    pub fn deleted_aliases_since(&self, since_seq: u64) -> Vec<String> {
        let g = self.lock_inner();
        g.deleted_aliases
            .iter()
            .filter(|(seq, _)| *seq > since_seq)
            .map(|(_, alias)| alias.clone())
            .collect()
    }

    pub fn deleted_messages_since(&self, since_seq: u64) -> Vec<(String, String, i64)> {
        let g = self.lock_inner();
        g.deleted_messages
            .iter()
            .filter(|(seq, _, _, _)| *seq > since_seq)
            .map(|(_, alias, msg_id, ts)| (alias.clone(), msg_id.clone(), *ts))
            .collect()
    }

    pub fn switch_account(&self, new_uin: impl Into<String>) -> u64 {
        let epoch = {
            let mut g = self.lock_inner();
            g.active_uin = new_uin.into();
            g.epoch = g.epoch.wrapping_add(1);
            g.deleted_aliases.clear();
            g.deleted_messages.clear();
            g.epoch
        };
        self.invalidate_pools_detached();
        epoch
    }

    /// Atomically transitions `(active_uin, epoch)` when it matches `(expected_uin, expected_epoch)`.
    pub fn try_switch_account_if_epoch(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        new_uin: impl Into<String>,
    ) -> Option<u64> {
        let new_epoch = {
            let mut g = self.lock_inner();
            if g.epoch != expected_epoch || g.active_uin != expected_uin {
                return None;
            }
            g.active_uin = new_uin.into();
            g.epoch = g.epoch.wrapping_add(1);
            g.deleted_aliases.clear();
            g.deleted_messages.clear();
            g.epoch
        };
        self.invalidate_pools_detached();
        Some(new_epoch)
    }

    pub fn bump_epoch(&self) -> u64 {
        let epoch = {
            let mut g = self.lock_inner();
            g.epoch = g.epoch.wrapping_add(1);
            g.deleted_aliases.clear();
            g.deleted_messages.clear();
            g.epoch
        };
        self.invalidate_pools_detached();
        epoch
    }

    async fn run_epoch_guarded<R, F>(
        &self,
        uin: &str,
        expected_epoch: u64,
        op: F,
    ) -> Result<R, StoreError>
    where
        R: Send + 'static,
        F: FnOnce(
                AppPaths,
                PathBuf,
                Arc<SqliteStorePool>,
                &mut CacheWriteTracker,
            ) -> Result<R, StoreError>
            + Send
            + 'static,
    {
        if !self.matches_account_epoch(uin, expected_epoch) {
            return Err(StoreError::StaleEpoch);
        }
        let (paths, _) = self.paths_and_uin();
        let uin_owned = uin.to_string();
        let handle = self.clone();
        tokio::task::spawn_blocking(move || {
            if !handle.matches_account_epoch(&uin_owned, expected_epoch) {
                return Err(StoreError::StaleEpoch);
            }
            let mut tracker = handle
                .write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !handle.matches_account_epoch(&uin_owned, expected_epoch) {
                return Err(StoreError::StaleEpoch);
            }
            let db_path = handle.db_path_for_uin(&uin_owned);
            let pool = handle.pool_for(&db_path);
            op(paths, db_path, pool, &mut tracker)
        })
        .await
        .map_err(|e| StoreError::Storage(anyhow::anyhow!("spawn_blocking join failed: {e}")))?
    }
}
