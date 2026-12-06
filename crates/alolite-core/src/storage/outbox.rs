use anyhow::{Context, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::models::MessageStore;
use crate::protocol::wire::strip_group_prefix;

pub const DEFAULT_OUTBOX_LIST_LIMIT: usize = 256;

const UPSERT_OUTBOX_SQL: &str = "INSERT INTO pending_mutations (
        entity_id, op_kind, thread_id, is_group, payload_json,
        client_updated_at_ms, attempt_count, last_error
    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, NULL)
    ON CONFLICT(entity_id, op_kind) DO UPDATE SET
        thread_id = excluded.thread_id,
        is_group = excluded.is_group,
        payload_json = excluded.payload_json,
        client_updated_at_ms = excluded.client_updated_at_ms,
        attempt_count = 0,
        last_error = NULL
    WHERE excluded.client_updated_at_ms >= pending_mutations.client_updated_at_ms";

const LIST_OUTBOX_SQL: &str = "SELECT entity_id, op_kind, thread_id, is_group, payload_json,
        client_updated_at_ms, attempt_count, last_error
    FROM pending_mutations
    ORDER BY client_updated_at_ms ASC, entity_id ASC, op_kind ASC
    LIMIT ?1";

const DELETE_OUTBOX_IF_OLDER_SQL: &str = "DELETE FROM pending_mutations
    WHERE entity_id = ?1 AND op_kind = ?2 AND client_updated_at_ms <= ?3";

const DELETE_OUTBOX_IF_STALE_SQL: &str = "DELETE FROM pending_mutations
    WHERE entity_id = ?1 AND op_kind = ?2 AND client_updated_at_ms < ?3";

const DELETE_OUTBOX_BY_ENTITY_SQL: &str = "DELETE FROM pending_mutations WHERE entity_id = ?1";

const RECORD_OUTBOX_ERROR_SQL: &str = "UPDATE pending_mutations
    SET attempt_count = attempt_count + 1, last_error = ?3
    WHERE entity_id = ?1 AND op_kind = ?2";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxOp {
    SetMute,
    Pin,
    MarkUnread,
    SetArchived,
}

