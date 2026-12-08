use std::path::PathBuf;
use std::sync::atomic::Ordering;

use super::{log_store_err, remove_db_and_sidecars, StoreError, StoreHandle};
use crate::protocol::messaging::ChatMessage;
use crate::storage::thread_cache::{
    mark_cached_message_recalled, remove_cached_message, remove_cached_thread,
    update_cached_thread_reactions_seen, update_cached_thread_unread,
};
use crate::storage::{
    import_history_from_path_with_keyring as storage_import_history,
    import_zl_zip_backup_with_keyring as storage_import_zl_zip, load_threads_cache,
    save_threads_cache, ImportReport, MessageCursor, MessagePage, StoredMessage,
    ZlZipImportOptions, ZlZipImportReport,
};

impl StoreHandle {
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

    pub async fn update_delivery_watermark(
        &self,
        uin: &str,
        expected_epoch: u64,
        thread_id: String,
        msg_id: String,
        delivery: crate::protocol::messaging::model::DeliveryState,
    ) {
        if thread_id.is_empty()
            || msg_id.is_empty()
            || !matches!(
                delivery,
                crate::protocol::messaging::model::DeliveryState::Delivered
                    | crate::protocol::messaging::model::DeliveryState::Read
            )
        {
            return;
        }
        let tid_log = thread_id.clone();
        let res = self
            .run_epoch_guarded(
                uin,
                expected_epoch,
                move |_paths, _db_path, pool, tracker| {
                    let updated = pool.write(|store| {
                        store.update_delivery_watermark(&thread_id, &msg_id, delivery)
                    });
                    match updated {
                        Ok(true) => tracker.invalidate_thread(&thread_id),
                        Ok(false) => {}
                        Err(err) => log_store_err("update_delivery_watermark", Err::<bool, _>(err)),
                    }
                    Ok(())
                },
            )
            .await;
        if let Err(StoreError::Storage(err)) = res {
            crate::logger::log_error(
                "core::store",
                &format!("update_delivery_watermark({tid_log}) join: {err}"),
            );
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

    pub async fn get_message_by_id(&self, msg_id: &str) -> Option<StoredMessage> {
        let (_, uin, _, epoch) = self.snapshot_location();
        let mid = msg_id.to_string();
        self.run_epoch_guarded(&uin, epoch, move |_paths, _db_path, pool, _tracker| {
            Ok(pool.read(|store| store.get_message_by_id(&mid))?)
        })
        .await
        .ok()
        .flatten()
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
                if let Some(pool) = handle.detach_pool(&db_path) {
                    pool.invalidate();
                }
            })
            .await,
        );
    }

    pub async fn reset_all_data(&self) {
        self.bump_epoch();
        if self.is_in_memory() {
            return;
        }
        let paths = self.snapshot_location().0;
        let handle = self.clone();
        log_store_err(
            "reset_all_data join",
            tokio::task::spawn_blocking(move || {
                let mut tracker = handle
                    .write_lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for pool in handle.detach_all_pools() {
                    pool.invalidate();
                }
                tracker.invalidate();
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort accounts directory cleanup during factory reset"
                )]
                {
                    let _ = std::fs::remove_dir_all(paths.accounts_dir());
                }
            })
            .await,
        );
    }
}
