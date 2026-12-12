use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension};

use super::models::MessageStore;
use alolite_protocol::business::{QuickMessageItem, QuickMessagesSnapshot};

pub const QUICK_MESSAGES_VERSION_STATE_KEY: &str = "quick_messages_version";
pub const QUICK_MESSAGES_CURSOR_STATE_KEY: &str = "quick_messages_cursor";
pub const DEFAULT_QUICK_MESSAGES_LIMIT: usize = 500;

const SELECT_QUICK_MESSAGES_SQL: &str = "SELECT id, keyword, title, message_params, msg_type,
        media_json, raw_json, created_ts, updated_ts
    FROM quick_messages
    ORDER BY keyword COLLATE NOCASE ASC, id ASC
    LIMIT ?1";

const UPSERT_QUICK_MESSAGE_SQL: &str = "INSERT INTO quick_messages (
        id, keyword, title, message_params, msg_type,
        media_json, raw_json, created_ts, updated_ts
    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
    ON CONFLICT(id) DO UPDATE SET
        keyword = excluded.keyword,
        title = excluded.title,
        message_params = excluded.message_params,
        msg_type = excluded.msg_type,
        media_json = excluded.media_json,
        raw_json = excluded.raw_json,
        created_ts = excluded.created_ts,
        updated_ts = excluded.updated_ts";

const UPSERT_SYNC_STATE_SQL: &str = "INSERT INTO sync_state (key, value)
    VALUES (?1, ?2)
    ON CONFLICT(key) DO UPDATE SET value = excluded.value";

fn read_sync_state_i64(conn: &rusqlite::Connection, key: &str) -> Result<i64> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM sync_state WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .with_context(|| format!("read sync_state key {key}"))?;
    Ok(raw.and_then(|s| s.parse::<i64>().ok()).unwrap_or(0))
}

fn write_sync_state_i64(conn: &rusqlite::Connection, key: &str, value: i64) -> Result<()> {
    conn.execute(UPSERT_SYNC_STATE_SQL, params![key, value.to_string()])
        .with_context(|| format!("write sync_state key {key}"))?;
    Ok(())
}

impl MessageStore {
    pub fn load_quick_messages_snapshot(&self) -> Result<QuickMessagesSnapshot> {
        let limit_i64 = i64::try_from(DEFAULT_QUICK_MESSAGES_LIMIT).unwrap_or(500);
        let mut stmt = self.conn.prepare(SELECT_QUICK_MESSAGES_SQL)?;
        let rows = stmt.query_map(params![limit_i64], |r| {
            let id: i64 = r.get(0)?;
            let keyword: String = r.get(1)?;
            let title: String = r.get(2)?;
            let message_params: String = r.get(3)?;
            let msg_type: i32 = r.get(4)?;
            let media_json: Option<String> = r.get(5)?;
            let raw_json: String = r.get(6)?;
            let created_ts: i64 = r.get(7)?;
            let updated_ts: i64 = r.get(8)?;
            Ok(QuickMessageItem {
                id,
                keyword,
                title,
                message_params: (!message_params.is_empty()).then_some(message_params),
                msg_type,
                media_json,
                raw_json,
                created_ts,
                updated_ts,
            })
        })?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        let version = read_sync_state_i64(&self.conn, QUICK_MESSAGES_VERSION_STATE_KEY)?;
        let cursor = read_sync_state_i64(&self.conn, QUICK_MESSAGES_CURSOR_STATE_KEY)?;
        Ok(QuickMessagesSnapshot {
            items,
            version,
            cursor,
        })
    }

    pub fn replace_quick_messages_snapshot(
        &mut self,
        snapshot: &QuickMessagesSnapshot,
    ) -> Result<()> {
        self.with_immediate_tx(|store| {
            store.conn.execute("DELETE FROM quick_messages", [])?;
            let mut stmt = store.conn.prepare(UPSERT_QUICK_MESSAGE_SQL)?;
            for item in &snapshot.items {
                stmt.execute(params![
                    item.id,
                    item.keyword,
                    item.title,
                    item.message_params.as_deref().unwrap_or(""),
                    item.msg_type,
                    item.media_json.as_deref(),
                    item.raw_json,
                    item.created_ts,
                    item.updated_ts,
                ])?;
            }
            drop(stmt);
            write_sync_state_i64(
                &store.conn,
                QUICK_MESSAGES_VERSION_STATE_KEY,
                snapshot.version,
            )?;
            write_sync_state_i64(
                &store.conn,
                QUICK_MESSAGES_CURSOR_STATE_KEY,
                snapshot.cursor,
            )?;
            Ok(())
        })
    }

