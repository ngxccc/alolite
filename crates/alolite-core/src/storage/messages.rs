use anyhow::Result;
use rusqlite::params;

use super::models::{MessageStore, StoredMessage};
use crate::common::strip_vn_diacritics;

impl MessageStore {
    pub fn upsert_message(&mut self, msg: &StoredMessage) -> Result<bool> {
        let text_folded = strip_vn_diacritics(&msg.text);
        let sender_name_folded = strip_vn_diacritics(&msg.sender_name);
        let rows = self.conn.execute(
            "INSERT OR IGNORE INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json, text_folded, sender_name_folded)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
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
                text_folded,
                sender_name_folded,
            ],
        )?;
        if rows == 0 && !msg.raw_json.is_empty() {
            self.conn.execute(
                "UPDATE messages
                 SET raw_json = ?1, msg_type = ?2, text = ?4, text_folded = ?5, sender_name = ?6, sender_name_folded = ?7
                 WHERE msg_id = ?3",
                params![
                    msg.raw_json,
                    msg.msg_type,
                    msg.msg_id,
                    msg.text,
                    text_folded,
                    msg.sender_name,
                    sender_name_folded,
                ],
            )?;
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
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(match_expr) = build_fts5_match_query(query) else {
            return Ok(Vec::new());
        };
        let sql_limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT m.msg_id, m.thread_id, m.sender_id, m.sender_name, m.text, m.msg_type, m.ts, m.is_outgoing, m.raw_json
             FROM messages_fts
             JOIN messages m ON m.rowid = messages_fts.rowid
             WHERE messages_fts MATCH ?1
             ORDER BY m.ts DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![match_expr, sql_limit], |row| {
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

fn build_fts5_match_query(query: &str) -> Option<String> {
    let folded = strip_vn_diacritics(query);
    let mut terms = Vec::new();
    for raw_tok in folded.split_whitespace() {
        let cleaned: String = raw_tok
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        for part in cleaned.split_whitespace() {
            if !part.is_empty() {
                terms.push(format!("\"{part}\"*"));
            }
        }
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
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

    #[test]
    fn fts5_search_folds_vietnamese_diacritics_and_handles_special_syntax() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "vn1".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Đặng Minh Ngọc".into(),
                text: "Họp dự án đặc biệt lúc 9h".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: String::new(),
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "vn2".into(),
                thread_id: "t1".into(),
                sender_id: "u2".into(),
                sender_name: "Trần An".into(),
                text: "Kiểm tra OR (AND) foo-bar".into(),
                msg_type: "chat.text".into(),
                ts: 2000,
                is_outgoing: true,
                raw_json: String::new(),
            })
            .unwrap();

        // Unaccented + d-stroke search
        assert_eq!(
            store.search_messages("du an dac biet", 10).unwrap().len(),
            1
        );
        assert_eq!(store.search_messages("ĐẶC BIỆT", 10).unwrap().len(), 1);
        // Sender name folded search
        assert_eq!(
            store.search_messages("dang minh ngoc", 10).unwrap().len(),
            1
        );
        // FTS5 operator / punctuation safety
        assert_eq!(
            store
                .search_messages("OR (AND) \"foo-bar\"", 10)
                .unwrap()
                .len(),
            1
        );
        assert!(store.search_messages("!!! ??? ***", 10).unwrap().is_empty());
        // NFD decomposed query matches NFC stored message
        assert_eq!(
            store
                .search_messages("ho\u{0323}p du\u{031b}\u{0323} a\u{0301}n", 10)
                .unwrap()
                .len(),
            1
        );
        // Prefix & FTS5 special operators (NOT, NEAR, col:term)
        assert_eq!(store.search_messages("dac bi", 10).unwrap().len(), 1);
        assert!(store
            .search_messages("NOT NEAR text:hop", 10)
            .unwrap()
            .is_empty());
        // LIMIT 0 short-circuit and unbounded limit safety
        assert!(store.search_messages("hop", 0).unwrap().is_empty());
        assert_eq!(store.search_messages("hop", usize::MAX).unwrap().len(), 1);

        // Verify EXPLAIN QUERY PLAN uses messages_fts virtual table index
        let plan: String = store
            .conn
            .query_row(
                "EXPLAIN QUERY PLAN
                 SELECT m.msg_id FROM messages_fts
                 JOIN messages m ON m.rowid = messages_fts.rowid
                 WHERE messages_fts MATCH ?1
                 ORDER BY m.ts DESC LIMIT 10",
                params!["\"hop\"*"],
                |r| r.get(3),
            )
            .unwrap();
        assert!(
            plan.contains("messages_fts"),
            "expected FTS5 index scan in query plan, got: {plan}"
        );
    }

    #[test]
    fn fts5_search_orders_by_ts_desc_and_respects_limit() {
        let mut store = MessageStore::open(":memory:").unwrap();
        for (id, ts) in [("m1", 1000), ("m2", 3000), ("m3", 2000)] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "t1".into(),
                    sender_id: "u1".into(),
                    sender_name: "An".into(),
                    text: "Tin nhắn mẫu".into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }
        let hits = store.search_messages("tin nhan mau", 2).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].msg_id, "m2");
        assert_eq!(hits[1].msg_id, "m3");
    }

    #[test]
    fn fts5_syncs_with_insert_update_delete_and_delete_thread() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "t1".into(),
                name: "Nhóm".into(),
                is_group: true,
                last_ts: 2000,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m1".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Lê Dũng".into(),
                text: "Nội dung cũ".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: r#"{"v":1}"#.into(),
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m2".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Lê Dũng".into(),
                text: "Tin nhắn thứ hai".into(),
                msg_type: "chat.text".into(),
                ts: 2000,
                is_outgoing: false,
                raw_json: String::new(),
            })
            .unwrap();

        // Update via duplicate msg_id with non-empty raw_json updates FTS index
        store
            .upsert_message(&StoredMessage {
                msg_id: "m1".into(),
                thread_id: "t1".into(),
                sender_id: "u1".into(),
                sender_name: "Lê Dũng".into(),
                text: "Nội dung mới cập nhật".into(),
                msg_type: "chat.text".into(),
                ts: 1000,
                is_outgoing: false,
                raw_json: r#"{"v":2}"#.into(),
            })
            .unwrap();
        assert!(store.search_messages("noi dung cu", 10).unwrap().is_empty());
        assert_eq!(store.search_messages("moi cap nhat", 10).unwrap().len(), 1);

        // Delete single message removes from FTS
        store.delete_message("t1", "m1", 1000).unwrap();
        assert!(store
            .search_messages("moi cap nhat", 10)
            .unwrap()
            .is_empty());

        // Delete thread removes remaining messages from FTS
        store.delete_thread("t1").unwrap();
        assert!(store.search_messages("thu hai", 10).unwrap().is_empty());
    }

    #[test]
    fn fts5_migration_v2_to_v3_backfills_existing_messages() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("v2_legacy.db");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE messages (
                    msg_id TEXT PRIMARY KEY,
                    thread_id TEXT NOT NULL,
                    sender_id TEXT,
                    sender_name TEXT,
                    text TEXT,
                    msg_type TEXT,
                    ts INTEGER,
                    is_outgoing INTEGER,
                    raw_json TEXT
                );
                CREATE TABLE threads (
                    thread_id TEXT PRIMARY KEY,
                    name TEXT,
                    is_group INTEGER,
                    last_ts INTEGER
                );
                INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
                VALUES ('old1', 't1', 'u1', 'Phạm Đức', 'Dữ liệu lịch sử tiếng Việt', 'chat.text', 1234, 0, '');
                INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
                VALUES ('old_null', 't1', 'u1', NULL, NULL, 'chat.text', 1235, 0, '');
                PRAGMA user_version = 2;",
            )
            .unwrap();
        }

        let store = MessageStore::open_unencrypted_rw_for_test(&db_path).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 3);
        let hits = store
            .search_messages("du lieu lich su tieng viet", 10)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].msg_id, "old1");
    }

    #[test]
    fn fts5_search_p95_under_10ms_on_100k_messages() {
        let mut store = MessageStore::open(":memory:").unwrap();
        let tx = store.conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json, text_folded, sender_name_folded)
                     VALUES (?1, 't_bench', 'u1', ?2, ?3, 'chat.text', ?4, 0, '', ?5, ?6)",
                )
                .unwrap();
            for i in 0..100_000i64 {
                let (sender, text) = if i % 5000 == 0 {
                    (
                        "Đỗ Minh Quân",
                        "Báo cáo tổng kết quý bốn đặc biệt quan trọng",
                    )
                } else {
                    (
                        "Nguyễn Văn A",
                        "Tin nhắn trao đổi công việc hàng ngày bình thường",
                    )
                };
                let sf = strip_vn_diacritics(sender);
                let tf = strip_vn_diacritics(text);
                stmt.execute(params![
                    format!("b_{i}"),
                    sender,
                    text,
                    1_700_000_000_000 + i,
                    tf,
                    sf
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();

        let mut latencies_ms = Vec::with_capacity(20);
        for _ in 0..20 {
            let start = std::time::Instant::now();
            let hits = store
                .search_messages("tong ket quy bon dac biet", 50)
                .unwrap();
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(hits.len(), 20);
            latencies_ms.push(elapsed_ms);
        }
        latencies_ms.sort_by(|a, b| a.total_cmp(b));
        let p95 = latencies_ms[(latencies_ms.len() * 95) / 100 - 1];
        assert!(
            p95 < 10.0,
            "expected FTS5 p95 < 10 ms on 100k rows, got {p95:.3} ms"
        );
    }
}
