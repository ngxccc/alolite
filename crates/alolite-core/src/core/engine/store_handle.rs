use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use crate::common::data_dir::AppPaths;
use crate::common::keyring_store::MasterKeyStore;
use crate::protocol::messaging::polling::PollState;
use crate::protocol::messaging::unread::UnreadState;
use crate::protocol::messaging::{ChatMessage, Thread};
use crate::protocol::socket::WsQueueState;
use crate::protocol::sync::ParsedProtoPartition;
use crate::storage::{
    commit_mobile_backup_to_store, commit_phone_sync_to_store, commit_sync_v2_messages_to_store,
    db_path_for_account, import_history_from_path_with_keyring as storage_import_history,
    load_history_into_threads, load_threads_cache, persist_resolved_thread_names,
    persist_resolved_thread_names_in_store, persist_thread_snapshot,
    persist_threads as storage_persist_threads, persist_threads_with_poll_state,
    persist_threads_with_ws_state, save_threads_cache, thread_cache::merge_threads_into_cache,
    thread_cache::remove_cached_message, thread_cache::remove_cached_thread,
    thread_cache::update_cached_thread_presentation, thread_cache::update_cached_thread_unread,
    ConvArchive, ImportReport, MessageStore, StoredMessage,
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
        }
    }

    pub async fn migrate_all_history_dbs(&self) -> anyhow::Result<usize> {
        let key_store = self.key_store.clone();
        if self.is_in_memory() {
            return Ok(0);
        }
        let paths = self.lock_inner().paths.clone();
        tokio::task::spawn_blocking(move || {
            MessageStore::migrate_all_history_dbs_with_keyring(&paths, &key_store)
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
        let mut g = self.lock_inner();
        g.active_uin = new_uin.into();
        g.epoch = g.epoch.wrapping_add(1);
        g.deleted_aliases.clear();
        g.deleted_messages.clear();
        g.epoch
    }

    pub fn bump_epoch(&self) -> u64 {
        let mut g = self.lock_inner();
        g.epoch = g.epoch.wrapping_add(1);
        g.deleted_aliases.clear();
        g.deleted_messages.clear();
        g.epoch
    }

    pub async fn thread_count_for(&self, uin: &str) -> usize {
        let key_store = self.key_store.clone();
        let db_path = self.db_path_for_uin(uin);
        tokio::task::spawn_blocking(move || {
            MessageStore::open_with_keyring(&db_path, &key_store)
                .and_then(|st| st.all_threads())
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
        let key_store = self.key_store.clone();
        tokio::task::spawn_blocking(move || {
            let mut threads = load_threads_cache(&paths, &uin);
            if let Ok(store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                if let Err(err) = store.hydrate_threads(&mut threads, preload_msgs) {
                    crate::logger::log_error("core::store", &format!("hydrate_threads: {err}"));
                }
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
        let key_store = self.key_store.clone();
        let (paths, _) = self.paths_and_uin();
        let db_path = self.db_path_for_uin(uin);
        let uin_owned = uin.to_string();
        tokio::task::spawn_blocking(move || {
            let mut threads = load_threads_cache(&paths, &uin_owned);
            let mut ps = None;
            if let Ok(store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                log_store_err(
                    "hydrate_threads",
                    store.hydrate_threads(&mut threads, preload_msgs),
                );
                ps = store.load_poll_state().ok().flatten();
            }
            (threads, ps)
        })
        .await
        .unwrap_or_default()
    }

    pub async fn persist_threads(&self, threads_snapshot: Vec<Thread>) {
        let key_store = self.key_store.clone();
        let (paths, uin, db_path, epoch) = self.snapshot_location();
        let in_memory = self.is_in_memory();
        let handle = self.clone();
        log_store_err(
            "persist_threads join",
            tokio::task::spawn_blocking(move || {
                if handle.current_epoch() != epoch {
                    return;
                }
                if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                    log_store_err(
                        "persist_threads",
                        storage_persist_threads(&mut store, &threads_snapshot),
                    );
                }
                if !in_memory {
                    save_threads_cache(&paths, &uin, &threads_snapshot);
                }
            })
            .await,
        );
    }

    pub async fn mark_thread_unread(&self, thread_id: &str, unread: bool) {
        let key_store = self.key_store.clone();
        let (paths, uin, db_path, epoch) = self.snapshot_location();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let handle = self.clone();
        log_store_err(
            "mark_thread_unread join",
            tokio::task::spawn_blocking(move || {
                if handle.current_epoch() != epoch {
                    return;
                }
                if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                    log_store_err(
                        "mark_thread_unread",
                        store.set_thread_marked_unread(&tid, unread),
                    );
                }
                if !in_memory {
                    update_cached_thread_unread(&paths, &uin, &tid, None, Some(unread));
                }
            })
            .await,
        );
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
        if self.is_in_memory() || !self.matches_account_epoch(expected_uin, expected_epoch) {
            return;
        }
        let (paths, _) = self.paths_and_uin();
        let uin = expected_uin.to_string();
        let tid = thread_id.to_string();
        let handle = self.clone();
        log_store_err(
            "set_thread_pinned join",
            tokio::task::spawn_blocking(move || {
                if !handle.matches_account_epoch(&uin, expected_epoch) {
                    return;
                }
                update_cached_thread_presentation(
                    &paths,
                    &uin,
                    &tid,
                    is_group,
                    Some(pinned),
                    None,
                    None,
                );
            })
            .await,
        );
    }

    pub async fn set_thread_muted(
        &self,
        thread_id: &str,
        is_group: bool,
        muted: bool,
        muted_until: Option<i64>,
    ) {
        let key_store = self.key_store.clone();
        let (paths, uin, db_path, epoch) = self.snapshot_location();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let handle = self.clone();
        log_store_err(
            "set_thread_muted join",
            tokio::task::spawn_blocking(move || {
                if handle.current_epoch() != epoch {
                    return;
                }
                if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                    log_store_err(
                        "set_thread_muted",
                        store.set_thread_muted(&tid, is_group, muted, muted_until),
                    );
                }
                if !in_memory {
                    update_cached_thread_presentation(
                        &paths,
                        &uin,
                        &tid,
                        is_group,
                        None,
                        Some((muted, muted_until)),
                        None,
                    );
                }
            })
            .await,
        );
    }

    pub async fn set_thread_hidden(&self, thread_id: &str, is_group: bool, hidden: bool) {
        if self.is_in_memory() {
            return;
        }
        let (paths, uin, _, epoch) = self.snapshot_location();
        let tid = thread_id.to_string();
        let handle = self.clone();
        log_store_err(
            "set_thread_hidden join",
            tokio::task::spawn_blocking(move || {
                if handle.current_epoch() != epoch {
                    return;
                }
                update_cached_thread_presentation(
                    &paths,
                    &uin,
                    &tid,
                    is_group,
                    None,
                    None,
                    Some(hidden),
                );
            })
            .await,
        );
    }

    pub async fn load_thread_unreads_for(&self, uin: &str) -> HashMap<String, UnreadState> {
        let key_store = self.key_store.clone();
        let db_path = self.db_path_for_uin(uin);
        tokio::task::spawn_blocking(move || {
            MessageStore::open_with_keyring(&db_path, &key_store)
                .and_then(|st| st.load_thread_unreads())
                .unwrap_or_default()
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
        let key_store = self.key_store.clone();
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
            if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                log_store_err(
                    "persist_poll_batch",
                    persist_threads_with_poll_state(&mut store, &threads_persist, Some(&ps_snap)),
                );
            }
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
        F: FnOnce(AppPaths, PathBuf) -> Result<R, StoreError> + Send + 'static,
    {
        if !self.matches_account_epoch(uin, expected_epoch) {
            return Err(StoreError::StaleEpoch);
        }
        let (paths, _) = self.paths_and_uin();
        let db_path = self.db_path_for_uin(uin);
        let uin_owned = uin.to_string();
        let handle = self.clone();
        tokio::task::spawn_blocking(move || {
            if !handle.matches_account_epoch(&uin_owned, expected_epoch) {
                return Err(StoreError::StaleEpoch);
            }
            op(paths, db_path)
        })
        .await
        .map_err(|e| StoreError::Storage(anyhow::anyhow!("spawn_blocking join failed: {e}")))?
    }

    pub async fn persist_refresh_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        threads_persist: Vec<Thread>,
        ps_snap: Option<PollState>,
    ) -> Result<(), StoreError> {
        let key_store = self.key_store.clone();
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
            match MessageStore::open_with_keyring(&db_path, &key_store) {
                Ok(mut store) => {
                    if let Err(err) = persist_threads_with_poll_state(
                        &mut store,
                        &threads_persist,
                        ps_snap.as_ref(),
                    ) {
                        crate::logger::log_error(
                            "store::persist_refresh",
                            &format!("persist_threads_with_poll_state failed: {err}"),
                        );
                    }
                }
                Err(err) => {
                    crate::logger::log_error(
                        "store::persist_refresh",
                        &format!("MessageStore::open failed: {err}"),
                    );
                }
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
        let tid = thread_id.to_string();
        let key_store = self.key_store.clone();
        Ok(tokio::task::spawn_blocking(move || {
            MessageStore::open_with_keyring(&db_path, &key_store)
                .ok()
                .and_then(|s| s.oldest_msg_id(&tid))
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
        self.run_epoch_guarded(uin, expected_epoch, move |_paths, db_path| {
            persist_thread_snapshot(&db_path, &snapshot).map_err(StoreError::Storage)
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
        self.run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
            commit_phone_sync_to_store(&paths, &uin_owned, &db_path, &snapshot, !in_memory)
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
        self.run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
            commit_mobile_backup_to_store(
                &paths,
                &db_path,
                &my_uid,
                &my_name,
                conv_archives,
                &fid_map,
                &gid_map,
                raw_uid,
            )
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
        self.run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
            commit_sync_v2_messages_to_store(&paths, &db_path, &my_uid, &my_name, partitions)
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
        let key_store = self.key_store.clone();
        let in_memory = self.is_in_memory();
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
            if in_memory {
                if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                    log_store_err(
                        "persist_resolved_thread_names_in_store",
                        persist_resolved_thread_names_in_store(&mut store, &threads),
                    );
                }
            } else {
                log_store_err(
                    "persist_resolved_thread_names",
                    persist_resolved_thread_names(&paths, &uin_owned, &db_path, &threads),
                );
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
        let mut moved = std::mem::take(threads);
        let res = tokio::task::spawn_blocking(move || {
            load_history_into_threads(&db_path, &mut moved, limit);
            moved
        })
        .await;
        if let Ok(hydrated) = res {
            *threads = hydrated;
        }
    }

    pub async fn load_poll_state_for(&self, uin: &str) -> Option<PollState> {
        let key_store = self.key_store.clone();
        let db_path = self.db_path_for_uin(uin);
        tokio::task::spawn_blocking(move || {
            MessageStore::open_with_keyring(&db_path, &key_store)
                .ok()
                .and_then(|store| store.load_poll_state().ok().flatten())
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn load_ws_queue_state_for(&self, uin: &str) -> WsQueueState {
        let key_store = self.key_store.clone();
        let db_path = self.db_path_for_uin(uin);
        tokio::task::spawn_blocking(move || {
            MessageStore::open_with_keyring(&db_path, &key_store)
                .ok()
                .and_then(|store| store.load_ws_queue_state().ok().flatten())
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
        let key_store = self.key_store.clone();
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        self.run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
            if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                log_store_err(
                    "persist_ws_batch",
                    persist_threads_with_ws_state(&mut store, &threads_persist, ws_state.as_ref()),
                );
            }
            if !in_memory && !threads_persist.is_empty() {
                merge_threads_into_cache(&paths, &uin_owned, &threads_persist);
            }
            Ok(())
        })
        .await
    }

    pub async fn load_group_history_for(
        &self,
        uin: &str,
        group_id: &str,
        is_group: bool,
        limit: usize,
    ) -> Option<Thread> {
        let db_path = self.db_path_for_uin(uin);
        let gid_clone = group_id.to_string();
        tokio::task::spawn_blocking(move || {
            let mut t_list = vec![Thread {
                id: gid_clone.clone(),
                is_group,
                ..Default::default()
            }];
            load_history_into_threads(&db_path, &mut t_list, limit);
            t_list.into_iter().find(|x| x.id == gid_clone)
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn persist_single_thread_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        t_save: Thread,
    ) -> Result<(), StoreError> {
        let key_store = self.key_store.clone();
        self.run_epoch_guarded(uin, expected_epoch, move |_paths, db_path| {
            if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                log_store_err(
                    "persist_single_thread",
                    storage_persist_threads(&mut store, std::slice::from_ref(&t_save)),
                );
            }
            Ok(())
        })
        .await
    }

    pub async fn messages_for(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<StoredMessage>> {
        let key_store = self.key_store.clone();
        let db_path = self.active_db_path();
        let tid = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            MessageStore::open_with_keyring(&db_path, &key_store)?.messages_for(&tid, limit)
        })
        .await?
    }

    pub async fn search_messages(
        &self,
        query: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<StoredMessage>> {
        let key_store = self.key_store.clone();
        let db_path = self.active_db_path();
        let q = query.to_string();
        tokio::task::spawn_blocking(move || {
            MessageStore::open_with_keyring(&db_path, &key_store)?.search_messages(&q, limit)
        })
        .await?
    }

    pub async fn record_reaction(&self, thread_id: &str, msg_id: &str, reaction: &str) {
        let key_store = self.key_store.clone();
        let (db_path, epoch) = self.snapshot_epoch();
        let tid = thread_id.to_string();
        let mid = msg_id.to_string();
        let react_val = reaction.to_string();
        let handle = self.clone();
        log_store_err(
            "record_reaction join",
            tokio::task::spawn_blocking(move || {
                if handle.current_epoch() != epoch {
                    return;
                }
                if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                    if let Ok(msgs) = store.messages_for(&tid, 200) {
                        for mut m in msgs {
                            if m.msg_id == mid {
                                let mut raw: serde_json::Value = serde_json::from_str(&m.raw_json)
                                    .unwrap_or_else(|_| serde_json::json!({}));
                                raw["reactions"] = serde_json::json!([react_val]);
                                m.raw_json = raw.to_string();
                                log_store_err("record_reaction upsert", store.upsert_message(&m));
                                break;
                            }
                        }
                    }
                }
            })
            .await,
        );
    }

    pub async fn delete_thread_for(
        &self,
        uin: &str,
        expected_epoch: u64,
        aliases: Vec<String>,
    ) -> Result<(), StoreError> {
        let key_store = self.key_store.clone();
        if aliases.is_empty() {
            return Ok(());
        }
        let uin_owned = uin.to_string();
        let in_memory = self.is_in_memory();
        let aliases_for_seq = aliases.clone();
        let res = self
            .run_epoch_guarded(uin, expected_epoch, move |paths, db_path| {
                let mut store = MessageStore::open_with_keyring(&db_path, &key_store)
                    .map_err(StoreError::Storage)?;
                store
                    .delete_thread_aliases(&aliases)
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
        let key_store = self.key_store.clone();
        let (_, uin, _, expected_epoch) = self.snapshot_location();
        let uin_owned = uin.clone();
        let in_memory = self.is_in_memory();
        let aliases_for_seq = aliases.clone();
        let mid = msg_id.to_string();
        let mid_for_seq = mid.clone();
        let res = self
            .run_epoch_guarded(&uin, expected_epoch, move |paths, db_path| {
                let mut store = MessageStore::open_with_keyring(&db_path, &key_store)
                    .map_err(StoreError::Storage)?;
                store
                    .delete_message_aliases(&aliases, &mid, ts)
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
        let key_store = self.key_store.clone();
        let (paths, uin, db_path, expected_epoch) = self.snapshot_location();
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
            if let Ok(store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                for alias in &aliases {
                    if let Ok(msgs) = store.messages_for(alias, 200) {
                        if let Some(uid) = msgs
                            .iter()
                            .find(|m| !msg_id.is_empty() && m.msg_id == msg_id)
                            .map(|m| m.sender_id.trim().to_string())
                            .filter(|s| is_numeric_uid(s))
                        {
                            return Some(uid);
                        }
                    }
                }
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
        let key_store = self.key_store.clone();
        let (paths, uin, db_path, epoch) = self.snapshot_location();
        let in_memory = self.is_in_memory();
        let tid = thread_id.to_string();
        let mid = last_msg_id.to_string();
        let handle = self.clone();
        log_store_err(
            "mark_thread_seen join",
            tokio::task::spawn_blocking(move || {
                if handle.current_epoch() != epoch {
                    return;
                }
                if let Ok(mut store) = MessageStore::open_with_keyring(&db_path, &key_store) {
                    log_store_err("mark_thread_seen", store.mark_thread_seen(&tid, &mid));
                }
                if !in_memory {
                    update_cached_thread_unread(&paths, &uin, &tid, Some(&mid), Some(false));
                }
            })
            .await,
        );
    }

    pub async fn persist_call_history(&self, thread_id: &str, msg: &ChatMessage) {
        let key_store = self.key_store.clone();
        let (db_path, epoch) = self.snapshot_epoch();
        let mut sm = StoredMessage::from(msg);
        sm.thread_id = thread_id.to_string();
        let handle = self.clone();
        if let Err(err) = tokio::task::spawn_blocking(move || {
            if handle.current_epoch() != epoch {
                return;
            }
            match MessageStore::open_with_keyring(&db_path, &key_store) {
                Ok(mut store) => {
                    if let Err(err) = store.upsert_message(&sm) {
                        crate::logger::log_error("core::call_history_persist", &err.to_string());
                    }
                }
                Err(err) => {
                    crate::logger::log_error(
                        "core::call_history_persist",
                        &format!("MessageStore::open failed: {err}"),
                    );
                }
            }
        })
        .await
        {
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
        tokio::task::spawn_blocking(move || storage_import_history(&src_path, &db_path, &key_store))
            .await?
    }

    pub async fn wipe_local_data(&self) {
        self.bump_epoch();
        if self.is_in_memory() {
            return;
        }
        let (paths, uin, db_path, _) = self.snapshot_location();
        log_store_err(
            "wipe_local_data join",
            tokio::task::spawn_blocking(move || {
                let mut wal = db_path.as_os_str().to_os_string();
                wal.push("-wal");
                let mut shm = db_path.as_os_str().to_os_string();
                shm.push("-shm");
                drop(std::fs::remove_file(&db_path));
                drop(std::fs::remove_file(wal));
                drop(std::fs::remove_file(shm));
                save_threads_cache(&paths, &uin, &[]);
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
}