impl OutboxOp {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SetMute => "setmute",
            Self::Pin => "pin",
            Self::MarkUnread => "mark_unread",
            Self::SetArchived => "set_archived",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "setmute" => Some(Self::SetMute),
            "pin" => Some(Self::Pin),
            "mark_unread" => Some(Self::MarkUnread),
            "set_archived" => Some(Self::SetArchived),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OutboxMutationPayload {
    SetMute { mute: bool, duration_sec: i64 },
    Pin { pin: bool },
    MarkUnread { unread: bool },
    SetArchived { archived: bool },
}

impl OutboxMutationPayload {
    pub const fn op(&self) -> OutboxOp {
        match self {
            Self::SetMute { .. } => OutboxOp::SetMute,
            Self::Pin { .. } => OutboxOp::Pin,
            Self::MarkUnread { .. } => OutboxOp::MarkUnread,
            Self::SetArchived { .. } => OutboxOp::SetArchived,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingMutation {
    pub entity_id: String,
    pub op: OutboxOp,
    pub thread_id: String,
    pub is_group: bool,
    pub payload: OutboxMutationPayload,
    pub client_updated_at_ms: i64,
    pub attempt_count: u32,
    pub last_error: Option<String>,
}

impl PendingMutation {
    pub fn new(
        thread_id: impl Into<String>,
        is_group: bool,
        payload: OutboxMutationPayload,
        client_updated_at_ms: i64,
    ) -> Self {
        let thread_id = thread_id.into();
        let entity_id = canonical_outbox_entity_id(&thread_id, is_group);
        let op = payload.op();
        Self {
            entity_id,
            op,
            thread_id,
            is_group,
            payload,
            client_updated_at_ms,
            attempt_count: 0,
            last_error: None,
        }
    }
}

/// Normalizes group aliases (`123`, `g123`, `group_123`) to `g123` so outbox rows coalesce per entity.
pub fn canonical_outbox_entity_id(thread_id: &str, is_group: bool) -> String {
    let trimmed = thread_id.trim();
    if is_group {
        let clean = strip_group_prefix(trimmed).trim();
        if clean.is_empty() {
            trimmed.to_string()
        } else {
            format!("g{clean}")
        }
    } else {
        trimmed.to_string()
    }
}

impl MessageStore {
    /// Coalesces one pending mutation per `(entity_id, op_kind)` without letting older timestamps overwrite newer ones (`INV-10`).
    pub fn enqueue_outbox_mutation(&mut self, mutation: &PendingMutation) -> Result<()> {
        let payload_json =
            serde_json::to_string(&mutation.payload).context("serialize outbox payload")?;
        self.with_immediate_tx(|store| {
            store.conn.execute(
                UPSERT_OUTBOX_SQL,
                params![
                    mutation.entity_id,
                    mutation.op.as_str(),
                    mutation.thread_id,
                    i64::from(mutation.is_group),
                    payload_json,
                    mutation.client_updated_at_ms,
                ],
            )?;
            Ok(())
        })
    }

    pub fn list_outbox_mutations(&self, limit: usize) -> Result<Vec<PendingMutation>> {
        let limit_i64 = i64::try_from(limit.max(1)).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(LIST_OUTBOX_SQL)?;
        let rows = stmt.query_map(params![limit_i64], |r| {
            let entity_id: String = r.get(0)?;
            let op_raw: String = r.get(1)?;
            let thread_id: String = r.get(2)?;
            let is_group_num: i64 = r.get(3)?;
            let payload_json: String = r.get(4)?;
            let client_updated_at_ms: i64 = r.get(5)?;
            let attempt_count: i64 = r.get(6)?;
            let last_error: Option<String> = r.get(7)?;
            Ok((
                entity_id,
                op_raw,
                thread_id,
                is_group_num != 0,
                payload_json,
                client_updated_at_ms,
                attempt_count.max(0) as u32,
                last_error,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (
                entity_id,
                op_raw,
                thread_id,
                is_group,
                payload_json,
                client_updated_at_ms,
                attempt_count,
                last_error,
            ) = row?;
            let Some(op) = OutboxOp::parse(&op_raw) else {
                crate::logger::log_error(
                    "storage::outbox",
                    &format!("ignoring unrecognized outbox op_kind '{op_raw}' for {entity_id}"),
                );
                continue;
            };
            let payload = match serde_json::from_str::<OutboxMutationPayload>(&payload_json) {
                Ok(p) => p,
                Err(err) => {
                    crate::logger::log_error(
                        "storage::outbox",
                        &format!("ignoring corrupt outbox payload for {entity_id}/{op_raw}: {err}"),
                    );
                    continue;
                }
            };
            out.push(PendingMutation {
                entity_id,
                op,
                thread_id,
                is_group,
                payload,
                client_updated_at_ms,
                attempt_count,
                last_error,
            });
        }
        Ok(out)
    }

    pub fn delete_outbox_mutation_if_older_or_eq(
        &mut self,
        entity_id: &str,
        op: OutboxOp,
        max_client_ts_ms: i64,
    ) -> Result<bool> {
        self.with_immediate_tx(|store| {
            let deleted = store.conn.execute(
                DELETE_OUTBOX_IF_OLDER_SQL,
                params![entity_id, op.as_str(), max_client_ts_ms],
            )?;
            Ok(deleted > 0)
        })
    }

    pub fn delete_outbox_mutations_for_entity(&mut self, entity_id: &str) -> Result<usize> {
        self.with_immediate_tx(|store| {
            let deleted = store
                .conn
                .execute(DELETE_OUTBOX_BY_ENTITY_SQL, params![entity_id])?;
            Ok(deleted)
        })
    }

    /// Drops pending mutations strictly older than authoritative `server_ts_ms` (`INV-10`).
    pub fn prune_stale_outbox_mutations(
        &mut self,
        server_ts_by_key: &[(String, OutboxOp, i64)],
    ) -> Result<usize> {
        if server_ts_by_key.is_empty() {
            return Ok(0);
        }
        self.with_immediate_tx(|store| {
            let mut stmt = store.conn.prepare(DELETE_OUTBOX_IF_STALE_SQL)?;
            let mut total = 0usize;
            for (entity_id, op, server_ts_ms) in server_ts_by_key {
                if *server_ts_ms <= 0 {
                    continue;
                }
                total += stmt.execute(params![entity_id, op.as_str(), *server_ts_ms])?;
            }
            Ok(total)
        })
    }

    pub fn record_outbox_attempt_error(
        &mut self,
        entity_id: &str,
        op: OutboxOp,
        error_msg: &str,
    ) -> Result<()> {
        self.with_immediate_tx(|store| {
            store.conn.execute(
                RECORD_OUTBOX_ERROR_SQL,
                params![entity_id, op.as_str(), error_msg],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};

    #[test]
    fn enqueue_coalesces_per_entity_and_preserves_distinct_ops() {
        let mut store = MessageStore::open(":memory:").unwrap();

        let mute_1 = PendingMutation::new(
            "g12345",
            true,
            OutboxMutationPayload::SetMute {
                mute: true,
                duration_sec: 3600,
            },
            1_000,
        );
        let unmute_2 = PendingMutation::new(
            "12345",
            true,
            OutboxMutationPayload::SetMute {
                mute: false,
                duration_sec: 0,
            },
            2_000,
        );
        let stale_mute_0 = PendingMutation::new(
            "group_12345",
            true,
            OutboxMutationPayload::SetMute {
                mute: true,
                duration_sec: -1,
            },
            1_500,
        );
        let pin_1 = PendingMutation::new(
            "12345",
            true,
            OutboxMutationPayload::Pin { pin: true },
            1_800,
        );
        let unread_1 = PendingMutation::new(
            "peer_42",
            false,
            OutboxMutationPayload::MarkUnread { unread: true },
            1_900,
        );

        store.enqueue_outbox_mutation(&mute_1).unwrap();
        store.enqueue_outbox_mutation(&unmute_2).unwrap();
        store.enqueue_outbox_mutation(&stale_mute_0).unwrap();
        store.enqueue_outbox_mutation(&pin_1).unwrap();
        store.enqueue_outbox_mutation(&unread_1).unwrap();

        let rows = store.list_outbox_mutations(50).unwrap();
        assert_eq!(rows.len(), 3); // (INV-10)
        assert_eq!(rows[0].entity_id, "g12345");
        assert_eq!(rows[0].op, OutboxOp::Pin);
        assert_eq!(rows[0].payload, OutboxMutationPayload::Pin { pin: true });

        assert_eq!(rows[1].entity_id, "peer_42");
        assert_eq!(rows[1].op, OutboxOp::MarkUnread);

        assert_eq!(rows[2].entity_id, "g12345");
        assert_eq!(rows[2].op, OutboxOp::SetMute);
        assert_eq!(rows[2].client_updated_at_ms, 2_000);
        assert_eq!(
            rows[2].payload,
            OutboxMutationPayload::SetMute {
                mute: false,
                duration_sec: 0
            }
        );
    }

    #[test]
    fn prune_stale_drops_only_entries_strictly_older_than_server_ts() {
        let mut store = MessageStore::open(":memory:").unwrap();

        store
            .enqueue_outbox_mutation(&PendingMutation::new(
                "peer_1",
                false,
                OutboxMutationPayload::SetMute {
                    mute: true,
                    duration_sec: -1,
                },
                2_000,
            ))
            .unwrap();
        store
            .enqueue_outbox_mutation(&PendingMutation::new(
                "peer_2",
                false,
                OutboxMutationPayload::Pin { pin: true },
                2_000,
            ))
            .unwrap();
        store
            .enqueue_outbox_mutation(&PendingMutation::new(
                "peer_3",
                false,
                OutboxMutationPayload::MarkUnread { unread: true },
                2_000,
            ))
            .unwrap();

        let pruned = store
            .prune_stale_outbox_mutations(&[
                ("peer_1".into(), OutboxOp::SetMute, 2_500),
                ("peer_2".into(), OutboxOp::Pin, 2_000),
                ("peer_3".into(), OutboxOp::MarkUnread, 1_500),
            ])
            .unwrap();
        assert_eq!(pruned, 1); // (INV-10)

        let remaining = store.list_outbox_mutations(50).unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0].entity_id, "peer_2");
        assert_eq!(remaining[1].entity_id, "peer_3");
    }

    #[test]
    fn outbox_persists_across_sqlcipher_reopen_and_tracks_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("outbox.db");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

        {
            let mut store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
            store
                .enqueue_outbox_mutation(&PendingMutation::new(
                    "peer_9",
                    false,
                    OutboxMutationPayload::Pin { pin: true },
                    5_000,
                ))
                .unwrap();
            store
                .record_outbox_attempt_error("peer_9", OutboxOp::Pin, "timeout")
                .unwrap();
        }

        let mut reopened = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let rows = reopened.list_outbox_mutations(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].attempt_count, 1);
        assert_eq!(rows[0].last_error.as_deref(), Some("timeout"));

        assert!(!reopened
            .delete_outbox_mutation_if_older_or_eq("peer_9", OutboxOp::Pin, 4_999)
            .unwrap());
        assert!(reopened
            .delete_outbox_mutation_if_older_or_eq("peer_9", OutboxOp::Pin, 5_000)
            .unwrap());
        assert!(reopened.list_outbox_mutations(10).unwrap().is_empty());
    }
}
