use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use crate::common::data_dir::AppPaths;
use crate::common::keyring_store::MasterKeyStore;
use crate::protocol::messaging::polling::PollState;
use crate::protocol::messaging::unread::UnreadState;
use crate::protocol::messaging::{ChatMessage, Thread};
use crate::protocol::socket::WsQueueState;
use crate::protocol::sync::ParsedProtoPartition;
use crate::storage::{
    commit_mobile_backup_in_store, commit_phone_sync_in_store, commit_sync_v2_messages_in_store,
    db_path_for_account, import_history_from_path_with_keyring as storage_import_history,
    load_threads_cache, persist_resolved_thread_names_in_store,
    persist_threads as storage_persist_threads, persist_threads_with_poll_state,
    persist_threads_with_ws_state, save_threads_cache, thread_cache::merge_threads_into_cache,
    thread_cache::remove_cached_message, thread_cache::remove_cached_thread,
    thread_cache::update_cached_thread_presentation, thread_cache::update_cached_thread_unread,
    ConvArchive, ImportReport, MessageCursor, MessagePage, MessageStore, SqliteStorePool,
    StoredMessage,
};

fn log_store_err<T, E: std::fmt::Display>(op: &str, res: Result<T, E>) {
    if let Err(err) = res {
        crate::logger::log_error("core::store", &format!("{op}: {err}"));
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
    // Serializes multi-step SQLite + threads_cache/filesystem mutations inside `spawn_blocking`.
    // Global lock order: write_lock -> inner -> pools -> SqliteStorePool::{readers, writer} -> CACHE_LOCK.
    write_lock: Arc<StdMutex<()>>,
    pools: Arc<StdMutex<HashMap<PathBuf, Arc<SqliteStorePool>>>>,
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

fn remove_db_and_sidecars(db_path: &Path) {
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
            write_lock: Arc::new(StdMutex::new(())),
            pools: Arc::new(StdMutex::new(HashMap::new())),
        }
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
            db_path_for_account(&g.paths, uin)
        }
    }

    pub fn active_db_path(&self) -> PathBuf {
        let g = self.lock_inner();
        if let Some(p) = &g.explicit_path {
            PathBuf::from(p)
        } else {
            db_path_for_account(&g.paths, &g.active_uin)
        }
    }

    pub(super) fn snapshot_location(&self) -> (AppPaths, String, PathBuf, u64) {
        let g = self.lock_inner();
        let path = if let Some(p) = &g.explicit_path {
            PathBuf::from(p)
        } else {
            db_path_for_account(&g.paths, &g.active_uin)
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

    pub async fn thread_count_for(&self, uin: &str) -> usize {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        tokio::task::spawn_blocking(move || {
            pool.read(|st| st.all_threads())
                .map(|v| v.len())
                .unwrap_or(0)
        })
        .await
        .unwrap_or(0)
    }

    pub async fn load_cached_threads(&self) -> Vec<Thread> {
        let (paths, uin) = self.paths_and_uin();
        tokio::task::spawn_blocking(move || load_threads_cache(&paths, &uin))
            .await
            .unwrap_or_default()
    }

    pub async fn load_cached_threads_for(&self, uin: &str) -> Vec<Thread> {
        let (paths, _) = self.paths_and_uin();
        let uin_owned = uin.to_string();
        tokio::task::spawn_blocking(move || load_threads_cache(&paths, &uin_owned))
            .await
            .unwrap_or_default()
    }

    pub async fn list_threads(&self, preload_msgs: usize) -> Vec<Thread> {
        let (paths, uin, db_path, _) = self.snapshot_location();
        let pool = self.pool_for(&db_path);
        tokio::task::spawn_blocking(move || {
            let mut threads = load_threads_cache(&paths, &uin);
            if let Err(err) = hydrate_with_repairs(&pool, &mut threads, preload_msgs) {
                crate::logger::log_error("core::store", &format!("hydrate_threads: {err}"));
            }
            threads
        })
        .await
        .unwrap_or_default()
    }

    pub async fn hydrate_account_threads(
        &self,
        uin: &str,
        preload_msgs: usize,
    ) -> (Vec<Thread>, Option<PollState>) {
        let (paths, _) = self.paths_and_uin();
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        let uin_owned = uin.to_string();
        tokio::task::spawn_blocking(move || {
            let mut threads = load_threads_cache(&paths, &uin_owned);
            log_store_err(
                "hydrate_threads",
                hydrate_with_repairs(&pool, &mut threads, preload_msgs),
            );
            let ps = pool.read(|store| store.load_poll_state()).ok().flatten();
            (threads, ps)
        })
        .await
        .unwrap_or_default()
    }

    pub async fn persist_threads(&self, threads_snapshot: Vec<Thread>) {
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, pool| {
                log_store_err(
                    "persist_threads",
                    pool.write(|store| storage_persist_threads(store, &threads_snapshot)),
                );
                if !in_memory {
                    save_threads_cache(&paths, &uin_owned, &threads_snapshot);
                }
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error("core::store", &format!("persist_threads join: {err}"));
        }
    }

    pub async fn mark_thread_unread(&self, thread_id: &str, unread: bool) {
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, pool| {
                log_store_err(
                    "mark_thread_unread",
                    pool.write(|store| store.set_thread_marked_unread(&tid, unread)),
                );
                if !in_memory {
                    update_cached_thread_unread(&paths, &uin_owned, &tid, None, Some(unread));
                }
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error("core::store", &format!("mark_thread_unread join: {err}"));
        }
    }

    pub async fn set_thread_pinned(&self, thread_id: &str, is_group: bool, pinned: bool) {
        let (_, uin, _, epoch) = self.snapshot_location();
        self.set_thread_pinned_for(&uin, epoch, thread_id, is_group, pinned)
            .await;
    }

    pub async fn set_thread_pinned_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        thread_id: &str,
        is_group: bool,
        pinned: bool,
    ) {
        if self.is_in_memory() {
            return;
        }
        let uin = expected_uin.to_string();
        let tid = thread_id.to_string();
        let res = self
            .run_epoch_guarded(
                expected_uin,
                expected_epoch,
                move |paths, _db_path, _pool| {
                    update_cached_thread_presentation(
                        &paths,
                        &uin,
                        &tid,
                        is_group,
                        Some(pinned),
                        None,
                        None,
                    );
                    Ok(())
                },
            )
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error("core::store", &format!("set_thread_pinned join: {err}"));
        }
    }

    pub async fn set_thread_muted(
        &self,
        thread_id: &str,
        is_group: bool,
        muted: bool,
        muted_until: Option<i64>,
    ) {
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, pool| {
                log_store_err(
                    "set_thread_muted",
                    pool.write(|store| store.set_thread_muted(&tid, is_group, muted, muted_until)),
                );
                if !in_memory {
                    update_cached_thread_presentation(
                        &paths,
                        &uin_owned,
                        &tid,
                        is_group,
                        None,
                        Some((muted, muted_until)),
                        None,
                    );
                }
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error("core::store", &format!("set_thread_muted join: {err}"));
        }
    }

    pub async fn set_thread_hidden(&self, thread_id: &str, is_group: bool, hidden: bool) {
        if self.is_in_memory() {
            return;
        }
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let tid = thread_id.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, _pool| {
                update_cached_thread_presentation(
                    &paths,
                    &uin_owned,
                    &tid,
                    is_group,
                    None,
                    None,
                    Some(hidden),
                );
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error("core::store", &format!("set_thread_hidden join: {err}"));
        }
    }

    pub async fn load_thread_unreads_for(&self, uin: &str) -> HashMap<String, UnreadState> {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        tokio::task::spawn_blocking(move || {
            pool.read(|st| st.load_thread_unreads()).unwrap_or_default()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn persist_poll_batch_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads_persist: Vec<Thread>,
        ps_snap: PollState,
    ) -> Result<(), StoreError> {
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            log_store_err(
                "persist_poll_batch",
                pool.write(|store| {
                    persist_threads_with_poll_state(store, &threads_persist, Some(&ps_snap))
                }),
            );
            if !in_memory {
                merge_threads_into_cache(&paths, &uin_owned, &threads_persist);
            }
            Ok(())
        })
        .await
    }

    async fn run_epoch_guarded<R, F>(
        &self,
        uin: &str,
        expected_epoch: u64,
        op: F,
    ) -> Result<R, StoreError>
    where
        R: Send + 'static,
        F: FnOnce(AppPaths, PathBuf, Arc<SqliteStorePool>) -> Result<R, StoreError>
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
            let _write_guard = handle
                .write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !handle.matches_account_epoch(&uin_owned, expected_epoch) {
                return Err(StoreError::StaleEpoch);
            }
            let db_path = handle.db_path_for_uin(&uin_owned);
            let pool = handle.pool_for(&db_path);
            op(paths, db_path, pool)
        })
        .await
        .map_err(|e| StoreError::Storage(anyhow::anyhow!("spawn_blocking join failed: {e}")))?
    }

    pub(super) async fn persist_alias_updates_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads_persist: Vec<Thread>,
    ) -> Result<(), StoreError> {
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            log_store_err(
                "persist_alias_updates",
                pool.write(|store| storage_persist_threads(store, &threads_persist)),
            );
            if !in_memory {
                merge_threads_into_cache(&paths, &uin_owned, &threads_persist);
            }
            Ok(())
        })
        .await
    }

    pub async fn persist_refresh_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads_persist: Vec<Thread>,
        ps_snap: Option<PollState>,
    ) -> Result<(), StoreError> {
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            if let Err(err) = pool.write(|store| {
                persist_threads_with_poll_state(store, &threads_persist, ps_snap.as_ref())
            }) {
                crate::logger::log_error(
                    "store::persist_refresh",
                    &format!("persist_threads_with_poll_state failed: {err}"),
                );
            }
            if !in_memory {
                save_threads_cache(&paths, &uin_owned, &threads_persist);
            }
            Ok(())
        })
        .await
    }

    pub async fn oldest_message_id_for(
        &self,
        uin: &str,
        thread_id: &str,
    ) -> anyhow::Result<String> {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        let tid = thread_id.to_string();
        Ok(tokio::task::spawn_blocking(move || {
            pool.read(|s| Ok(s.oldest_msg_id(&tid))).ok().flatten()
        })
        .await?
        .unwrap_or_default())
    }

    pub async fn persist_thread_snapshot_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        snapshot: Thread,
    ) -> Result<usize, StoreError> {
        self.run_epoch_guarded(uin, expected_epoch, move |_paths, _db_path, pool| {
            pool.write(|store| storage_persist_threads(store, std::slice::from_ref(&snapshot)))
                .map_err(StoreError::Storage)
        })
        .await
    }

    pub async fn commit_phone_sync_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        snapshot: Vec<Thread>,
    ) -> Result<(usize, Vec<Thread>), StoreError> {
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            pool.write(|store| {
                commit_phone_sync_in_store(store, &paths, &uin_owned, &snapshot, !in_memory)
            })
            .map_err(StoreError::Storage)
        })
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "forwards mobile backup identity maps to storage ingest"
    )]
    pub async fn commit_mobile_backup_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        my_name: String,
        conv_archives: Vec<ConvArchive>,
        fid_map: HashMap<i64, String>,
        gid_map: HashMap<i64, String>,
        raw_uid: Option<i64>,
    ) -> Result<(usize, Vec<Thread>), StoreError> {
        let my_uid = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            pool.write(|store| {
                commit_mobile_backup_in_store(
                    store,
                    &paths,
                    &my_uid,
                    &my_name,
                    conv_archives,
                    &fid_map,
                    &gid_map,
                    raw_uid,
                    !in_memory,
                )
            })
            .map_err(StoreError::Storage)
        })
        .await
    }

    pub async fn commit_sync_v2_messages_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        my_name: String,
        partitions: Vec<ParsedProtoPartition>,
    ) -> Result<usize, StoreError> {
        let my_uid = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            pool.write(|store| {
                commit_sync_v2_messages_in_store(
                    store, &paths, &my_uid, &my_name, partitions, !in_memory,
                )
            })
            .map_err(StoreError::Storage)
        })
        .await
    }

    pub async fn persist_resolved_names_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads: Vec<Thread>,
    ) -> Result<(), StoreError> {
        let in_memory = self.is_in_memory();
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            log_store_err(
                "persist_resolved_thread_names_in_store",
                pool.write(|store| persist_resolved_thread_names_in_store(store, &threads)),
            );
            if !in_memory {
                save_threads_cache(&paths, &uin_owned, &threads);
            }
            Ok(())
        })
        .await
    }

    pub async fn preload_account_history_for(
        &self,
        uin: &str,
        threads: &mut Vec<Thread>,
        limit: usize,
    ) {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        let mut moved = std::mem::take(threads);
        let res = tokio::task::spawn_blocking(move || {
            log_store_err(
                "preload_account_history",
                hydrate_with_repairs(&pool, &mut moved, limit),
            );
            moved
        })
        .await;
        if let Ok(hydrated) = res {
            *threads = hydrated;
        }
    }

    pub async fn load_poll_state_for(&self, uin: &str) -> Option<PollState> {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        tokio::task::spawn_blocking(move || {
            pool.read(|store| store.load_poll_state()).ok().flatten()
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn load_ws_queue_state_for(&self, uin: &str) -> WsQueueState {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        tokio::task::spawn_blocking(move || {
            pool.read(|store| store.load_ws_queue_state())
                .ok()
                .flatten()
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn persist_ws_batch_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads_persist: Vec<Thread>,
        ws_state: Option<WsQueueState>,
    ) -> Result<(), StoreError> {
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
            log_store_err(
                "persist_ws_batch",
                pool.write(|store| {
                    persist_threads_with_ws_state(store, &threads_persist, ws_state.as_ref())
                }),
            );
            if !in_memory && !threads_persist.is_empty() {
                merge_threads_into_cache(&paths, &uin_owned, &threads_persist);
            }
            Ok(())
        })
        .await
    }

    pub async fn load_thread_history_page_for(
        &self,
        uin: &str,
        thread_id: &str,
        is_group: bool,
        cursor: Option<MessageCursor>,
        limit: usize,
    ) -> Option<(Thread, bool, Option<MessageCursor>)> {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        let tid_clone = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            let res = pool.read(|store| {
                store.hydrate_thread_page_readonly(&tid_clone, is_group, cursor.as_ref(), limit)
            });
            match res {
                Ok(page) => Some(page),
                Err(err) => {
                    crate::logger::log_error(
                        "core::store",
                        &format!("load_thread_history_page: {err}"),
                    );
                    None
                }
            }
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn load_group_history_for(
        &self,
        uin: &str,
        group_id: &str,
        is_group: bool,
        limit: usize,
    ) -> Option<Thread> {
        self.load_thread_history_page_for(uin, group_id, is_group, None, limit)
            .await
            .map(|(thread, _, _)| thread)
    }

    pub async fn persist_single_thread_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        t_save: Thread,
    ) -> Result<(), StoreError> {
        self.run_epoch_guarded(uin, expected_epoch, move |_paths, _db_path, pool| {
            log_store_err(
                "persist_single_thread",
                pool.write(|store| storage_persist_threads(store, std::slice::from_ref(&t_save))),
            );
            Ok(())
        })
        .await
    }

    pub async fn messages_page(
        &self,
        thread_id: &str,
        cursor: Option<MessageCursor>,
        limit: usize,
    ) -> anyhow::Result<MessagePage> {
        let db_path = self.active_db_path();
        let pool = self.pool_for(&db_path);
        let tid = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.read(|store| store.messages_page(&tid, cursor.as_ref(), limit))
        })
        .await?
    }

    pub async fn messages_for(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<StoredMessage>> {
        self.messages_page(thread_id, None, limit)
            .await
            .map(|p| p.messages)
    }

    pub async fn search_messages(
        &self,
        query: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<StoredMessage>> {
        let db_path = self.active_db_path();
        let pool = self.pool_for(&db_path);
        let q = query.to_string();
        tokio::task::spawn_blocking(move || pool.read(|store| store.search_messages(&q, limit)))
            .await?
    }

    pub async fn record_reaction(&self, thread_id: &str, msg_id: &str, reaction: &str) {
        let (_, uin, _, epoch) = self.snapshot_location();
        let tid = thread_id.to_string();
        let mid = msg_id.to_string();
        let react_val = reaction.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |_paths, _db_path, pool| {
                log_store_err(
                    "record_reaction",
                    pool.write(|store| {
                        if let Ok(msgs) = store.messages_for(&tid, 200) {
                            for mut m in msgs {
                                if m.msg_id == mid {
                                    let mut raw: serde_json::Value =
                                        serde_json::from_str(&m.raw_json)
                                            .unwrap_or_else(|_| serde_json::json!({}));
                                    raw["reactions"] = serde_json::json!([react_val]);
                                    m.raw_json = raw.to_string();
                                    store.upsert_message(&m)?;
                                    break;
                                }
                            }
                        }
                        Ok(())
                    }),
                );
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error("core::store", &format!("record_reaction join: {err}"));
        }
    }

    pub async fn delete_thread_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        aliases: Vec<String>,
    ) -> Result<(), StoreError> {
        if aliases.is_empty() {
            return Ok(());
        }
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        let aliases_for_seq = aliases.clone();
        let res = self
            .run_epoch_guarded(uin, expected_epoch, move |paths, _db_path, pool| {
                pool.write(|store| store.delete_thread_aliases(&aliases))
                    .map_err(StoreError::Storage)?;
                if !in_memory {
                    remove_cached_thread(&paths, &uin_owned, &aliases);
                }
                Ok(())
            })
            .await;
        if res.is_ok() {
            let mut g = self.lock_inner();
            if g.epoch == expected_epoch && g.active_uin == uin {
                g.delete_seq = g.delete_seq.wrapping_add(1);
                let seq = g.delete_seq;
                for alias in aliases_for_seq {
                    g.deleted_aliases.push((seq, alias));
                }
                if g.deleted_aliases.len() > 256 {
                    let drop_n = g.deleted_aliases.len() - 256;
                    g.deleted_aliases.drain(..drop_n);
                }
            }
        }
        res
    }

    pub async fn delete_message(
        &self,
        aliases: Vec<String>,
        msg_id: &str,
        ts: i64,
    ) -> Result<(), StoreError> {
        if aliases.is_empty() {
            return Ok(());
        }
        let (_, uin, _, expected_epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let aliases_for_seq = aliases.clone();
        let mid = msg_id.to_string();
        let mid_for_seq = mid.clone();
        let res = self
            .run_epoch_guarded(&uin, expected_epoch, move |paths, _db_path, pool| {
                pool.write(|store| store.delete_message_aliases(&aliases, &mid, ts))
                    .map_err(StoreError::Storage)?;
                if !in_memory {
                    remove_cached_message(&paths, &uin_owned, &aliases, &mid, ts);
                }
                Ok(())
            })
            .await;
        if res.is_ok() {
            let mut g = self.lock_inner();
            if g.epoch == expected_epoch && g.active_uin == uin {
                g.delete_seq = g.delete_seq.wrapping_add(1);
                let seq = g.delete_seq;
                for alias in aliases_for_seq {
                    g.deleted_messages
                        .push((seq, alias, mid_for_seq.clone(), ts));
                }
                if g.deleted_messages.len() > 256 {
                    let drop_n = g.deleted_messages.len() - 256;
                    g.deleted_messages.drain(..drop_n);
                }
            }
        }
        res
    }

    pub async fn resolve_group_sender_id(
        &self,
        aliases: Vec<String>,
        msg_id: String,
        sender_name: String,
    ) -> Option<String> {
        if aliases.is_empty() {
            return None;
        }
        let (paths, uin, db_path, expected_epoch) = self.snapshot_location();
        let pool = self.pool_for(&db_path);
        let in_memory = self.is_in_memory();
        let handle = self.clone();
        tokio::task::spawn_blocking(move || {
            if handle.current_epoch() != expected_epoch {
                return None;
            }
            let is_numeric_uid = |s: &str| {
                let t = s.trim();
                !t.is_empty() && t != "0" && t.chars().all(|c| c.is_ascii_digit())
            };
            if let Ok(Some(uid)) = pool.read(|store| {
                for alias in &aliases {
                    if let Ok(msgs) = store.messages_for(alias, 200) {
                        if let Some(uid) = msgs
                            .iter()
                            .find(|m| !msg_id.is_empty() && m.msg_id == msg_id)
                            .map(|m| m.sender_id.trim().to_string())
                            .filter(|s| is_numeric_uid(s))
                        {
                            return Ok(Some(uid));
                        }
                    }
                }
                Ok(None)
            }) {
                return Some(uid);
            }
            if !in_memory {
                let threads = load_threads_cache(&paths, &uin);
                for t in threads
                    .iter()
                    .filter(|t| aliases.iter().any(|a| a == &t.id))
                {
                    if let Some(uid) = t
                        .messages
                        .iter()
                        .find(|m| !msg_id.is_empty() && m.id == msg_id)
                        .and_then(|m| m.sender_id.as_deref())
                        .map(str::trim)
                        .filter(|s| is_numeric_uid(s))
                    {
                        return Some(uid.to_string());
                    }
                    let target_name = sender_name.trim();
                    if !target_name.is_empty() {
                        let matches: Vec<&str> = t
                            .presentation
                            .members
                            .iter()
                            .filter(|m| m.name.trim() == target_name && is_numeric_uid(&m.id))
                            .map(|m| m.id.trim())
                            .collect();
                        if matches.len() == 1 {
                            return Some(matches[0].to_string());
                        }
                    }
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn mark_thread_seen(&self, thread_id: &str, last_msg_id: &str) {
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let mid = last_msg_id.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, pool| {
                log_store_err(
                    "mark_thread_seen",
                    pool.write(|store| store.mark_thread_seen(&tid, &mid)),
                );
                if !in_memory {
                    update_cached_thread_unread(&paths, &uin_owned, &tid, Some(&mid), Some(false));
                }
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error("core::store", &format!("mark_thread_seen join: {err}"));
        }
    }

    pub async fn persist_call_history(&self, thread_id: &str, msg: &ChatMessage) {
        let (_, uin, _, epoch) = self.snapshot_location();
        let mut sm = StoredMessage::from(msg);
        sm.thread_id = thread_id.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |_paths, _db_path, pool| {
                if let Err(err) = pool.write(|store| store.upsert_message(&sm)) {
                    crate::logger::log_error("core::call_history_persist", &err.to_string());
                }
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error(
                "core::call_history_persist",
                &format!("spawn_blocking join failed: {err}"),
            );
        }
    }

    pub async fn import_history_from_path(
        &self,
        src_path: PathBuf,
    ) -> anyhow::Result<ImportReport> {
        let key_store = self.key_store.clone();
        let db_path = self.active_db_path();
        let handle = self.clone();
        tokio::task::spawn_blocking(move || {
            let _write_guard = handle
                .write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(pool) = handle.detach_pool(&db_path) {
                pool.invalidate();
            }
            let res = storage_import_history(&src_path, &db_path, &key_store);
            if let Some(pool) = handle.detach_pool(&db_path) {
                pool.invalidate();
            }
            res
        })
        .await?
    }

    pub async fn wipe_local_data(&self) {
        self.bump_epoch();
        if self.is_in_memory() {
            return;
        }
        let (paths, uin, db_path, _) = self.snapshot_location();
        let handle = self.clone();
        log_store_err(
            "wipe_local_data join",
            tokio::task::spawn_blocking(move || {
                let _write_guard = handle
                    .write_lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for pool in handle.detach_all_pools() {
                    pool.invalidate();
                }
                remove_db_and_sidecars(&db_path);
                save_threads_cache(&paths, &uin, &[]);
                if let Some(pool) = handle.detach_pool(&db_path) {
                    pool.invalidate();
                }
            })
            .await,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn persist_poll_batch_rejects_stale_epoch_after_account_switch() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("alolite_store_handle_test_{ts}"));
        std::fs::create_dir_all(&root).unwrap();
        let db_file = root.join("store.db");
        let db_str = db_file.to_string_lossy().to_string();

        let store = StoreHandle::new(AppPaths::new(&root), Some(db_str.clone()), "uin_a");
        let stale_epoch = store.current_epoch();
        let new_epoch = store.switch_account("uin_b");
        assert_ne!(stale_epoch, new_epoch);

        let res = store
            .persist_poll_batch_for(
                "uin_a",
                stale_epoch,
                vec![Thread {
                    id: "t1".into(),
                    name: "Alice".into(),
                    ..Default::default()
                }],
                PollState::default(),
            )
            .await;

        assert!(matches!(res, Err(StoreError::StaleEpoch))); // (INV-3)
        assert_eq!(store.thread_count_for("uin_b").await, 0); // (INV-3)

        let ws_res = store
            .persist_ws_batch_for(
                "uin_a",
                stale_epoch,
                Vec::new(),
                Some(WsQueueState::default()),
            )
            .await;
        assert!(matches!(ws_res, Err(StoreError::StaleEpoch))); // (INV-3)

        drop(std::fs::remove_dir_all(&root));
    }

    #[tokio::test]
    async fn persist_ws_batch_saves_and_reloads_cursor() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("alolite_ws_handle_test_{ts}"));
        std::fs::create_dir_all(&root).unwrap();
        let db_file = root.join("ws.db");
        let db_str = db_file.to_string_lossy().to_string();

        let store = StoreHandle::new(AppPaths::new(&root), Some(db_str.clone()), "uin_a");
        let epoch = store.current_epoch();
        let mut ws = WsQueueState::default();
        ws.update_from_payload(
            511,
            1,
            &serde_json::json!({ "data": { "lastActionId": "9000001" } }),
        );

        store
            .persist_ws_batch_for("uin_a", epoch, Vec::new(), Some(ws.clone()))
            .await
            .unwrap();

        let reloaded = store.load_ws_queue_state_for("uin_a").await;
        assert_eq!(reloaded, ws);

        drop(std::fs::remove_dir_all(&root));
    }

    #[tokio::test]
    async fn in_memory_store_skips_disk_threads_cache_writes() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let store = StoreHandle::new(paths.clone(), Some(":memory:".into()), "uin_mem");
        let epoch = store.current_epoch();
        let thread = Thread {
            id: "t_mem".into(),
            name: "Memory".into(),
            ..Default::default()
        };

        store.persist_threads(vec![thread.clone()]).await;
        store.mark_thread_unread("t_mem", true).await;
        store.mark_thread_seen("t_mem", "100").await;
        store.set_thread_pinned("t_mem", false, true).await;
        store.set_thread_muted("t_mem", false, true, None).await;
        store.set_thread_hidden("t_mem", false, true).await;
        store
            .persist_poll_batch_for("uin_mem", epoch, vec![thread.clone()], PollState::default())
            .await
            .unwrap();
        store
            .persist_refresh_for("uin_mem", epoch, vec![thread.clone()], None)
            .await
            .unwrap();
        store
            .persist_ws_batch_for("uin_mem", epoch, vec![thread.clone()], None)
            .await
            .unwrap();
        store
            .persist_resolved_names_for("uin_mem", epoch, vec![thread])
            .await
            .unwrap();
        store.wipe_local_data().await;

        assert!(!paths.threads_cache_file().exists());
        assert!(!paths.account_threads_cache_file("uin_mem").exists());
    }

    #[tokio::test]
    async fn run_epoch_guarded_rejects_mismatched_uin_even_with_current_epoch() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let store = StoreHandle::new(paths.clone(), Some(":memory:".into()), "uin_a");
        let epoch_a = store.current_epoch();

        let res = store
            .persist_poll_batch_for(
                "uin_b",
                epoch_a,
                vec![Thread {
                    id: "t1".into(),
                    name: "Leak".into(),
                    ..Default::default()
                }],
                PollState::default(),
            )
            .await;

        assert!(matches!(res, Err(StoreError::StaleEpoch))); // (INV-3)
        assert!(!store.matches_account_epoch("uin_b", epoch_a));
        assert!(store.matches_account_epoch("uin_a", epoch_a));
    }

    #[tokio::test]
    async fn concurrent_persist_alias_and_refresh_succeed_without_database_locked() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let key_store = MasterKeyStore::with_backend(Arc::new(
            crate::common::keyring_store::InMemoryKeyringBackend::default(),
        ));
        let store = StoreHandle::with_key_store(paths, None, "uin_1", key_store);
        let epoch = store.current_epoch();
        let thread = Thread {
            id: "1001".into(),
            name: "Anh Minh".into(),
            messages: vec![ChatMessage {
                id: "m1".into(),
                sender: "Anh Minh".into(),
                sender_id: Some("1001".into()),
                text: "hello".into(),
                ts: 1_700_000_000_000,
                ..Default::default()
            }],
            ..Default::default()
        };

        let mut tasks = Vec::new();
        for _ in 0..8 {
            let s1 = store.clone();
            let t1 = thread.clone();
            tasks.push(tokio::spawn(async move {
                s1.persist_alias_updates_for("uin_1", epoch, vec![t1]).await
            }));
            let s2 = store.clone();
            let t2 = thread.clone();
            tasks.push(tokio::spawn(async move {
                s2.persist_refresh_for("uin_1", epoch, vec![t2], None).await
            }));
        }
        for task in tasks {
            task.await.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn commit_sync_v2_messages_runs_atomically_through_pooled_in_memory_store() {
        use crate::protocol::sync::v2_proto::{ParsedProtoMsg, ParsedProtoPartition};

        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let store = StoreHandle::new(paths.clone(), Some(":memory:".into()), "uin_sync");
        let epoch = store.current_epoch();

        let partitions = vec![
            ParsedProtoPartition {
                id: "t_sync_1".into(),
                messages: vec![
                    ParsedProtoMsg {
                        client_id: 101,
                        global_id: "g_101".into(),
                        sender_id: "t_sync_1".into(),
                        content: "hello one".into(),
                        timestamp: 1_700_000_001_000,
                        ..Default::default()
                    },
                    ParsedProtoMsg {
                        client_id: 102,
                        global_id: "g_102".into(),
                        sender_id: "uin_sync".into(),
                        content: "hello two".into(),
                        timestamp: 1_700_000_002_000,
                        ..Default::default()
                    },
                ],
            },
            ParsedProtoPartition {
                id: "t_sync_2".into(),
                messages: vec![ParsedProtoMsg {
                    client_id: 103,
                    global_id: "g_103".into(),
                    sender_id: "t_sync_2".into(),
                    content: "hello three".into(),
                    timestamp: 1_700_000_003_000,
                    ..Default::default()
                }],
            },
        ];

        let imported = store
            .commit_sync_v2_messages_for("uin_sync", epoch, "Me".into(), partitions)
            .await
            .unwrap();
        assert_eq!(imported, 3); // (INV-4)

        let msgs_1 = store.messages_for("t_sync_1", 10).await.unwrap();
        assert_eq!(msgs_1.len(), 2); // (INV-4)
        let msgs_2 = store.messages_for("t_sync_2", 10).await.unwrap();
        assert_eq!(msgs_2.len(), 1); // (INV-4)
        assert!(!paths.account_threads_cache_file("uin_sync").exists());
    }

    #[tokio::test]
    async fn resolve_group_sender_id_reads_through_pool_without_separate_connection() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        // In-memory store proves resolve_group_sender_id uses the existing pool rather than opening a fresh DB.
        let store = StoreHandle::new(paths, Some(":memory:".into()), "uin_grp");
        let epoch = store.current_epoch();
        let group_thread = Thread {
            id: "g999".into(),
            name: "Design Team".into(),
            is_group: true,
            messages: vec![ChatMessage {
                id: "msg_grp_42".into(),
                sender: "Lan".into(),
                sender_id: Some("887766".into()),
                text: "ping".into(),
                ts: 1_700_000_010_000,
                ..Default::default()
            }],
            ..Default::default()
        };

        store
            .persist_thread_snapshot_for("uin_grp", epoch, group_thread)
            .await
            .unwrap();

        let resolved = store
            .resolve_group_sender_id(
                vec!["g999".into(), "999".into()],
                "msg_grp_42".into(),
                "Lan".into(),
            )
            .await;
        assert_eq!(resolved.as_deref(), Some("887766")); // (INV-3)
    }

    #[tokio::test]
    async fn mark_thread_seen_and_set_thread_muted_serialize_cleanly_under_write_lock() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let key_store = MasterKeyStore::with_backend(Arc::new(
            crate::common::keyring_store::InMemoryKeyringBackend::default(),
        ));
        let store = StoreHandle::with_key_store(paths, None, "uin_ser", key_store);
        let epoch = store.current_epoch();
        let thread = Thread {
            id: "2001".into(),
            name: "Minh".into(),
            messages: vec![ChatMessage {
                id: "9000100".into(),
                sender: "Minh".into(),
                sender_id: Some("2001".into()),
                text: "hey".into(),
                ts: 1_700_000_020_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        store
            .persist_refresh_for("uin_ser", epoch, vec![thread.clone()], None)
            .await
            .unwrap();

        let mut tasks = Vec::new();
        for i in 0..8 {
            let s1 = store.clone();
            tasks.push(tokio::spawn(async move {
                s1.mark_thread_seen("2001", &format!("{}", 9_000_200 + i))
                    .await;
            }));
            let s2 = store.clone();
            tasks.push(tokio::spawn(async move {
                s2.set_thread_muted("2001", false, i % 2 == 0, None).await;
            }));
            let s3 = store.clone();
            let t3 = thread.clone();
            tasks.push(tokio::spawn(async move {
                s3.persist_refresh_for("uin_ser", epoch, vec![t3], None)
                    .await
                    .unwrap();
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }

        // Apply deterministic final state and verify both SQLite and threads_cache agree (INV-6).
        store.mark_thread_seen("2001", "9000999").await;
        store
            .set_thread_muted("2001", false, true, Some(1_900_000_000))
            .await;

        let unreads = store.load_thread_unreads_for("uin_ser").await;
        let state = unreads.get("2001").unwrap();
        assert_eq!(state.last_seen_id.as_deref(), Some("9000999")); // (INV-6)
        assert!(!state.marked_unread); // (INV-6)

        let cached = store.load_cached_threads_for("uin_ser").await;
        let cached_t = cached.iter().find(|t| t.id == "2001").unwrap();
        assert_eq!(cached_t.unread.last_seen_id.as_deref(), Some("9000999")); // (INV-6)
        assert!(cached_t.presentation.muted); // (INV-6)
        assert_eq!(cached_t.unread.muted_until, Some(1_900_000_000)); // (INV-6)
    }
}