    pub fn upsert_quick_message_item(
        &mut self,
        item: &QuickMessageItem,
        version: Option<i64>,
    ) -> Result<()> {
        self.with_immediate_tx(|store| {
            store.conn.execute(
                UPSERT_QUICK_MESSAGE_SQL,
                params![
                    item.id,
                    item.keyword,
                    item.title,
                    item.message_params.as_deref().unwrap_or(""),
                    item.msg_type,
                    item.media_json.as_deref(),
                    item.raw_json,
                    item.created_ts,
                    item.updated_ts,
                ],
            )?;
            if let Some(ver) = version {
                write_sync_state_i64(&store.conn, QUICK_MESSAGES_VERSION_STATE_KEY, ver)?;
            }
            Ok(())
        })
    }

    pub fn delete_quick_message_items(
        &mut self,
        item_ids: &[i64],
        version: Option<i64>,
    ) -> Result<()> {
        self.with_immediate_tx(|store| {
            let mut stmt = store
                .conn
                .prepare("DELETE FROM quick_messages WHERE id = ?1")?;
            for &id in item_ids {
                stmt.execute(params![id])?;
            }
            drop(stmt);
            if let Some(ver) = version {
                write_sync_state_i64(&store.conn, QUICK_MESSAGES_VERSION_STATE_KEY, ver)?;
            }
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
    use super::*;

    fn sample_item(id: i64, keyword: &str, title: &str, media: Option<&str>) -> QuickMessageItem {
        QuickMessageItem {
            id,
            keyword: keyword.to_string(),
            title: title.to_string(),
            message_params: Some("p".to_string()),
            msg_type: if media.is_some() { 1 } else { 0 },
            media_json: media.map(str::to_string),
            raw_json: format!(r#"{{"id":{id},"keyword":"{keyword}"}}"#),
            created_ts: 1000 + id,
            updated_ts: 2000 + id,
        }
    }

    #[test]
    fn quick_messages_replace_upsert_delete_and_version_cursor_persist_atomically() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let empty = store.load_quick_messages_snapshot().unwrap();
        assert!(empty.items.is_empty());
        assert_eq!(empty.version, 0);

        let initial = QuickMessagesSnapshot {
            items: vec![
                sample_item(2, "zebra", "Z", None),
                sample_item(1, "Alpha", "A", Some(r#"{"items":[{"photoId":7}]}"#)),
            ],
            version: 5,
            cursor: 2,
        };
        store.replace_quick_messages_snapshot(&initial).unwrap();

        let loaded = store.load_quick_messages_snapshot().unwrap();
        assert_eq!(loaded.version, 5);
        assert_eq!(loaded.cursor, 2);
        assert_eq!(loaded.items.len(), 2);
        assert_eq!(loaded.items[0].id, 1);
        assert_eq!(
            loaded.items[0].media_json.as_deref(),
            Some(r#"{"items":[{"photoId":7}]}"#)
        );
        assert_eq!(loaded.items[0].raw_json, r#"{"id":1,"keyword":"Alpha"}"#);
        assert_eq!(loaded.items[1].id, 2);

        let updated = sample_item(
            1,
            "Alpha",
            "A updated",
            Some(r#"{"items":[{"photoId":7}]}"#),
        );
        store.upsert_quick_message_item(&updated, Some(6)).unwrap();
        let after_upsert = store.load_quick_messages_snapshot().unwrap();
        assert_eq!(after_upsert.version, 6);
        assert_eq!(after_upsert.items[0].title, "A updated");

        store.delete_quick_message_items(&[2], Some(7)).unwrap();
        let after_delete = store.load_quick_messages_snapshot().unwrap();
        assert_eq!(after_delete.version, 7);
        assert_eq!(after_delete.items.len(), 1);
        assert_eq!(after_delete.items[0].id, 1);

        // Full empty replace clears all rows when server deletes the last item.
        store
            .replace_quick_messages_snapshot(&QuickMessagesSnapshot {
                items: Vec::new(),
                version: 8,
                cursor: 0,
            })
            .unwrap();
        let cleared = store.load_quick_messages_snapshot().unwrap();
        assert!(cleared.items.is_empty());
        assert_eq!(cleared.version, 8);
    }
}
