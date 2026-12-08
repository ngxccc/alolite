use std::collections::HashMap;

use super::{hydrate_with_repairs, log_store_err, StoreError, StoreHandle};
use crate::protocol::messaging::polling::PollState;
use crate::protocol::messaging::Thread;
use crate::protocol::socket::WsQueueState;
use crate::protocol::sync::ParsedProtoPartition;
use crate::storage::{
    commit_mobile_backup_in_store, commit_phone_sync_in_store, commit_sync_v2_messages_in_store,
    persist_resolved_thread_names_in_store,
    persist_threads_with_policy as storage_persist_threads_with_policy,
    persist_threads_with_poll_state_and_policy, persist_threads_with_ws_state_and_policy,
    ConvArchive, MessageCursor,
};

impl StoreHandle {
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

    pub(in crate::core::engine) async fn persist_alias_updates_for(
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
}
