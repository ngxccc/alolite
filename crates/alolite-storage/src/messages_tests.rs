
use super::*;
use crate::models::StoredThread;
use alolite_protocol::messaging::Thread;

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
                is_recalled: false,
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
            is_recalled: false,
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
            is_recalled: false,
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
            is_recalled: false,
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
                is_recalled: false,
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
            is_recalled: false,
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
            is_recalled: false,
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
            is_recalled: false,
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
    assert_eq!(ver, crate::CURRENT_SCHEMA_VERSION);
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

#[test]
fn messages_page_paginates_full_history_with_same_ts_tie_breaking() {
    let mut store = MessageStore::open(":memory:").unwrap();
    let rows = [
        ("m01", 1000),
        ("m02", 2000),
        ("m03", 2000),
        ("m04", 2000),
        ("m05", 3000),
        ("m06", 4000),
        ("m07", 5000),
    ];
    for (id, ts) in rows {
        store
            .upsert_message(&StoredMessage {
                msg_id: id.into(),
                thread_id: "t-page".into(),
                sender_id: "u1".into(),
                sender_name: "Alice".into(),
                text: format!("msg {id}"),
                msg_type: "chat.text".into(),
                ts,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    }
    // Unrelated thread must not bleed into pages
    store
        .upsert_message(&StoredMessage {
            msg_id: "other-1".into(),
            thread_id: "t-other".into(),
            sender_id: "u2".into(),
            sender_name: "Bob".into(),
            text: "other".into(),
            msg_type: "chat.text".into(),
            ts: 2500,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        })
        .unwrap();

    let p1 = store.messages_page("t-page", None, 3).unwrap();
    assert_eq!(
        p1.messages
            .iter()
            .map(|m| m.msg_id.as_str())
            .collect::<Vec<_>>(),
        vec!["m05", "m06", "m07"]
    );
    assert!(p1.has_more);
    assert_eq!(
        p1.next_cursor,
        Some(MessageCursor {
            before_ts: 3000,
            before_msg_id: Some("m05".into()),
        })
    );

    let p2 = store
        .messages_page("t-page", p1.next_cursor.as_ref(), 2)
        .unwrap();
    assert_eq!(
        p2.messages
            .iter()
            .map(|m| m.msg_id.as_str())
            .collect::<Vec<_>>(),
        vec!["m03", "m04"]
    );
    assert!(p2.has_more);
    assert_eq!(
        p2.next_cursor,
        Some(MessageCursor {
            before_ts: 2000,
            before_msg_id: Some("m03".into()),
        })
    );

    let p3 = store
        .messages_page("t-page", p2.next_cursor.as_ref(), 3)
        .unwrap();
    assert_eq!(
        p3.messages
            .iter()
            .map(|m| m.msg_id.as_str())
            .collect::<Vec<_>>(),
        vec!["m01", "m02"]
    );
    assert!(!p3.has_more);
    assert_eq!(p3.next_cursor, None);
}

#[test]
fn messages_page_ts_only_cursor_and_edge_cases() {
    let mut store = MessageStore::open(":memory:").unwrap();
    for (id, ts) in [("m1", 1000), ("m2", 2000), ("m3", 3000)] {
        store
            .upsert_message(&StoredMessage {
                msg_id: id.into(),
                thread_id: "t-ts".into(),
                sender_id: "u1".into(),
                sender_name: "Alice".into(),
                text: id.into(),
                msg_type: "chat.text".into(),
                ts,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    }

    let page = store.messages_before("t-ts", 3000, None, 10).unwrap();
    assert_eq!(
        page.messages
            .iter()
            .map(|m| m.msg_id.as_str())
            .collect::<Vec<_>>(),
        vec!["m1", "m2"]
    );
    assert!(!page.has_more);
    assert_eq!(page.next_cursor, None);

    let zero = store.messages_page("t-ts", None, 0).unwrap();
    assert!(zero.messages.is_empty());
    assert!(!zero.has_more);
    assert_eq!(zero.next_cursor, None);

    let missing = store.messages_page("t-missing", None, 50).unwrap();
    assert!(missing.messages.is_empty());
    assert!(!missing.has_more);
    assert_eq!(missing.next_cursor, None);
}

#[test]
fn messages_page_query_plan_uses_composite_index_without_temp_btree() {
    let store = MessageStore::open(":memory:").unwrap();
    let queries = [
            "EXPLAIN QUERY PLAN
             SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE thread_id = 't1'
             ORDER BY ts DESC, msg_id DESC
             LIMIT 51",
            "EXPLAIN QUERY PLAN
             SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE thread_id = 't1' AND ts < 5000
             ORDER BY ts DESC, msg_id DESC
             LIMIT 51",
            "EXPLAIN QUERY PLAN
             SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE thread_id = 't1' AND (ts, msg_id) < (5000, 'm500')
             ORDER BY ts DESC, msg_id DESC
             LIMIT 51",
        ];

    for sql in queries {
        let mut stmt = store.conn.prepare(sql).unwrap();
        let details: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let joined = details.join(" | ");
        assert!(
            joined.contains("idx_messages_thread_ts_id"),
            "expected idx_messages_thread_ts_id in plan, got: {joined}"
        );
        assert!(
            !joined.to_ascii_uppercase().contains("TEMP B-TREE"),
            "unexpected TEMP B-TREE in plan: {joined}"
        );
        assert!(
            !joined.to_ascii_uppercase().contains("SCAN MESSAGES"),
            "unexpected full table scan in plan: {joined}"
        );
    }
}

#[test]
fn test_insert_twice_returns_false() {
    let mut store = MessageStore::open(":memory:").unwrap();
    let msg = StoredMessage {
        msg_id: "m_1001".into(),
        thread_id: "thread_1".into(),
        sender_id: "u_1".into(),
        sender_name: "Alice".into(),
        text: "Hello".into(),
        msg_type: "chat.text".into(),
        ts: 1700000000,
        is_outgoing: false,
        raw_json: String::new(),
        is_recalled: false,
    };

    assert!(store.upsert_message(&msg).unwrap());
    assert!(!store.upsert_message(&msg).unwrap()); // (INV-4)

    let loaded = store.messages_for("thread_1", 10).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].text, "Hello");
}

#[test]
fn test_messages_for_returns_ordered_rows() {
    let mut store = MessageStore::open(":memory:").unwrap();
    for i in 1..=5 {
        store
            .upsert_message(&StoredMessage {
                msg_id: format!("m_{i}"),
                thread_id: "t_test".into(),
                sender_id: "u_1".into(),
                sender_name: "Alice".into(),
                text: format!("msg {i}"),
                msg_type: "chat.text".into(),
                ts: 1000 + i,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    }

    let loaded = store.messages_for("t_test", 3).unwrap();
    assert_eq!(loaded.len(), 3);
    assert_eq!(loaded[0].msg_id, "m_3");
    assert_eq!(loaded[1].msg_id, "m_4");
    assert_eq!(loaded[2].msg_id, "m_5");
}

#[test]
fn oldest_msg_id_skips_local_ids_and_last_ts_never_goes_back() {
    let mut store = MessageStore::open(":memory:").unwrap();

    let thread_id = "t_oldest_order";
    let msgs = [
        ("out_client_001", 1000_i64),
        ("1002", 1002),
        ("1005", 1005),
        ("t_oldest_order_1003", 1003),
        ("1001", 1001),
    ];
    for (id, ts) in msgs {
        store
            .upsert_message(&StoredMessage {
                msg_id: id.into(),
                thread_id: thread_id.into(),
                sender_id: "u_1".into(),
                sender_name: "User".into(),
                text: "t".into(),
                msg_type: "chat.text".into(),
                ts,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    }

    assert_eq!(store.oldest_msg_id(thread_id).as_deref(), Some("1001"));

    store
        .upsert_thread(&StoredThread {
            thread_id: thread_id.into(),
            name: "Topic".into(),
            is_group: false,
            last_ts: 5000,
        })
        .unwrap();

    store
        .upsert_thread(&StoredThread {
            thread_id: thread_id.into(),
            name: "Topic Renamed".into(),
            is_group: false,
            last_ts: 2000,
        })
        .unwrap();

    let all = store.all_threads().unwrap();
    let loaded = all.iter().find(|t| t.thread_id == thread_id).unwrap();
    assert_eq!(loaded.name, "Topic Renamed");
    assert_eq!(loaded.last_ts, 5000);
}

#[test]
fn delete_thread_and_search_messages_work() {
    let mut store = MessageStore::open(":memory:").unwrap();
    let t = StoredThread {
        thread_id: "t_del".into(),
        name: "Hội thoại xóa".into(),
        is_group: false,
        last_ts: 1000,
    };
    store.upsert_thread(&t).unwrap();
    store
        .upsert_message(&StoredMessage {
            msg_id: "m_del_1".into(),
            thread_id: "t_del".into(),
            sender_id: "u_1".into(),
            sender_name: "Ngọc".into(),
            text: "Cần tìm kiếm keyword đặc biệt".into(),
            msg_type: "chat.text".into(),
            ts: 1000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        })
        .unwrap();

    let hits = store.search_messages("keyword đặc biệt", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].msg_id, "m_del_1");

    let name_hits = store.search_messages("ngọc", 10).unwrap();
    assert_eq!(name_hits.len(), 1);

    store.delete_thread("t_del").unwrap();
    assert!(store.messages_for("t_del", 10).unwrap().is_empty());
    assert!(!store
        .all_threads()
        .unwrap()
        .iter()
        .any(|th| th.thread_id == "t_del"));
    assert!(store
        .search_messages("keyword đặc biệt", 10)
        .unwrap()
        .is_empty());
}

#[test]
fn batch_upsert_is_idempotent_and_refreshes_raw_json_inv4() {
    let mut store = MessageStore::open_in_memory().unwrap();
    let threads = vec![StoredThread {
        thread_id: "t_batch".into(),
        name: "Batch".into(),
        is_group: false,
        last_ts: 2000,
    }];
    let initial = vec![
        StoredMessage {
            msg_id: "bm_1".into(),
            thread_id: "t_batch".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: "first".into(),
            msg_type: "chat.text".into(),
            ts: 1000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        },
        StoredMessage {
            msg_id: "bm_2".into(),
            thread_id: "t_batch".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: "second".into(),
            msg_type: "chat.text".into(),
            ts: 2000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        },
    ];

    assert_eq!(
        store
            .batch_upsert_threads_and_messages(&threads, &initial)
            .unwrap(),
        2
    );
    assert_eq!(store.message_count().unwrap(), 2);

    // Re-delivery with non-empty raw_json updates metadata without inserting duplicates (INV-4).
    let updated = vec![StoredMessage {
        raw_json: r#"{"client_message_id":"cli_bm1"}"#.into(),
        ..initial[0].clone()
    }];
    assert_eq!(
        store
            .batch_upsert_threads_and_messages(&[], &updated)
            .unwrap(),
        0
    );
    assert_eq!(store.message_count().unwrap(), 2);
    let loaded = store.messages_for("t_batch", 10).unwrap();
    assert_eq!(loaded[0].client_message_id().as_deref(), Some("cli_bm1"));
}

#[test]
fn upsert_messages_batch_is_idempotent_and_skips_identical_updates_inv4() {
    let mut store = MessageStore::open_in_memory().unwrap();
    assert_eq!(store.upsert_messages_batch(&[]).unwrap(), 0);

    let batch = vec![
        StoredMessage {
            msg_id: "ub_1".into(),
            thread_id: "t_ub".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: "Xin chào".into(),
            msg_type: "chat.text".into(),
            ts: 1000,
            is_outgoing: false,
            raw_json: r#"{"v":1}"#.into(),
            is_recalled: false,
        },
        StoredMessage {
            msg_id: "ub_2".into(),
            thread_id: "t_ub".into(),
            sender_id: "u2".into(),
            sender_name: "Bob".into(),
            text: "Thứ hai".into(),
            msg_type: "chat.text".into(),
            ts: 2000,
            is_outgoing: true,
            raw_json: r#"{"v":1}"#.into(),
            is_recalled: false,
        },
    ];

    assert_eq!(store.upsert_messages_batch(&batch).unwrap(), 2);
    assert_eq!(store.message_count().unwrap(), 2);

    // Re-delivering identical rows with non-empty raw_json must not duplicate or trigger UPDATE writes (INV-4).
    let changes_before = store.conn.total_changes();
    assert_eq!(store.upsert_messages_batch(&batch).unwrap(), 0);
    assert_eq!(store.conn.total_changes(), changes_before);
    assert_eq!(store.message_count().unwrap(), 2);

    // Changing text or raw_json updates the existing row and FTS5 index without duplicating.
    let mut modified = batch[0].clone();
    modified.text = "Nội dung cập nhật".into();
    modified.raw_json = r#"{"v":2}"#.into();
    assert_eq!(store.upsert_messages_batch(&[modified]).unwrap(), 0);
    assert!(store.conn.total_changes() > changes_before);
    assert_eq!(store.message_count().unwrap(), 2);
    assert_eq!(store.search_messages("cap nhat", 10).unwrap().len(), 1);
    assert!(store.search_messages("xin chao", 10).unwrap().is_empty());
}

#[test]
fn upsert_messages_batch_rolls_back_atomically_on_error() {
    let mut store = MessageStore::open_in_memory().unwrap();
    store
        .conn
        .execute_batch(
            "CREATE TRIGGER fail_on_poison_msg
                 BEFORE INSERT ON messages
                 WHEN NEW.msg_id = 'poison_3'
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated mid-batch failure');
                 END;",
        )
        .unwrap();

    let batch: Vec<StoredMessage> = (1..=5)
        .map(|i| StoredMessage {
            msg_id: if i == 3 {
                "poison_3".into()
            } else {
                format!("atomic_{i}")
            },
            thread_id: "t_atomic".into(),
            sender_id: "u1".into(),
            sender_name: "Alice".into(),
            text: format!("msg {i}"),
            msg_type: "chat.text".into(),
            ts: i * 1000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        })
        .collect();

    let err = store.upsert_messages_batch(&batch).unwrap_err();
    assert!(err.to_string().contains("simulated mid-batch failure"));
    assert!(store.is_autocommit());
    assert_eq!(store.message_count().unwrap(), 0);
}

#[test]
fn recall_overwrite_and_preserve_modes_handle_plain_text_and_resync() {
    let mut store = MessageStore::open(":memory:").unwrap();
    let orig_a = StoredMessage {
        msg_id: "m_overwrite".into(),
        thread_id: "t1".into(),
        sender_id: "u1".into(),
        sender_name: "Alice".into(),
        text: "Bi mat can thu hoi".into(),
        msg_type: "chat.text".into(),
        ts: 1_000,
        is_outgoing: false,
        raw_json: String::new(),
        is_recalled: false,
    };
    let orig_b = StoredMessage {
        msg_id: "m_preserve".into(),
        thread_id: "t1".into(),
        sender_id: "u1".into(),
        sender_name: "Alice".into(),
        text: "Tin nhan giu lai cuc bo".into(),
        msg_type: "chat.text".into(),
        ts: 2_000,
        is_outgoing: false,
        raw_json: r#"{"link_url":"https://example.com/a.jpg"}"#.into(),
        is_recalled: false,
    };
    assert!(store.upsert_message(&orig_a).unwrap());
    assert!(store.upsert_message(&orig_b).unwrap());

    // QC-1: Default Overwrite mode updates even plain-text rows with empty raw_json.
    let recall_a = StoredMessage {
        msg_id: "m_overwrite".into(),
        thread_id: "t1".into(),
        sender_id: "u1".into(),
        sender_name: "Alice".into(),
        text: RECALLED_PLACEHOLDER.into(),
        msg_type: "chat.undo".into(),
        ts: 1_500,
        is_outgoing: false,
        raw_json: String::new(),
        is_recalled: true,
    };
    assert!(!store
        .upsert_message_with_policy(&recall_a, RecallPolicy::Overwrite)
        .unwrap());

    // QC-2 & QC-3: Preserve mode retains original text, raw_json, and ts across resync (INV-4, INV-R1, INV-R2).
    let recall_b = StoredMessage {
        msg_id: "m_preserve".into(),
        thread_id: "t1".into(),
        sender_id: "u1".into(),
        sender_name: "Alice".into(),
        text: RECALLED_PLACEHOLDER.into(),
        msg_type: "chat.undo".into(),
        ts: 2_500,
        is_outgoing: false,
        raw_json: String::new(),
        is_recalled: true,
    };
    assert!(!store
        .upsert_message_with_policy(&recall_b, RecallPolicy::Preserve)
        .unwrap());
    // Re-delivering the recall stub is idempotent and preserves content.
    assert!(!store
        .upsert_message_with_policy(&recall_b, RecallPolicy::Preserve)
        .unwrap());

    let msgs = store.messages_for("t1", 10).unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].msg_id, "m_overwrite");
    assert!(msgs[0].is_recalled);
    assert_eq!(msgs[0].text, RECALLED_PLACEHOLDER);
    assert_eq!(msgs[0].msg_type, "chat.undo");
    assert_eq!(msgs[0].ts, 1_000);

    assert_eq!(msgs[1].msg_id, "m_preserve");
    assert!(msgs[1].is_recalled);
    assert_eq!(msgs[1].text, "Tin nhan giu lai cuc bo");
    assert_eq!(
        msgs[1].raw_json,
        r#"{"link_url":"https://example.com/a.jpg"}"#
    );
    assert_eq!(msgs[1].ts, 2_000);

    // QC-4: FTS5 search gates recalled rows on include_recalled (INV-R3).
    assert!(store
        .search_messages_filtered("giu lai cuc bo", 10, false)
        .unwrap()
        .is_empty());
    let hits = store
        .search_messages_filtered("giu lai cuc bo", 10, true)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].is_recalled);
}

#[test]
fn mark_message_recalled_respects_policy_for_self_recall() {
    let mut store = MessageStore::open(":memory:").unwrap();
    let msg = StoredMessage {
        msg_id: "m_self".into(),
        thread_id: "t1".into(),
        sender_id: "0".into(),
        sender_name: "Me".into(),
        text: "Tu thu hoi".into(),
        msg_type: "chat.text".into(),
        ts: 3_000,
        is_outgoing: true,
        raw_json: String::new(),
        is_recalled: false,
    };
    store.upsert_message(&msg).unwrap();

    let updated = store
        .mark_message_recalled(&["t1".into()], "m_self", 3_000, RecallPolicy::Preserve)
        .unwrap();
    assert_eq!(updated, 1);
    let stored = &store.messages_for("t1", 10).unwrap()[0];
    assert!(stored.is_recalled);
    assert_eq!(stored.text, "Tu thu hoi");

    // Overwrite policy replaces content with placeholder.
    let updated_ow = store
        .mark_message_recalled(&["t1".into()], "m_self", 3_000, RecallPolicy::Overwrite)
        .unwrap();
    assert_eq!(updated_ow, 1);
    let stored_ow = &store.messages_for("t1", 10).unwrap()[0];
    assert!(stored_ow.is_recalled);
    assert_eq!(stored_ow.text, RECALLED_PLACEHOLDER);
}

#[test]
fn recall_matched_by_client_message_id_updates_original_row_without_duplicate() {
    let mut store = MessageStore::open(":memory:").unwrap();
    let orig = StoredMessage {
        msg_id: "7777777777".into(),
        thread_id: "t1".into(),
        sender_id: "u1".into(),
        sender_name: "ND".into(),
        text: "test".into(),
        msg_type: "chat.text".into(),
        ts: 1_000,
        is_outgoing: false,
        raw_json: r#"{"client_message_id":"1764996390000"}"#.into(),
        is_recalled: false,
    };
    assert!(store.upsert_message(&orig).unwrap());

    let recall_via_cli = StoredMessage {
        msg_id: "1764996390000".into(),
        thread_id: "t1".into(),
        sender_id: "u1".into(),
        sender_name: "ND".into(),
        text: RECALLED_PLACEHOLDER.into(),
        msg_type: "chat.undo".into(),
        ts: 2_000,
        is_outgoing: false,
        raw_json: r#"{"client_message_id":"1764996390000"}"#.into(),
        is_recalled: true,
    };
    assert!(!store
        .upsert_message_with_policy(&recall_via_cli, RecallPolicy::Preserve)
        .unwrap());

    let msgs = store.messages_for("t1", 10).unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].msg_id, "7777777777");
    assert_eq!(msgs[0].text, "test");
    assert!(msgs[0].is_recalled);
}

#[test]
fn search_messages_excludes_oa_broadcasts_from_local_user_search() {
    let mut store = MessageStore::open(":memory:").expect("open in-memory store");
    let batch = vec![
        StoredMessage {
            msg_id: "m-user-1".into(),
            thread_id: "t-1".into(),
            sender_id: "u-1".into(),
            sender_name: "Alice".into(),
            text: "Khuyen mai dac biet cuoi tuan".into(),
            msg_type: "chat.text".into(),
            ts: 1000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        },
        StoredMessage {
            msg_id: "m-oa-1".into(),
            thread_id: "oa-1".into(),
            sender_id: "oa-1".into(),
            sender_name: "Brand OA".into(),
            text: "Khuyen mai dac biet tu OA".into(),
            msg_type: "chat.list.action".into(),
            ts: 2000,
            is_outgoing: false,
            raw_json: String::new(),
            is_recalled: false,
        },
    ];
    store.upsert_messages_batch(&batch).expect("insert");
    let hits = store.search_messages("Khuyen mai", 10).expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].msg_id, "m-user-1");
}
