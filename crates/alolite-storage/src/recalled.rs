//! Query and clear helpers for recalled messages persisted in SQLite (`is_recalled = 1`).

use anyhow::{Context, Result};
use rusqlite::params;

use crate::models::{MessageStore, StoredMessage};

/// Maximum number of recalled messages returned in a single query.
pub const MAX_RECALLED_QUERY_LIMIT: usize = 500;

impl MessageStore {
    /// Lists recalled messages ordered newest-first, optionally scoped to a single `thread_id`.
    ///
    /// Limits are clamped to `1..=MAX_RECALLED_QUERY_LIMIT` (passing `0` returns an empty list).
    pub fn list_recalled_messages(
        &self,
        thread_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredMessage>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let capped = limit.min(MAX_RECALLED_QUERY_LIMIT) as i64;
        let normalized_tid = thread_id.map(str::trim).filter(|s| !s.is_empty());

        let cols = StoredMessage::SELECT_COLS;
        let rows = if let Some(tid) = normalized_tid {
            let sql = format!(
                "SELECT {cols} FROM messages
                 WHERE is_recalled = 1 AND thread_id = ?1
                 ORDER BY ts DESC, msg_id DESC
                 LIMIT ?2"
            );
            let mut stmt = self
                .conn
                .prepare(&sql)
                .context("prepare list_recalled_messages (thread)")?;
            let iter = stmt.query_map(params![tid, capped], StoredMessage::from_row)?;
            iter.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            let sql = format!(
                "SELECT {cols} FROM messages
                 WHERE is_recalled = 1
                 ORDER BY ts DESC, msg_id DESC
                 LIMIT ?1"
            );
            let mut stmt = self
                .conn
                .prepare(&sql)
                .context("prepare list_recalled_messages (global)")?;
            let iter = stmt.query_map(params![capped], StoredMessage::from_row)?;
            iter.collect::<rusqlite::Result<Vec<_>>>()?
        };
        Ok(rows)
    }

    /// Counts recalled messages, optionally scoped to a single `thread_id`.
    pub fn count_recalled_messages(&self, thread_id: Option<&str>) -> Result<usize> {
        let normalized_tid = thread_id.map(str::trim).filter(|s| !s.is_empty());
        let count: i64 = if let Some(tid) = normalized_tid {
            self.conn
                .query_row(
                    "SELECT COUNT(*) FROM messages WHERE is_recalled = 1 AND thread_id = ?1",
                    params![tid],
                    |r| r.get(0),
                )
                .context("count recalled messages (thread)")?
        } else {
            self.conn
                .query_row(
                    "SELECT COUNT(*) FROM messages WHERE is_recalled = 1",
                    [],
                    |r| r.get(0),
                )
                .context("count recalled messages (global)")?
        };
        Ok(count.max(0) as usize)
    }

    /// Deletes recalled message rows (`is_recalled = 1`), optionally scoped to a single `thread_id`.
    ///
    /// Active (non-recalled) messages are never modified. Returns the number of deleted rows.
    pub fn clear_recalled_messages(&self, thread_id: Option<&str>) -> Result<usize> {
        let normalized_tid = thread_id.map(str::trim).filter(|s| !s.is_empty());
        let deleted = if let Some(tid) = normalized_tid {
            self.conn
                .execute(
                    "DELETE FROM messages WHERE is_recalled = 1 AND thread_id = ?1",
                    params![tid],
                )
                .context("clear recalled messages (thread)")?
        } else {
            self.conn
                .execute("DELETE FROM messages WHERE is_recalled = 1", [])
                .context("clear recalled messages (global)")?
        };
        Ok(deleted)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    fn sample_msg(id: &str, thread_id: &str, ts: i64, is_recalled: bool) -> StoredMessage {
        StoredMessage {
            msg_id: id.into(),
            thread_id: thread_id.into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: format!("msg {id}"),
            msg_type: if is_recalled {
                "chat.undo".into()
            } else {
                "webchat".into()
            },
            ts,
            is_outgoing: false,
            raw_json: "{}".into(),
            is_recalled,
        }
    }

    #[test]
    fn list_and_count_filter_per_thread_and_globally_in_desc_order() {
        let mut store = MessageStore::open_in_memory().unwrap();
        let msgs = vec![
            sample_msg("m1", "t1", 100, false),
            sample_msg("m2", "t1", 200, true),
            sample_msg("m3", "t1", 300, true),
            sample_msg("m4", "t2", 250, true),
            sample_msg("m5", "t2", 400, false),
        ];
        store.upsert_messages_batch(&msgs).unwrap();

        assert_eq!(store.count_recalled_messages(None).unwrap(), 3);
        assert_eq!(store.count_recalled_messages(Some("t1")).unwrap(), 2);
        assert_eq!(store.count_recalled_messages(Some("t2")).unwrap(), 1);
        assert_eq!(store.count_recalled_messages(Some("t3")).unwrap(), 0);

        let all = store.list_recalled_messages(None, 10).unwrap();
        let all_ids: Vec<&str> = all.iter().map(|m| m.msg_id.as_str()).collect();
        assert_eq!(all_ids, vec!["m3", "m4", "m2"]);

        let t1 = store.list_recalled_messages(Some("t1"), 10).unwrap();
        let t1_ids: Vec<&str> = t1.iter().map(|m| m.msg_id.as_str()).collect();
        assert_eq!(t1_ids, vec!["m3", "m2"]);

        assert!(store.list_recalled_messages(None, 0).unwrap().is_empty());
        assert_eq!(store.list_recalled_messages(None, 1).unwrap().len(), 1);
    }

    #[test]
    fn clear_scopes_per_thread_and_globally_without_removing_active_messages() {
        let mut store = MessageStore::open_in_memory().unwrap();
        let msgs = vec![
            sample_msg("a1", "t1", 100, false),
            sample_msg("r1", "t1", 200, true),
            sample_msg("r2", "t2", 300, true),
            sample_msg("a2", "t2", 400, false),
        ];
        store.upsert_messages_batch(&msgs).unwrap();

        assert_eq!(store.clear_recalled_messages(Some("t1")).unwrap(), 1);
        assert_eq!(store.count_recalled_messages(Some("t1")).unwrap(), 0);
        assert_eq!(store.count_recalled_messages(Some("t2")).unwrap(), 1);

        assert_eq!(store.clear_recalled_messages(None).unwrap(), 1);
        assert_eq!(store.count_recalled_messages(None).unwrap(), 0);

        assert_eq!(store.messages_for("t1", 10).unwrap().len(), 1);
        assert_eq!(store.messages_for("t2", 10).unwrap().len(), 1);
    }
}
