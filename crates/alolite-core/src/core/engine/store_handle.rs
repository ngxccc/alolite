use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use super::threads::prefs::ThreadPresentationPatch;
use crate::common::data_dir::{ensure_parent_dir, write_private_atomic, AppPaths};
use crate::common::keyring_store::MasterKeyStore;
use crate::protocol::business::{QuickMessageItem, QuickMessagesSnapshot};
use crate::protocol::messaging::polling::PollState;
use crate::protocol::messaging::unread::UnreadState;
use crate::protocol::messaging::{ChatMessage, RecallPolicy, Thread};
use crate::protocol::socket::WsQueueState;
use crate::protocol::sync::ParsedProtoPartition;
use crate::protocol::wire::strip_group_prefix;
use crate::storage::{
    commit_mobile_backup_in_store, commit_phone_sync_in_store, commit_sync_v2_messages_in_store,
    db_path_for_account, import_history_from_path_with_keyring as storage_import_history,
    import_zl_zip_backup_with_keyring as storage_import_zl_zip, load_threads_cache,
    outbox::DEFAULT_OUTBOX_LIST_LIMIT, persist_resolved_thread_names_in_store,
    persist_threads_with_policy as storage_persist_threads_with_policy,
    persist_threads_with_poll_state_and_policy, persist_threads_with_ws_state_and_policy,
    save_threads_cache, thread_cache::mark_cached_message_recalled,
    thread_cache::merge_threads_into_cache_with_policy, thread_cache::remove_cached_message,
    thread_cache::remove_cached_thread, thread_cache::update_cached_thread_reactions_seen,
    thread_cache::update_cached_thread_unread, ConvArchive, ImportReport, MessageCursor,
    MessagePage, MessageStore, OutboxOp, PendingMutation, SqliteStorePool, StoredMessage,
    ZlZipImportOptions, ZlZipImportReport,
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

#[derive(Debug, Default)]
struct CacheWriteTracker {
    uin: String,
    epoch: u64,
    full_hash: Option<u64>,
    per_thread: HashMap<String, u64>,
}

impl CacheWriteTracker {
    fn ensure_scope(&mut self, uin: &str, epoch: u64) {
        if self.epoch != epoch || self.uin != uin {
            self.uin.clear();
            self.uin.push_str(uin);
            self.epoch = epoch;
            self.full_hash = None;
            self.per_thread.clear();
        }
    }

    fn invalidate(&mut self) {
        self.full_hash = None;
        self.per_thread.clear();
    }

    fn invalidate_thread(&mut self, thread_id: &str) {
        self.full_hash = None;
        self.per_thread.remove(thread_id);
    }

    fn cache_path(paths: &AppPaths, uin: &str) -> PathBuf {
        if !uin.is_empty() {
            paths.account_threads_cache_file(uin)
        } else {
            paths.threads_cache_file()
        }
    }

    fn save_full_if_changed(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        epoch: u64,
        threads: &[Thread],
    ) -> bool {
        self.ensure_scope(uin, epoch);
        let (full_hash, per_thread) = snapshot_cache_fingerprint(threads);
        let dest = Self::cache_path(paths, uin);
        if self.full_hash == Some(full_hash) && dest.is_file() {
            return false;
        }
        save_threads_cache(paths, uin, threads);
        self.full_hash = Some(full_hash);
        self.per_thread = per_thread;
        true
    }

    fn merge_if_changed(
        &mut self,
        paths: &AppPaths,
        uin: &str,
        epoch: u64,
        updates: &[Thread],
        policy: RecallPolicy,
    ) -> bool {
        if updates.is_empty() {
            return false;
        }
        self.ensure_scope(uin, epoch);
        let dest = Self::cache_path(paths, uin);
        if !dest.is_file() {
            self.invalidate();
        }
        let mut changed_indices = Vec::new();
        let mut changed_fps = Vec::new();
        for (idx, t) in updates.iter().enumerate() {
            if t.id.is_empty() || t.id == "0" {
                continue;
            }
            let fp = thread_cache_fingerprint(t);
            if self.per_thread.get(&t.id).copied() != Some(fp) {
                changed_indices.push(idx);
                changed_fps.push(fp);
            }
        }
        if changed_indices.is_empty() {
            return false;
        }
        if changed_indices.len() == updates.len() {
            merge_threads_into_cache_with_policy(paths, uin, updates, policy);
        } else {
            let subset: Vec<Thread> = changed_indices
                .iter()
                .map(|&i| updates[i].clone())
                .collect();
            merge_threads_into_cache_with_policy(paths, uin, &subset, policy);
        }
        self.full_hash = None;
        for (idx, fp) in changed_indices.into_iter().zip(changed_fps) {
            self.per_thread.insert(updates[idx].id.clone(), fp);
        }
        true
    }
}

fn thread_cache_fingerprint(t: &Thread) -> u64 {
    let mut h = DefaultHasher::new();
    t.id.hash(&mut h);
    t.name.hash(&mut h);
    t.preview.hash(&mut h);
    t.time.hash(&mut h);
    t.avatar.hash(&mut h);
    t.is_group.hash(&mut h);

    let p = &t.presentation;
    p.pinned.hash(&mut h);
    p.muted.hash(&mut h);
    p.hidden.hash(&mut h);
    p.last_message_id.hash(&mut h);
    p.last_message_ts.hash(&mut h);
    p.last_sender.hash(&mut h);
    p.last_sender_id.hash(&mut h);
    p.last_outgoing.hash(&mut h);
    p.member_count.hash(&mut h);
    p.members.len().hash(&mut h);
    for m in &p.members {
        m.id.hash(&mut h);
        m.name.hash(&mut h);
        m.avatar.hash(&mut h);
    }

    let u = &t.unread;
    u.last_seen_id.hash(&mut h);
    u.marked_unread.hash(&mut h);
    u.muted.hash(&mut h);
    u.muted_until.hash(&mut h);
    u.fresh.hash(&mut h);
    u.unread_ids.hash(&mut h);
    u.mention_ids.hash(&mut h);

    t.pinned_messages.len().hash(&mut h);
    for pm in &t.pinned_messages {
        pm.id.hash(&mut h);
        pm.client_message_id.hash(&mut h);
        pm.ts.hash(&mut h);
        pm.text.hash(&mut h);
    }

    let keep = MessageStore::PRELOAD_MSGS;
    let tail = &t.messages[t.messages.len().saturating_sub(keep)..];
    tail.len().hash(&mut h);
    for msg in tail {
        msg.id.hash(&mut h);
        msg.client_message_id.hash(&mut h);
        msg.ts.hash(&mut h);
        msg.sender.hash(&mut h);
        msg.sender_id.hash(&mut h);
        msg.text.hash(&mut h);
        msg.is_outgoing.hash(&mut h);
        msg.is_pinned.hash(&mut h);
        msg.is_recalled.hash(&mut h);
        msg.reactions.hash(&mut h);
    }
    h.finish()
}

fn snapshot_cache_fingerprint(threads: &[Thread]) -> (u64, HashMap<String, u64>) {
    let mut full = DefaultHasher::new();
    let mut per_thread = HashMap::with_capacity(threads.len());
    threads.len().hash(&mut full);
    for t in threads {
        let fp = thread_cache_fingerprint(t);
        t.id.hash(&mut full);
        fp.hash(&mut full);
        if !t.id.is_empty() && t.id != "0" {
            per_thread.insert(t.id.clone(), fp);
        }
    }
    (full.finish(), per_thread)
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
        let policy = self.recall_policy();
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "persist_threads",
                    pool.write(|store| {
                        storage_persist_threads_with_policy(store, &threads_snapshot, policy)
                    }),
                );
                if !in_memory {
                    tracker.save_full_if_changed(&paths, &uin_owned, epoch, &threads_snapshot);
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
        if let Err(StoreError::Storage(err)) = self
            .mark_thread_unread_for(&uin, epoch, thread_id, unread)
            .await
        {
            crate::logger::log_error("core::store", &format!("mark_thread_unread join: {err}"));
        }
    }

    pub(in crate::core::engine) async fn mark_thread_unread_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        thread_id: &str,
        unread: bool,
    ) -> Result<(), StoreError> {
        let uin_owned = expected_uin.to_string();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "mark_thread_unread",
                    pool.write(|store| store.set_thread_marked_unread(&tid, unread)),
                );
                if !in_memory {
                    update_cached_thread_unread(&paths, &uin_owned, &tid, None, Some(unread));
                    tracker.invalidate_thread(&tid);
                }
                Ok(())
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn apply_thread_presentation_patches_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        patches: Vec<ThreadPresentationPatch>,
    ) -> Result<(), StoreError> {
        if !self.matches_account_epoch(expected_uin, expected_epoch) {
            return Err(StoreError::StaleEpoch);
        }
        let patches: Vec<ThreadPresentationPatch> = patches
            .into_iter()
            .filter(|p| !p.thread_id.trim().is_empty())
            .collect();
        if patches.is_empty() {
            return Ok(());
        }
        let has_mute_updates = patches.iter().any(|p| p.muted.is_some());
        let has_archived_updates = patches.iter().any(|p| p.archived.is_some());
        let in_memory = self.is_in_memory();
        if in_memory && !has_mute_updates && !has_archived_updates {
            return Ok(());
        }
        let uin_owned = expected_uin.to_string();
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                if has_mute_updates || has_archived_updates {
                    log_store_err(
                        "apply_thread_presentation_patches",
                        pool.write(|store| {
                            for patch in &patches {
                                if let Some((muted, muted_until)) = patch.muted {
                                    store.set_thread_muted(
                                        &patch.thread_id,
                                        patch.is_group,
                                        muted,
                                        muted_until,
                                    )?;
                                }
                                if let Some(archived) = patch.archived {
                                    store.set_thread_archived(
                                        &patch.thread_id,
                                        patch.is_group,
                                        archived,
                                    )?;
                                }
                            }
                            Ok(())
                        }),
                    );
                }
                if !in_memory {
                    let mut threads = load_threads_cache(&paths, &uin_owned);
                    let mut changed = false;
                    for patch in &patches {
                        let clean = strip_group_prefix(&patch.thread_id).trim();
                        for t in threads.iter_mut() {
                            let matched = t.id == patch.thread_id
                                || (patch.is_group
                                    && t.is_group
                                    && strip_group_prefix(&t.id).trim() == clean);
                            if !matched {
                                continue;
                            }
                            if let Some(p) = patch.pinned {
                                if t.presentation.pinned != p {
                                    t.presentation.pinned = p;
                                    changed = true;
                                }
                            }
                            if let Some((m, until)) = patch.muted {
                                if t.presentation.muted != m
                                    || t.unread.muted != m
                                    || t.unread.muted_until != until
                                {
                                    t.presentation.muted = m;
                                    t.unread.muted = m;
                                    t.unread.muted_until = until;
                                    changed = true;
                                }
                            }
                            if let Some(h) = patch.hidden {
                                if t.presentation.hidden != h {
                                    t.presentation.hidden = h;
                                    changed = true;
                                }
                            }
                            if let Some(a) = patch.archived {
                                if t.presentation.archived != a {
                                    t.presentation.archived = a;
                                    changed = true;
                                }
                            }
                        }
                    }
                    if changed {
                        tracker.save_full_if_changed(&paths, &uin_owned, expected_epoch, &threads);
                    }
                }
                Ok(())
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn load_archived_list_version_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> Result<i64, StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db_path, pool, _tracker| {
                pool.read(|store| store.load_archived_list_version())
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn save_archived_list_version_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        version: i64,
    ) -> Result<(), StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db_path, pool, _tracker| {
                pool.write(|store| store.save_archived_list_version(version))
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn write_hidden_pin_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        pin_hash: String,
    ) -> Result<(), StoreError> {
        let uin = expected_uin.trim();
        if uin.is_empty() {
            return Err(StoreError::Storage(anyhow::anyhow!(
                "missing active account UIN"
            )));
        }
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, _pool, _tracker| {
                write_hidden_pin_sync(&paths, &uin_owned, &pin_hash).map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn remove_hidden_pin_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> Result<(), StoreError> {
        let uin = expected_uin.trim();
        if uin.is_empty() {
            return Err(StoreError::Storage(anyhow::anyhow!(
                "missing active account UIN"
            )));
        }
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, _pool, _tracker| {
                remove_hidden_pin_sync(&paths, &uin_owned);
                Ok(())
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn read_hidden_pin_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> Result<String, StoreError> {
        let uin = expected_uin.trim();
        if uin.is_empty() {
            return Ok(String::new());
        }
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, _pool, _tracker| Ok(read_hidden_pin_sync(&paths, &uin_owned)),
        )
        .await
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
    ) -> Result<Vec<Thread>, StoreError> {
        let policy = self.recall_policy();
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "persist_poll_batch",
                    pool.write(|store| {
                        persist_threads_with_poll_state_and_policy(
                            store,
                            &threads_persist,
                            Some(&ps_snap),
                            policy,
                        )
                    }),
                );
                if !in_memory {
                    tracker.merge_if_changed(
                        &paths,
                        &uin_owned,
                        expected_epoch,
                        &threads_persist,
                        policy,
                    );
                }
                Ok(threads_persist)
            },
        )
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

    pub(super) async fn persist_alias_updates_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads_persist: Vec<Thread>,
    ) -> Result<Vec<Thread>, StoreError> {
        let policy = self.recall_policy();
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "persist_alias_updates",
                    pool.write(|store| {
                        storage_persist_threads_with_policy(store, &threads_persist, policy)
                    }),
                );
                if !in_memory {
                    tracker.merge_if_changed(
                        &paths,
                        &uin_owned,
                        expected_epoch,
                        &threads_persist,
                        policy,
                    );
                }
                Ok(threads_persist)
            },
        )
        .await
    }

    pub async fn persist_refresh_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads_persist: Vec<Thread>,
        ps_snap: Option<PollState>,
    ) -> Result<Vec<Thread>, StoreError> {
        let policy = self.recall_policy();
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                if let Err(err) = pool.write(|store| {
                    persist_threads_with_poll_state_and_policy(
                        store,
                        &threads_persist,
                        ps_snap.as_ref(),
                        policy,
                    )
                }) {
                    crate::logger::log_error(
                        "store::persist_refresh",
                        &format!("persist_threads_with_poll_state failed: {err}"),
                    );
                }
                if !in_memory {
                    tracker.save_full_if_changed(
                        &paths,
                        &uin_owned,
                        expected_epoch,
                        &threads_persist,
                    );
                }
                Ok(threads_persist)
            },
        )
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
        let policy = self.recall_policy();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |_paths, _db_path, pool, _tracker| {
                pool.write(|store| {
                    storage_persist_threads_with_policy(
                        store,
                        std::slice::from_ref(&snapshot),
                        policy,
                    )
                })
                .map_err(StoreError::Storage)
            },
        )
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
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                let out = pool
                    .write(|store| {
                        commit_phone_sync_in_store(store, &paths, &uin_owned, &snapshot, !in_memory)
                    })
                    .map_err(StoreError::Storage)?;
                tracker.invalidate();
                Ok(out)
            },
        )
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
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                let out = pool
                    .write(|store| {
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
                    .map_err(StoreError::Storage)?;
                tracker.invalidate();
                Ok(out)
            },
        )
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
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                let out = pool
                    .write(|store| {
                        commit_sync_v2_messages_in_store(
                            store, &paths, &my_uid, &my_name, partitions, !in_memory,
                        )
                    })
                    .map_err(StoreError::Storage)?;
                tracker.invalidate();
                Ok(out)
            },
        )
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
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "persist_resolved_thread_names_in_store",
                    pool.write(|store| persist_resolved_thread_names_in_store(store, &threads)),
                );
                if !in_memory {
                    tracker.save_full_if_changed(&paths, &uin_owned, expected_epoch, &threads);
                }
                Ok(())
            },
        )
        .await
    }

    /// Merges resolved metadata for a partial thread subset without truncating cached threads.
    pub(in crate::core::engine) async fn persist_resolved_names_subset_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads: Vec<Thread>,
    ) -> Result<(), StoreError> {
        let policy = self.recall_policy();
        if threads.is_empty() {
            return Ok(());
        }
        let in_memory = self.is_in_memory();
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "persist_resolved_thread_names_in_store",
                    pool.write(|store| persist_resolved_thread_names_in_store(store, &threads)),
                );
                if !in_memory {
                    tracker.merge_if_changed(&paths, &uin_owned, expected_epoch, &threads, policy);
                }
                Ok(())
            },
        )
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
    ) -> Result<Vec<Thread>, StoreError> {
        let policy = self.recall_policy();
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "persist_ws_batch",
                    pool.write(|store| {
                        persist_threads_with_ws_state_and_policy(
                            store,
                            &threads_persist,
                            ws_state.as_ref(),
                            policy,
                        )
                    }),
                );
                if !in_memory && !threads_persist.is_empty() {
                    tracker.merge_if_changed(
                        &paths,
                        &uin_owned,
                        expected_epoch,
                        &threads_persist,
                        policy,
                    );
                }
                Ok(threads_persist)
            },
        )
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
    ) -> Result<Thread, StoreError> {
        let policy = self.recall_policy();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |_paths, _db_path, pool, _tracker| {
                log_store_err(
                    "persist_single_thread",
                    pool.write(|store| {
                        storage_persist_threads_with_policy(
                            store,
                            std::slice::from_ref(&t_save),
                            policy,
                        )
                    }),
                );
                Ok(t_save)
            },
        )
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
        let include_recalled = self.preserve_recalled.load(Ordering::Relaxed);
        tokio::task::spawn_blocking(move || {
            pool.read(|store| store.search_messages_filtered(&q, limit, include_recalled))
        })
        .await?
    }

    pub async fn mark_message_recalled_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        aliases: Vec<String>,
        msg_id: String,
        ts: i64,
    ) -> Result<usize, StoreError> {
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        let policy = self.recall_policy();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, pool, tracker| {
                let updated = pool
                    .write(|store| store.mark_message_recalled(&aliases, &msg_id, ts, policy))
                    .map_err(StoreError::Storage)?;
                if !in_memory {
                    mark_cached_message_recalled(&paths, &uin_owned, &aliases, &msg_id, ts, policy);
                    tracker.invalidate();
                }
                Ok(updated)
            },
        )
        .await
    }

    pub async fn record_reaction(&self, thread_id: &str, msg_id: &str, reaction: &str) {
        let (_, uin, _, epoch) = self.snapshot_location();
        if let Err(StoreError::Storage(err)) = self
            .apply_incoming_reaction_for(&uin, epoch, thread_id, msg_id, "", reaction, false)
            .await
        {
            crate::logger::log_error("core::store", &format!("record_reaction join: {err}"));
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "epoch-guarded incoming reaction patch requires both msg_id and client_msg_id"
    )]
    pub async fn apply_incoming_reaction_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        thread_id: &str,
        msg_id: &str,
        client_msg_id: &str,
        reaction: &str,
        remove: bool,
    ) -> Result<Option<crate::protocol::messaging::threads::ChatMessage>, StoreError> {
        let tid = thread_id.to_string();
        let mid = msg_id.trim().to_string();
        let cmid = client_msg_id.trim().to_string();
        let react_val = reaction.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |_paths, _db_path, pool, tracker| {
                let target = pool
                    .read(|store| store.messages_for(&tid, 500))
                    .ok()
                    .and_then(|msgs| {
                        msgs.into_iter().rev().find(|m| {
                            (!mid.is_empty() && m.msg_id == mid)
                                || (!cmid.is_empty()
                                    && m.client_message_id().as_deref() == Some(cmid.as_str()))
                        })
                    });
                let Some(mut msg) = target else {
                    return Ok(None);
                };
                if msg.is_recalled {
                    return Ok(None);
                }
                let prev_raw = msg.raw_json.clone();
                msg.apply_reaction(&react_val, remove);
                if msg.raw_json != prev_raw {
                    log_store_err(
                        "apply_incoming_reaction",
                        pool.write(|store| store.upsert_message(&msg)),
                    );
                    tracker.invalidate_thread(&tid);
                }
                Ok(Some(
                    crate::storage::models::stored_message_to_chat_message(msg),
                ))
            },
        )
        .await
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
            .run_epoch_guarded(
                uin,
                expected_epoch,
                move |paths, _db_path, pool, tracker| {
                    pool.write(|store| store.delete_thread_aliases(&aliases))
                        .map_err(StoreError::Storage)?;
                    if !in_memory {
                        remove_cached_thread(&paths, &uin_owned, &aliases);
                        tracker.invalidate();
                    }
                    Ok(())
                },
            )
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
            .run_epoch_guarded(
                &uin,
                expected_epoch,
                move |paths, _db_path, pool, tracker| {
                    pool.write(|store| store.delete_message_aliases(&aliases, &mid, ts))
                        .map_err(StoreError::Storage)?;
                    if !in_memory {
                        remove_cached_message(&paths, &uin_owned, &aliases, &mid, ts);
                        tracker.invalidate();
                    }
                    Ok(())
                },
            )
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

    pub async fn mark_thread_reactions_seen(&self, thread_id: &str, last_react_id: &str) {
        if thread_id.trim().is_empty() || last_react_id.trim().is_empty() {
            return;
        }
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let rid = last_react_id.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "mark_thread_reactions_seen",
                    pool.write(|store| store.mark_thread_reactions_seen(&tid, &rid)),
                );
                if !in_memory {
                    update_cached_thread_reactions_seen(&paths, &uin_owned, &tid, &rid);
                    tracker.invalidate_thread(&tid);
                }
                Ok(())
            })
            .await;
        if let Err(StoreError::Storage(e)) = res {
            crate::logger::log_error("core::mark_thread_reactions_seen", &e.to_string());
        }
    }

    pub async fn mark_thread_seen(&self, thread_id: &str, last_msg_id: &str) {
        let (_, uin, _, epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let mid = last_msg_id.to_string();
        let res = self
            .run_epoch_guarded(&uin, epoch, move |paths, _db_path, pool, tracker| {
                log_store_err(
                    "mark_thread_seen",
                    pool.write(|store| store.mark_thread_seen(&tid, &mid)),
                );
                if !in_memory {
                    update_cached_thread_unread(&paths, &uin_owned, &tid, Some(&mid), Some(false));
                    tracker.invalidate_thread(&tid);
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
            .run_epoch_guarded(&uin, epoch, move |_paths, _db_path, pool, _tracker| {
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
            let mut tracker = handle
                .write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(pool) = handle.detach_pool(&db_path) {
                pool.invalidate();
            }
            let res = storage_import_history(&src_path, &db_path, &key_store);
            tracker.invalidate();
            if let Some(pool) = handle.detach_pool(&db_path) {
                pool.invalidate();
            }
            res
        })
        .await?
    }

    pub async fn import_zl_zip_backup(
        &self,
        archive_path: PathBuf,
        opts: ZlZipImportOptions,
    ) -> anyhow::Result<ZlZipImportReport> {
        let key_store = self.key_store.clone();
        let db_path = self.active_db_path();
        let handle = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut tracker = handle
                .write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(pool) = handle.detach_pool(&db_path) {
                pool.invalidate();
            }
            let res = storage_import_zl_zip(&archive_path, &db_path, &key_store, &opts)
                .map_err(anyhow::Error::from);
            tracker.invalidate();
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
                let mut tracker = handle
                    .write_lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for pool in handle.detach_all_pools() {
                    pool.invalidate();
                }
                remove_db_and_sidecars(&db_path);
                save_threads_cache(&paths, &uin, &[]);
                tracker.invalidate();
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort hidden PIN file cleanup during local data wipe"
                )]
                {
                    if !uin.is_empty() {
                        let _ = std::fs::remove_file(paths.account_hidden_pin_file(&uin));
                    }
                    let _ = std::fs::remove_file(paths.legacy_hidden_pin_file());
                }
                if let Some(pool) = handle.detach_pool(&db_path) {
                    pool.invalidate();
                }
            })
            .await,
        );
    }

    pub(in crate::core::engine) async fn load_quick_messages_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> Result<QuickMessagesSnapshot, StoreError> {
        if !self.matches_account_epoch(expected_uin, expected_epoch) {
            return Err(StoreError::StaleEpoch);
        }
        let db_path = self.db_path_for_uin(expected_uin);
        let pool = self.pool_for(&db_path);
        let handle = self.clone();
        let uin_owned = expected_uin.to_string();
        tokio::task::spawn_blocking(move || {
            if !handle.matches_account_epoch(&uin_owned, expected_epoch) {
                return Err(StoreError::StaleEpoch);
            }
            pool.read(|store| store.load_quick_messages_snapshot())
                .map_err(StoreError::Storage)
        })
        .await
        .map_err(|err| StoreError::Storage(anyhow::anyhow!(err)))?
    }

    pub(in crate::core::engine) async fn replace_quick_messages_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: QuickMessagesSnapshot,
    ) -> Result<(), StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db, pool, _tr| {
                pool.write(|store| store.replace_quick_messages_snapshot(&snapshot))
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn upsert_quick_message_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        item: QuickMessageItem,
        version: Option<i64>,
    ) -> Result<(), StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db, pool, _tr| {
                pool.write(|store| store.upsert_quick_message_item(&item, version))
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn delete_quick_messages_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        item_ids: Vec<i64>,
        version: Option<i64>,
    ) -> Result<(), StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db, pool, _tr| {
                pool.write(|store| store.delete_quick_message_items(&item_ids, version))
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn enqueue_outbox_mutation_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        mutation: PendingMutation,
    ) -> Result<(), StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db, pool, _tr| {
                pool.write(|store| store.enqueue_outbox_mutation(&mutation))
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn list_outbox_mutations_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> Result<Vec<PendingMutation>, StoreError> {
        if !self.matches_account_epoch(expected_uin, expected_epoch) {
            return Err(StoreError::StaleEpoch);
        }
        let db_path = self.db_path_for_uin(expected_uin);
        let pool = self.pool_for(&db_path);
        let handle = self.clone();
        let uin_owned = expected_uin.to_string();
        tokio::task::spawn_blocking(move || {
            if !handle.matches_account_epoch(&uin_owned, expected_epoch) {
                return Err(StoreError::StaleEpoch);
            }
            pool.read(|store| store.list_outbox_mutations(DEFAULT_OUTBOX_LIST_LIMIT))
                .map_err(StoreError::Storage)
        })
        .await
        .map_err(|err| StoreError::Storage(anyhow::anyhow!(err)))?
    }

    pub(in crate::core::engine) async fn delete_outbox_mutation_if_older_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        entity_id: String,
        op: OutboxOp,
        max_client_ts_ms: i64,
    ) -> Result<bool, StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db, pool, _tr| {
                pool.write(|store| {
                    store.delete_outbox_mutation_if_older_or_eq(&entity_id, op, max_client_ts_ms)
                })
                .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn prune_stale_outbox_mutations_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        server_ts_by_key: Vec<(String, OutboxOp, i64)>,
    ) -> Result<usize, StoreError> {
        if server_ts_by_key.is_empty() {
            return Ok(0);
        }
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db, pool, _tr| {
                pool.write(|store| store.prune_stale_outbox_mutations(&server_ts_by_key))
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn record_outbox_attempt_error_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        entity_id: String,
        op: OutboxOp,
        error_msg: String,
    ) -> Result<(), StoreError> {
        self.run_epoch_guarded(
            expected_uin,
            expected_epoch,
            move |_paths, _db, pool, _tr| {
                pool.write(|store| store.record_outbox_attempt_error(&entity_id, op, &error_msg))
                    .map_err(StoreError::Storage)
            },
        )
        .await
    }
}

