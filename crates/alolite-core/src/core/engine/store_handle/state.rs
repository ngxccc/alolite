use super::{StoreError, StoreHandle};
use alolite_protocol::business::{QuickMessageItem, QuickMessagesSnapshot};
use alolite_storage::outbox::DEFAULT_OUTBOX_LIST_LIMIT;
use alolite_storage::{OutboxOp, PendingMutation};

impl StoreHandle {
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
