use anyhow::Result;
use rusqlite::params;

use super::models::{MessageStore, StoredMessage};

impl MessageStore {
    pub fn upsert_message(&mut self, msg: &StoredMessage) -> Result<bool> {
        let rows = self.conn.execute(
            "INSERT OR IGNORE INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                msg.msg_id,
                msg.thread_id,
                msg.sender_id,
                msg.sender_name,
                msg.text,
                msg.msg_type,
                msg.ts,
                if msg.is_outgoing { 1 } else { 0 },
                msg.raw_json,
            ],
        )?;
        if rows == 0 && !msg.raw_json.is_empty() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort raw_json backfill on duplicate msg_id"
            )]
            let _ = self.conn.execute(
                "UPDATE messages SET raw_json = ?1, msg_type = ?2, text = ?4 WHERE msg_id = ?3",
                params![msg.raw_json, msg.msg_type, msg.msg_id, msg.text],
            );
        }
        Ok(rows > 0)
    }

    pub fn delete_message(&mut self, thread_id: &str, msg_id: &str, ts: i64) -> Result<()> {
        let aliases = if thread_id.is_empty() {
            Vec::new()
        } else {
            vec![thread_id.to_string()]
        };
        self.delete_message_aliases(&aliases, msg_id, ts)
    }

    pub fn delete_message_aliases(
        &mut self,
        aliases: &[String],
        msg_id: &str,
        ts: i64,
    ) -> Result<()> {
        let mut affected_threads: Vec<String> =
            aliases.iter().filter(|a| !a.is_empty()).cloned().collect();

        let tx = self.conn.unchecked_transaction()?;

        let mut deleted_by_id = 0usize;
        if !msg_id.is_empty() {
            {
                let mut stmt =
                    tx.prepare("SELECT DISTINCT thread_id FROM messages WHERE msg_id = ?1")?;
                let owners = stmt.query_map(params![msg_id], |row| row.get::<_, String>(0))?;
                for owner in owners {
                    let tid = owner?;
                    if !tid.is_empty() && !affected_threads.contains(&tid) {
                        affected_threads.push(tid);
                    }
                }
            }
            deleted_by_id =
                tx.execute("DELETE FROM messages WHERE msg_id = ?1", params![msg_id])?;
        }

        if deleted_by_id == 0 && ts > 0 {
            for alias in aliases.iter().filter(|a| !a.is_empty()) {
                if msg_id.is_empty() {
                    tx.execute(
                        "DELETE FROM messages WHERE thread_id = ?1 AND ts = ?2",
                        params![alias, ts],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM messages WHERE thread_id = ?1 AND ts = ?2 AND msg_id = ''",
                        params![alias, ts],
                    )?;
                }
            }
        }

        for tid in &affected_threads {
            if !msg_id.is_empty() {
                if let Ok((unread_json, mention_json)) = tx.query_row(
                    "SELECT unread_ids_json, mention_ids_json FROM threads WHERE thread_id = ?1",
                    params![tid],
                    |row| {
                        Ok((
                            row.get::<_, String>(0).unwrap_or_default(),
                            row.get::<_, String>(1).unwrap_or_default(),
                        ))
                    },
                ) {
                    let filter_json = |raw: &str| -> String {
                        let mut ids: Vec<String> = serde_json::from_str(raw).unwrap_or_default();
                        ids.retain(|id| id != msg_id);
                        serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into())
                    };
                    let new_unread = filter_json(&unread_json);
                    let new_mention = filter_json(&mention_json);
                    tx.execute(
                        "UPDATE threads
                         SET last_ts = COALESCE((SELECT MAX(ts) FROM messages WHERE thread_id = ?1), 0),
                             unread_ids_json = ?2,
                             mention_ids_json = ?3
                         WHERE thread_id = ?1",
                        params![tid, new_unread, new_mention],
                    )?;
                    continue;
                }
            }
            tx.execute(
                "UPDATE threads
                 SET last_ts = COALESCE((SELECT MAX(ts) FROM messages WHERE thread_id = ?1), 0)
                 WHERE thread_id = ?1",
                params![tid],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!("%{}%", q.replace('%', "\\%").replace('_', "\\_"));
        let mut stmt = self.conn.prepare(
            "SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE LOWER(text) LIKE LOWER(?1) ESCAPE '\\'
                OR LOWER(sender_name) LIKE LOWER(?1) ESCAPE '\\'
             ORDER BY ts DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![pattern, limit as i64], |row| {
            let is_outgoing_num: i64 = row.get(7)?;
            Ok(StoredMessage {
                msg_id: row.get(0)?,
                thread_id: row.get(1)?,
                sender_id: row.get(2).unwrap_or_default(),
                sender_name: row.get(3).unwrap_or_default(),
                text: row.get(4).unwrap_or_default(),
                msg_type: row.get(5).unwrap_or_default(),
                ts: row.get(6)?,
                is_outgoing: is_outgoing_num != 0,
                raw_json: row.get(8).unwrap_or_default(),
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Skips local IDs (`out_*`, `{thread}_{ts}`) because the server rejects them as cursors.
    pub fn oldest_msg_id(&self, thread_id: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT msg_id FROM messages
                 WHERE thread_id = ?1 AND msg_id <> '' AND msg_id NOT GLOB '*[^0-9]*'
                 ORDER BY ts ASC LIMIT 1",
                params![thread_id],
                |row| row.get(0),
            )
            .ok()
    }

    pub fn messages_for(&self, thread_id: &str, limit: usize) -> Result<Vec<StoredMessage>> {
        let mut stmt = self.conn.prepare(
            "SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM (
                 SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
                 FROM messages
                 WHERE thread_id = ?1
                 ORDER BY ts DESC
                 LIMIT ?2
             ) ORDER BY ts ASC",
        )?;

        let rows = stmt.query_map(params![thread_id, limit as i64], |row| {
            let is_outgoing_num: i64 = row.get(7)?;
            Ok(StoredMessage {
                msg_id: row.get(0)?,
                thread_id: row.get(1)?,
                sender_id: row.get(2).unwrap_or_default(),
                sender_name: row.get(3).unwrap_or_default(),
                text: row.get(4).unwrap_or_default(),
                msg_type: row.get(5).unwrap_or_default(),
                ts: row.get(6)?,
                is_outgoing: is_outgoing_num != 0,
                raw_json: row.get(8).unwrap_or_default(),
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::messaging::Thread;
    use crate::storage::models::StoredThread;

    #[test]
    fn delete_message_updates_last_ts_cleans_unread_and_protects_same_ts_siblings() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "t1".into(),
                name: "Alice".into(),
                is_group: false,
                last_ts: 2000,
            })
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE threads SET unread_ids_json = ?1, mention_ids_json = ?2 WHERE thread_id = 't1'",
                params![r#"["m1","m2"]"#, r#"["m2"]"#],
            )
            .unwrap();

        for (id, text, ts) in [
            ("m1", "older", 1000),
            ("m2", "newest", 2000),
            ("m3", "same-ts-sibling", 2000),
        ] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "t1".into(),
                    sender_id: "u1".into(),
                    sender_name: "Alice".into(),
                    text: text.into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }

        // Unknown non-empty msg_id must NOT delete siblings that share the same ts
        store.delete_message("t1", "nonexistent", 2000).unwrap();
        assert_eq!(store.messages_for("t1", 10).unwrap().len(), 3);

        // Deleting older message preserves last_ts = 2000
        store.delete_message("t1", "m1", 1000).unwrap();
        assert_eq!(store.all_threads().unwrap()[0].last_ts, 2000);

        // Deleting m2 removes m2 from messages and from SQLite unread/mention JSON, keeping m3
        store.delete_message("t1", "m2", 2000).unwrap();
        let remaining = store.messages_for("t1", 10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].msg_id, "m3");

        let mut hydrated = vec![Thread {
            id: "t1".into(),
            ..Default::default()
        }];
        store.hydrate_threads(&mut hydrated, 10).unwrap();
        assert!(!hydrated[0].unread.unread_ids.contains("m2"));
        assert!(!hydrated[0].unread.mention_ids.contains("m2"));
        assert!(!hydrated[0].unread.unread_ids.contains("m1"));

        // Deleting last remaining message resets last_ts to 0
        store.delete_message("t1", "m3", 2000).unwrap();
        assert_eq!(store.all_threads().unwrap()[0].last_ts, 0);
        assert!(store.messages_for("t1", 10).unwrap().is_empty());
    }

    #[test]
    fn delete_message_empty_msg_id_falls_back_to_thread_and_ts() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "t2".into(),
                name: "Bob".into(),
                is_group: false,
                last_ts: 3000,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: String::new(),
                thread_id: "t2".into(),
                sender_id: "0".into(),
                sender_name: "Me".into(),
                text: "local only".into(),
                msg_type: "chat.text".into(),
                ts: 3000,
                is_outgoing: true,
                raw_json: String::new(),
            })
            .unwrap();

        store.delete_message("t2", "", 3000).unwrap();
        assert!(store.messages_for("t2", 10).unwrap().is_empty());
        assert_eq!(store.all_threads().unwrap()[0].last_ts, 0);
    }
}