fn write_hidden_pin_sync(paths: &AppPaths, uin: &str, pin_hash: &str) -> anyhow::Result<()> {
    let dest = paths.account_hidden_pin_file(uin);
    ensure_parent_dir(&dest)?;
    write_private_atomic(&dest, pin_hash.as_bytes())?;
    if can_claim_legacy_hidden_pin(paths, uin) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of legacy global hidden PIN file after per-account write"
        )]
        let _ = std::fs::remove_file(paths.legacy_hidden_pin_file());
    }
    Ok(())
}

fn remove_hidden_pin_sync(paths: &AppPaths, uin: &str) {
    let dest = paths.account_hidden_pin_file(uin);
    if let Err(err) = std::fs::remove_file(&dest) {
        if err.kind() != std::io::ErrorKind::NotFound {
            crate::logger::log_error("core::remove_hidden_pin_for", &err.to_string());
        }
    }
    if can_claim_legacy_hidden_pin(paths, uin) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of legacy global hidden PIN file on reset"
        )]
        let _ = std::fs::remove_file(paths.legacy_hidden_pin_file());
    }
}

fn read_hidden_pin_sync(paths: &AppPaths, uin: &str) -> String {
    let dest = paths.account_hidden_pin_file(uin);
    if let Ok(content) = std::fs::read_to_string(&dest) {
        let trimmed = content.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let legacy = paths.legacy_hidden_pin_file();
    let Ok(legacy_content) = std::fs::read_to_string(&legacy) else {
        return String::new();
    };
    let trimmed = legacy_content.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // Only migrate the legacy global file when no other saved account exists so
    // Account A's PIN can never be claimed by Account B on multi-account hosts.
    if !can_claim_legacy_hidden_pin(paths, uin) {
        crate::logger::log_tag(
            "core::store",
            crate::logger::LogLevel::Info,
            "skipping legacy hidden PIN migration in multi-account directory",
        );
        return String::new();
    }
    if let Err(err) =
        ensure_parent_dir(&dest).and_then(|()| write_private_atomic(&dest, trimmed.as_bytes()))
    {
        crate::logger::log_error("core::migrate_hidden_pin", &err.to_string());
    } else {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort removal of legacy global hidden PIN file after migration"
        )]
        let _ = std::fs::remove_file(&legacy);
        crate::logger::log_tag(
            "core::store",
            crate::logger::LogLevel::Debug,
            "migrated legacy hidden PIN file to per-account path",
        );
    }
    trimmed.to_string()
}

