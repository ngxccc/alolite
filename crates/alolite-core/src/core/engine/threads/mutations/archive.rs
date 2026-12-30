use anyhow::Result;

use super::{ensure_ack_ok, SessionThreadMutationTransport, ThreadMutationTransport};
use crate::core::engine::store_handle::StoreError;
use crate::core::engine::threads::outbox::is_transient_offline_error;
use crate::core::engine::threads::prefs::{compute_archived_diff, ThreadPresentationPatch};
use crate::core::engine::threads::thread_id_aliases;
use crate::core::engine::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_common::clock::now_ms;
use alolite_protocol::messaging::threads::{ArchivedChatControlEvent, ArchivedChatSnapshot};
use alolite_protocol::session::Session;
use alolite_storage::{canonical_outbox_entity_id, OutboxMutationPayload, OutboxOp};

impl CoreEngine {
    pub async fn archive_thread(
        &self,
        thread_id: &str,
        is_group: bool,
        archived: bool,
    ) -> Result<()> {
        let s = self.session_snapshot();
        self.archive_thread_with(
            &SessionThreadMutationTransport(&s),
            thread_id,
            is_group,
            archived,
        )
        .await
    }

    pub(in crate::core::engine::threads) async fn archive_thread_with<
        T: ThreadMutationTransport,
    >(
        &self,
        transport: &T,
        thread_id: &str,
        is_group: bool,
        archived: bool,
    ) -> Result<()> {
        let (_, expected_uin, _, expected_epoch) = self.store.snapshot_location();
        let canonical_id = self.canonical_thread_id(thread_id, is_group);
        let entity_id = canonical_outbox_entity_id(&canonical_id, is_group);
        let client_ts_ms = now_ms() as i64;
        let local_version = match self
            .store
            .load_archived_list_version_for(&expected_uin, expected_epoch)
            .await
        {
            Ok(v) => v,
            Err(StoreError::StaleEpoch) => return Ok(()),
            Err(StoreError::Storage(_)) => 0,
        };

        let mut need_resync = false;
        match transport
            .update_archived_conversation(thread_id, is_group, archived, local_version)
            .await
        {
            Ok(update_ack) => {
                ensure_ack_ok(update_ack.ack.clone(), "Chuyển mục hội thoại")?;
                let Some(resync) = self
                    .persist_archived_ack(
                        &expected_uin,
                        expected_epoch,
                        local_version,
                        update_ack.version,
                        update_ack.need_resync,
                        entity_id,
                        client_ts_ms,
                    )
                    .await
                else {
                    return Ok(());
                };
                need_resync = resync;
            }
            Err(err) if is_transient_offline_error(&err) => {
                if !self
                    .store
                    .matches_account_epoch(&expected_uin, expected_epoch)
                {
                    return Ok(());
                }
                if !self
                    .enqueue_offline_outbox_mutation(
                        &expected_uin,
                        expected_epoch,
                        canonical_id.clone(),
                        is_group,
                        OutboxMutationPayload::SetArchived { archived },
                        client_ts_ms,
                    )
                    .await?
                {
                    return Ok(());
                }
            }
            Err(err) => return Err(err),
        }

        let aliases = thread_id_aliases(thread_id, is_group);
        let is_hidden = {
            let settings = self.settings();
            aliases
                .iter()
                .any(|id| settings.hidden_threads.contains(id))
        };
        if !self
            .commit_presentation_patches(
                &expected_uin,
                expected_epoch,
                vec![ThreadPresentationPatch::archived(
                    &canonical_id,
                    is_group,
                    archived && !is_hidden,
                )],
                "archive_thread",
            )
            .await
        {
            return Ok(());
        }

        if !self
            .store
            .matches_account_epoch(&expected_uin, expected_epoch)
        {
            return Ok(());
        }
        let updated = self.update_settings_with(|settings| {
            for alias in &aliases {
                settings.archived_threads.remove(alias);
            }
            if archived {
                settings.archived_threads.insert(canonical_id);
            }
        });
        self.emit(CoreEvent::SettingsUpdated(updated));

        if need_resync {
            self.sync_archived_conversations_with(transport, &expected_uin, expected_epoch, true)
                .await;
        }
        Ok(())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "persists archived-list version and clears matching outbox entry for an account epoch"
    )]
    async fn persist_archived_ack(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        local_version: i64,
        server_version: i64,
        need_resync: bool,
        entity_id: String,
        client_ts_ms: i64,
    ) -> Option<bool> {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return None;
        }
        alolite_common::logger::log_tag(
            "core::archived",
            alolite_common::logger::LogLevel::Info,
            &format!(
                "command_id=12077 local_version={local_version} server_version={server_version} need_resync={need_resync}",
            ),
        );
        if !need_resync && server_version > local_version {
            match self
                .store
                .save_archived_list_version_for(expected_uin, expected_epoch, server_version)
                .await
            {
                Ok(()) => {}
                Err(StoreError::StaleEpoch) => return None,
                Err(StoreError::Storage(err)) => {
                    alolite_common::logger::log_error(
                        "core::archived",
                        &format!("save archived version: {err}"),
                    );
                }
            }
        }
        match self
            .store
            .delete_outbox_mutation_if_older_for(
                expected_uin,
                expected_epoch,
                entity_id,
                OutboxOp::SetArchived,
                client_ts_ms,
            )
            .await
        {
            Ok(_) => Some(need_resync),
            Err(StoreError::StaleEpoch) => None,
            Err(StoreError::Storage(err)) => {
                alolite_common::logger::log_error(
                    "core::outbox",
                    &format!("clear archived outbox: {err}"),
                );
                Some(need_resync)
            }
        }
    }

    pub(in crate::core::engine) async fn sync_archived_conversations(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        self.sync_archived_conversations_with(
            &SessionThreadMutationTransport(s),
            expected_uin,
            expected_epoch,
            true,
        )
        .await;
    }

    pub(in crate::core::engine::threads) async fn sync_archived_conversations_with<
        T: ThreadMutationTransport,
    >(
        &self,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        force_full: bool,
    ) {
        let Some(_sync_guard) =
            crate::core::engine::lifecycle::AtomicFlagGuard::try_acquire(&self.archived_syncing)
        else {
            return;
        };
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let local_version = if force_full {
            0
        } else {
            match self
                .store
                .load_archived_list_version_for(expected_uin, expected_epoch)
                .await
            {
                Ok(v) => v,
                Err(StoreError::StaleEpoch) => return,
                Err(StoreError::Storage(_)) => 0,
            }
        };
        match transport.get_archived_conversations(local_version).await {
            Ok(snapshot) => {
                let log_level = if snapshot.version == local_version && snapshot.items.is_empty() {
                    alolite_common::logger::LogLevel::Debug
                } else {
                    alolite_common::logger::LogLevel::Info
                };
                alolite_common::logger::log_tag(
                    "core::archived",
                    log_level,
                    &format!(
                        "command_id=12076 local_version={local_version} server_version={} items={}",
                        snapshot.version,
                        snapshot.items.len()
                    ),
                );
                self.apply_archived_snapshot(expected_uin, expected_epoch, snapshot)
                    .await;
            }
            Err(e) => {
                alolite_common::logger::log_error(
                    "core::sync_archived_conversations",
                    &e.to_string(),
                );
            }
        }
    }

    pub(in crate::core::engine) async fn apply_archived_snapshot(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        snapshot: ArchivedChatSnapshot,
    ) {
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if snapshot.version > 0 {
            match self
                .store
                .save_archived_list_version_for(expected_uin, expected_epoch, snapshot.version)
                .await
            {
                Ok(()) => {}
                Err(StoreError::StaleEpoch) => return,
                Err(StoreError::Storage(err)) => {
                    alolite_common::logger::log_error(
                        "core::archived",
                        &format!("save archived snapshot version: {err}"),
                    );
                }
            }
        }
        let known = self.known_threads_snapshot();
        let (prev_archived, hidden_threads) = {
            let s = self.settings();
            (s.archived_threads, s.hidden_threads)
        };
        let diff = compute_archived_diff(&prev_archived, &snapshot.items, &hidden_threads, &known);

        if !self
            .commit_presentation_patches(
                expected_uin,
                expected_epoch,
                diff.patches,
                "apply_archived_snapshot",
            )
            .await
        {
            return;
        }

        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Some(updated) = self.settings.update_if_changed(|settings| {
            if settings.archived_threads == diff.next_archived {
                return false;
            }
            settings.archived_threads = diff.next_archived.clone();
            true
        }) {
            self.emit(CoreEvent::SettingsUpdated(updated));
        }
    }

    pub(in crate::core::engine) async fn handle_archived_chat_controls(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
        events: Vec<ArchivedChatControlEvent>,
    ) {
        self.handle_archived_chat_controls_with(
            &SessionThreadMutationTransport(s),
            expected_uin,
            expected_epoch,
            events,
        )
        .await;
    }

    pub(in crate::core::engine::threads) async fn handle_archived_chat_controls_with<
        T: ThreadMutationTransport,
    >(
        &self,
        transport: &T,
        expected_uin: &str,
        expected_epoch: u64,
        events: Vec<ArchivedChatControlEvent>,
    ) {
        if events.is_empty()
            || !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let local_version = match self
            .store
            .load_archived_list_version_for(expected_uin, expected_epoch)
            .await
        {
            Ok(v) => v,
            Err(StoreError::StaleEpoch) => return,
            Err(StoreError::Storage(_)) => 0,
        };
        let max_version = events.iter().map(|ev| ev.version).max().unwrap_or(0);
        if max_version > local_version {
            alolite_common::logger::log_tag(
                "core::archived",
                alolite_common::logger::LogLevel::Info,
                &format!(
                    "ws_push=archived_chat local_version={local_version} server_version={max_version} resync=true"
                ),
            );
            self.sync_archived_conversations_with(transport, expected_uin, expected_epoch, true)
                .await;
        }
    }
}
