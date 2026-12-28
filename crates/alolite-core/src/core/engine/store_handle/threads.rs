use std::collections::HashMap;

use super::{hydrate_with_repairs, log_store_err, StoreError, StoreHandle};
use crate::core::engine::threads::prefs::ThreadPresentationPatch;
use alolite_protocol::messaging::polling::PollState;
use alolite_protocol::messaging::unread::UnreadState;
use alolite_protocol::messaging::Thread;
use alolite_storage::{
    load_threads_cache, persist_threads_with_policy as storage_persist_threads_with_policy,
};

impl StoreHandle {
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
        let load_start = std::time::Instant::now();
        let (paths, uin, db_path, _) = self.snapshot_location();
        let pool = self.pool_for(&db_path);
        let threads = tokio::task::spawn_blocking(move || {
            let mut threads = load_threads_cache(&paths, &uin);
            if let Err(err) = hydrate_with_repairs(&pool, &mut threads, preload_msgs) {
                alolite_common::logger::log_error(
                    "core::store",
                    &format!("hydrate_threads: {err}"),
                );
            }
            threads
        })
        .await
        .unwrap_or_default();
        static LOGGED_FIRST_LOAD: std::sync::Once = std::sync::Once::new();
        if !threads.is_empty()
            && std::env::var_os("ALOLITE_BENCH").is_some_and(|v| v == "1" || v == "true")
        {
            LOGGED_FIRST_LOAD.call_once(|| {
                alolite_common::logger::log_tag(
                    "bench",
                    alolite_common::logger::LogLevel::Info,
                    &format!(
                        "bench:first_messages_load_ms={} bench:first_messages_loaded_epoch_ms={} threads={}",
                        load_start.elapsed().as_millis(),
                        alolite_common::clock::now_ms(),
                        threads.len()
                    ),
                );
            });
        }
        threads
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
            alolite_common::logger::log_error(
                "core::store",
                &format!("persist_threads join: {err}"),
            );
        }
    }

    pub async fn mark_thread_unread(&self, thread_id: &str, unread: bool) {
        let (_, uin, _, epoch) = self.snapshot_location();
        if let Err(StoreError::Storage(err)) = self
            .mark_thread_unread_for(&uin, epoch, thread_id, unread)
            .await
        {
            alolite_common::logger::log_error(
                "core::store",
                &format!("mark_thread_unread join: {err}"),
            );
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
                    tracker.mark_thread_unread(&paths, &uin_owned, &tid, unread);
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
                    tracker.apply_presentation_patches(
                        &paths,
                        &uin_owned,
                        expected_epoch,
                        &patches,
                    );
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

    pub async fn load_thread_unreads_for(&self, uin: &str) -> HashMap<String, UnreadState> {
        let db_path = self.db_path_for_uin(uin);
        let pool = self.pool_for(&db_path);
        tokio::task::spawn_blocking(move || {
            pool.read(|st| st.load_thread_unreads()).unwrap_or_default()
        })
        .await
        .unwrap_or_default()
    }
}