fn can_claim_legacy_hidden_pin(paths: &AppPaths, expected_uin: &str) -> bool {
    let expected_session = paths.account_session_file(expected_uin);
    let expected_name = expected_session
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(paths.accounts_dir()) else {
        return true;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.ends_with(".json") || name_str.ends_with("_threads.json") {
            continue;
        }
        if name_str != expected_name {
            return false;
        }
    }
    true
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
        store
            .apply_thread_presentation_patches_for(
                "uin_mem",
                epoch,
                vec![
                    ThreadPresentationPatch::pinned("t_mem", false, true),
                    ThreadPresentationPatch::muted("t_mem", false, true, None),
                    ThreadPresentationPatch::hidden("t_mem", false, true),
                ],
            )
            .await
            .unwrap();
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
                s2.apply_thread_presentation_patches_for(
                    "uin_ser",
                    epoch,
                    vec![ThreadPresentationPatch::muted(
                        "2001",
                        false,
                        i % 2 == 0,
                        None,
                    )],
                )
                .await
                .unwrap();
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
            .apply_thread_presentation_patches_for(
                "uin_ser",
                epoch,
                vec![ThreadPresentationPatch::muted(
                    "2001",
                    false,
                    true,
                    Some(1_900_000_000),
                )],
            )
            .await
            .unwrap();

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

    #[tokio::test]
    async fn apply_thread_presentation_patches_batches_and_rejects_stale_epoch_inv3_inv6() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let key_store = MasterKeyStore::with_backend(Arc::new(
            crate::common::keyring_store::InMemoryKeyringBackend::default(),
        ));
        let store = StoreHandle::with_key_store(paths, None, "uin_batch", key_store);
        let epoch = store.current_epoch();
        store
            .persist_refresh_for(
                "uin_batch",
                epoch,
                vec![
                    Thread {
                        id: "1001".into(),
                        name: "Alice".into(),
                        ..Default::default()
                    },
                    Thread {
                        id: "2002".into(),
                        name: "Team".into(),
                        is_group: true,
                        ..Default::default()
                    },
                ],
                None,
            )
            .await
            .unwrap();

        store
            .apply_thread_presentation_patches_for(
                "uin_batch",
                epoch,
                vec![
                    ThreadPresentationPatch::pinned("1001", false, true),
                    ThreadPresentationPatch::hidden("1001", false, true),
                    ThreadPresentationPatch::muted("g2002", true, true, Some(1_950_000_000)),
                    ThreadPresentationPatch::pinned("g2002", true, true),
                ],
            )
            .await
            .unwrap();

        let cached = store.load_cached_threads_for("uin_batch").await;
        let t1 = cached.iter().find(|t| t.id == "1001").unwrap();
        assert!(t1.presentation.pinned);
        assert!(t1.presentation.hidden);
        let t2 = cached.iter().find(|t| t.id == "2002").unwrap();
        assert!(t2.presentation.pinned);
        assert!(t2.presentation.muted);
        assert_eq!(t2.unread.muted_until, Some(1_950_000_000));

        let unreads = store.load_thread_unreads_for("uin_batch").await;
        assert!(unreads.get("2002").is_some_and(|u| u.muted)); // (INV-6)

        // Switching accounts invalidates the old epoch (INV-6).
        store.switch_account("uin_other");
        let stale = store
            .apply_thread_presentation_patches_for(
                "uin_batch",
                epoch,
                vec![ThreadPresentationPatch::pinned("1001", false, false)],
            )
            .await;
        assert!(matches!(stale, Err(StoreError::StaleEpoch))); // (INV-6)
    }

    #[tokio::test]
    async fn cache_write_tracker_skips_redundant_writes_and_rewrites_on_change_or_epoch() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let key_store = MasterKeyStore::with_backend(Arc::new(
            crate::common::keyring_store::InMemoryKeyringBackend::default(),
        ));
        let store = StoreHandle::with_key_store(paths.clone(), None, "uin_elide", key_store);
        let epoch = store.current_epoch();
        let cache_file = paths.account_threads_cache_file("uin_elide");

        let mut thread = Thread {
            id: "t_elide".into(),
            name: "Alice".into(),
            preview: "hello".into(),
            messages: vec![ChatMessage {
                id: "100".into(),
                sender: "Alice".into(),
                sender_id: Some("t_elide".into()),
                text: "hello".into(),
                ts: 1_700_000_000_000,
                ..Default::default()
            }],
            ..Default::default()
        };

        let returned = store
            .persist_refresh_for("uin_elide", epoch, vec![thread.clone()], None)
            .await
            .unwrap();
        assert_eq!(returned.len(), 1);
        assert!(cache_file.is_file());
        let mtime1 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();

        std::thread::sleep(std::time::Duration::from_millis(25));
        let _ = store
            .persist_refresh_for("uin_elide", epoch, vec![thread.clone()], None)
            .await
            .unwrap();
        let mtime2 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
        assert_eq!(mtime1, mtime2); // (INV-3)

        let _ = store
            .persist_poll_batch_for(
                "uin_elide",
                epoch,
                vec![thread.clone()],
                PollState::default(),
            )
            .await
            .unwrap();
        let mtime3 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
        assert_eq!(mtime1, mtime3); // (INV-6)

        // Mutating a persisted field (e.g. thread name) must trigger a fresh cache write.
        std::thread::sleep(std::time::Duration::from_millis(25));
        thread.name = "Alice Updated".into();
        let _ = store
            .persist_poll_batch_for("uin_elide", epoch, vec![thread], PollState::default())
            .await
            .unwrap();
        let mtime4 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
        assert!(mtime4 > mtime1);
        let reloaded = store.load_cached_threads_for("uin_elide").await;
        assert_eq!(reloaded[0].name, "Alice Updated");
        assert_eq!(reloaded[0].preview, "hello"); // newest message summary remains authoritative
    }

    #[tokio::test]
    async fn apply_thread_presentation_patches_skips_disk_write_on_noop_patch() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let key_store = MasterKeyStore::with_backend(Arc::new(
            crate::common::keyring_store::InMemoryKeyringBackend::default(),
        ));
        let store = StoreHandle::with_key_store(paths.clone(), None, "uin_noop", key_store);
        let epoch = store.current_epoch();
        let cache_file = paths.account_threads_cache_file("uin_noop");

        let _ = store
            .persist_refresh_for(
                "uin_noop",
                epoch,
                vec![Thread {
                    id: "1001".into(),
                    name: "Alice".into(),
                    ..Default::default()
                }],
                None,
            )
            .await
            .unwrap();
        store
            .apply_thread_presentation_patches_for(
                "uin_noop",
                epoch,
                vec![ThreadPresentationPatch::pinned("1001", false, true)],
            )
            .await
            .unwrap();
        let mtime1 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();

        std::thread::sleep(std::time::Duration::from_millis(25));
        store
            .apply_thread_presentation_patches_for(
                "uin_noop",
                epoch,
                vec![ThreadPresentationPatch::pinned("1001", false, true)],
            )
            .await
            .unwrap();
        let mtime2 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
        assert_eq!(mtime1, mtime2);
    }

    #[tokio::test]
    async fn record_reaction_updates_latest_message_and_skips_noop() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let store = StoreHandle::new(paths, Some(":memory:".into()), "uin_react");
        let epoch = store.current_epoch();
        let thread = Thread {
            id: "t_react".into(),
            name: "Bob".into(),
            messages: vec![ChatMessage {
                id: "m_900".into(),
                sender: "Bob".into(),
                sender_id: Some("t_react".into()),
                text: "nice".into(),
                ts: 1_700_000_050_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        let _ = store
            .persist_single_thread_for("uin_react", epoch, thread)
            .await
            .unwrap();

        store.record_reaction("t_react", "m_900", ":-h").await;
        let msgs = store.messages_for("t_react", 10).await.unwrap();
        assert!(msgs[0].raw_json.contains(":-h"));
        let raw_after_first = msgs[0].raw_json.clone();

        // Repeated identical reaction is an idempotent no-op.
        store.record_reaction("t_react", "m_900", ":-h").await;
        let msgs2 = store.messages_for("t_react", 10).await.unwrap();
        assert_eq!(msgs2[0].raw_json, raw_after_first);
    }
}
