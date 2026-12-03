use anyhow::Result;
use rusqlite::Connection;
use std::path::Path;

pub mod importer;
pub mod messages;
pub mod models;
pub mod sync_ingest;
pub mod thread_cache;
pub mod threads;

pub use importer::*;
pub use models::*;
pub use sync_ingest::{
    commit_conv_archives_to_store, commit_mobile_backup_to_store, commit_phone_sync_to_store,
    commit_sync_v2_messages_to_store, extract_conv_archives_from_entries, oldest_message_id,
    persist_resolved_thread_names, persist_resolved_thread_names_in_store, persist_thread_snapshot,
    ConvArchive, RawArchiveRow,
};
pub use thread_cache::{load_threads_cache, save_threads_cache};
pub use threads::{
    load_history_into_threads, load_poll_state_for_account, load_ws_queue_state_for_account,
    persist_account_threads, persist_account_threads_with_poll_state, persist_threads,
    persist_threads_with_poll_state, persist_threads_with_ws_state, preload_account_history,
};

pub const CURRENT_SCHEMA_VERSION: i64 = 2;

impl MessageStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let conn = if path == Path::new(":memory:") {
            Connection::open_in_memory()?
        } else {
            Connection::open(path)?
        };

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA foreign_keys = ON;",
        )?;

        let user_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if user_version > CURRENT_SCHEMA_VERSION {
            anyhow::bail!(
                "Cơ sở dữ liệu SQLite có phiên bản schema ({user_version}) mới hơn phiên bản ứng dụng hỗ trợ ({CURRENT_SCHEMA_VERSION}). Vui lòng nâng cấp AloLite."
            );
        }

        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS messages (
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
            CREATE INDEX IF NOT EXISTS idx_thread_ts ON messages(thread_id, ts);
            CREATE TABLE IF NOT EXISTS threads (
                thread_id TEXT PRIMARY KEY,
                name TEXT,
                is_group INTEGER,
                last_ts INTEGER
            );",
        )?;
        if user_version < 1 {
            conn.execute_batch(
                "BEGIN;
                 DELETE FROM messages WHERE text = 'sendBubbleMessage';
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        if user_version < 2 {
            migrate_v2(&conn)?;
        }

        Ok(Self { conn })
    }
}

fn migrate_v2(conn: &Connection) -> Result<()> {
    let mut existing_cols = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(threads)")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
        for name in rows {
            existing_cols.insert(name?);
        }
    }

    conn.execute_batch("BEGIN")?;
    let res = (|| -> Result<()> {
        for (col, def) in [
            ("last_seen_id", "TEXT"),
            ("unread_ids_json", "TEXT NOT NULL DEFAULT '[]'"),
            ("mention_ids_json", "TEXT NOT NULL DEFAULT '[]'"),
            ("is_marked_unread", "INTEGER NOT NULL DEFAULT 0"),
            ("is_muted", "INTEGER NOT NULL DEFAULT 0"),
            ("muted_until", "INTEGER"),
        ] {
            if !existing_cols.contains(col) {
                conn.execute_batch(&format!("ALTER TABLE threads ADD COLUMN {col} {def};"))?;
            }
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS sync_state (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL
            );
            PRAGMA user_version = 2;",
        )?;
        Ok(())
    })();
    if res.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        let _ = conn.execute_batch("ROLLBACK");
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Thread;

    #[test]
    fn local_time_when_hydrating_seconds_and_milliseconds() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "thread-1".into(),
                name: "Example".into(),
                is_group: false,
                last_ts: 1793467800000,
            })
            .unwrap();
        for (id, ts) in [("msg-0001", 1793467800), ("msg-0002", 1793467800000)] {
            store
                .upsert_message(&StoredMessage {
                    msg_id: id.into(),
                    thread_id: "thread-1".into(),
                    sender_id: "user-1".into(),
                    sender_name: "Example".into(),
                    text: "hello".into(),
                    msg_type: "chat.text".into(),
                    ts,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }
        let mut threads = Vec::new();
        assert_eq!(store.hydrate_threads(&mut threads, 10).unwrap(), 2);
        let expected = crate::clock::message_time(1793467800000);
        assert_eq!(threads[0].time, expected);
        for message in &threads[0].messages {
            assert_eq!(message.time, expected);
        }
        assert_eq!(
            store.messages_for("thread-1", 10).unwrap()[0].ts,
            1793467800
        );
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
        };

        assert!(store.upsert_message(&msg).unwrap());
        assert!(!store.upsert_message(&msg).unwrap());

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
    fn test_persist_threads_and_upsert_thread() {
        use crate::protocol::messaging::{ChatMessage, Thread};

        let mut store = MessageStore::open(":memory:").unwrap();

        let t1 = Thread {
            id: "123".into(),
            name: "Alice".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "m_1".into(),
                sender: "Alice".into(),
                text: "Hi".into(),
                time: "10:00".into(),
                is_outgoing: false,
                ts: 1000,
                ..Default::default()
            }],
            ..Default::default()
        };

        let t2 = Thread {
            id: "456".into(),
            name: "Nhóm bạn".into(),
            is_group: true,
            messages: vec![
                ChatMessage {
                    id: "m_2".into(),
                    sender: "Bob".into(),
                    text: "Alo".into(),
                    time: "10:01".into(),
                    is_outgoing: false,
                    ts: 2000,
                    ..Default::default()
                },
                ChatMessage {
                    id: "m_skip".into(),
                    sender: "Tôi".into(),
                    text: "sendBubbleMessage".into(),
                    time: "10:02".into(),
                    is_outgoing: true,
                    ts: 3000,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let new_msgs = persist_threads(&mut store, &[t1, t2]).unwrap();
        assert_eq!(new_msgs, 2);

        let threads = store.all_threads().unwrap();
        assert_eq!(threads.len(), 2);
        assert_eq!(threads[0].thread_id, "456");
        assert_eq!(threads[0].last_ts, 2000);
        assert!(threads[0].is_group);

        assert_eq!(threads[1].thread_id, "123");
        assert_eq!(threads[1].last_ts, 1000);
        assert!(!threads[1].is_group);
    }

    #[test]
    fn test_persist_and_load_client_message_id() {
        use crate::protocol::messaging::{ChatMessage, Thread};
        let mut store = MessageStore::open(":memory:").unwrap();
        let t = Thread {
            id: "user_99".into(),
            name: "Test Client Msg ID".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "srv_99".into(),
                client_message_id: "cli_123456789".into(),
                sender: "Peer".into(),
                text: "Hello with cli id".into(),
                time: "12:00".into(),
                is_outgoing: false,
                ts: 1731215400000,
                ..Default::default()
            }],
            ..Default::default()
        };
        persist_threads(&mut store, std::slice::from_ref(&t)).unwrap();
        let mut loaded = vec![Thread {
            id: "user_99".into(),
            name: "Test Client Msg ID".into(),
            is_group: false,
            ..Default::default()
        }];
        store.hydrate_threads(&mut loaded, 10).unwrap();
        assert_eq!(loaded[0].messages.len(), 1);
        assert_eq!(loaded[0].messages[0].client_message_id, "cli_123456789");
    }

    #[test]
    fn persist_and_hydrate_roundtrips_mentions_from_wire_ref_and_mention_info() {
        use crate::protocol::messaging::{ChatMessage, Thread, WireMessageRef};
        let mut store = MessageStore::open(":memory:").unwrap();

        let mut live_wire = WireMessageRef::default();
        live_wire.fields.insert(
            "mentions".into(),
            serde_json::json!([{ "uid": "user-1", "pos": 0, "len": 18, "type": 0 }]),
        );

        let mut string_wire = WireMessageRef::default();
        string_wire.fields.insert(
            "mentionInfo".into(),
            serde_json::json!(r#"[{"uid":"-1","pos":0,"len":4,"type":1}]"#),
        );

        let t = Thread {
            id: "group_42".into(),
            name: "Group Mentions".into(),
            is_group: true,
            messages: vec![
                ChatMessage {
                    id: "srv_m1".into(),
                    sender: "Duy Lam".into(),
                    text: "@Nguyễn Quốc Đương nộp báo cáo".into(),
                    time: "10:51".into(),
                    is_outgoing: false,
                    ts: 1_731_215_400_000,
                    wire_ref: live_wire,
                    ..Default::default()
                },
                ChatMessage {
                    id: "srv_m2".into(),
                    sender: "Tôi".into(),
                    text: "@all vào họp".into(),
                    time: "10:52".into(),
                    is_outgoing: true,
                    ts: 1_731_215_460_000,
                    wire_ref: string_wire,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        persist_threads(&mut store, std::slice::from_ref(&t)).unwrap();
        let mut loaded = vec![Thread {
            id: "group_42".into(),
            name: "Group Mentions".into(),
            is_group: true,
            ..Default::default()
        }];
        store.hydrate_threads(&mut loaded, 10).unwrap();
        assert_eq!(loaded[0].messages.len(), 2);
        assert_eq!(
            loaded[0].messages[0].wire_ref.fields.get("mentions"),
            Some(&serde_json::json!([{ "uid": "user-1", "pos": 0, "len": 18, "type": 0 }]))
        );
        assert_eq!(
            loaded[0].messages[1].wire_ref.fields.get("mentions"),
            Some(&serde_json::json!([{ "uid": "-1", "pos": 0, "len": 4, "type": 1 }]))
        );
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
    fn import_history_from_path_migrates_sqlite_and_json_directory() {
        use crate::protocol::messaging::{ChatMessage, Thread};

        let temp_dir =
            std::env::temp_dir().join(format!("test_store_import_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let src_json = temp_dir.join("threads_cache.json");
        let sample_threads = vec![Thread {
            id: "t_json".into(),
            name: "From JSON".into(),
            is_group: false,
            messages: vec![ChatMessage {
                id: "m_j1".into(),
                sender: "Alice".into(),
                text: "Text from JSON".into(),
                time: "12:00".into(),
                is_outgoing: false,
                ts: 1000,
                ..Default::default()
            }],
            ..Default::default()
        }];
        std::fs::write(
            &src_json,
            serde_json::to_string_pretty(&sample_threads).unwrap(),
        )
        .unwrap();

        let dst_db = temp_dir.join("imported.db");
        let rep = import_history_from_path(&temp_dir, dst_db.to_str().unwrap()).unwrap();

        assert_eq!(rep.threads_imported, 1);
        assert_eq!(rep.messages_imported, 1);

        let store = MessageStore::open(dst_db.to_str().unwrap()).unwrap();
        let loaded = store.messages_for("t_json", 10).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, "Text from JSON");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn jxl_to_jpg_url_and_decode_zalo_cipher_payload_work() {
        let jxl = "https://example.com/jxl/sample.jxl?jxlstatus=1&token=abc";
        let jpg = jxl_to_jpg_url(jxl);
        assert_eq!(jpg, "https://example.com/jpg/sample.jpg?token=abc");

        let plain = "Hello world";
        let key = "de039414865b856ea650d3305b1f387f";
        let key_chars: Vec<char> = key.chars().collect();
        let enc: String = plain
            .chars()
            .enumerate()
            .map(|(i, c)| {
                let k = key_chars[i % key_chars.len()] as u32;
                char::from_u32(c as u32 ^ k).unwrap_or(c)
            })
            .collect();

        let json_enc = serde_json::Value::String(enc).to_string();
        let dec = decode_zalo_cipher_payload(&json_enc, key);
        assert_eq!(dec, plain);
    }

    #[test]
    fn upsert_thread_preserves_real_name_when_incoming_is_generic() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Team AloLite".into(),
                is_group: true,
                last_ts: 1000,
            })
            .unwrap();

        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Nhóm 123456".into(),
                is_group: true,
                last_ts: 2000,
            })
            .unwrap();

        let threads = store.all_threads().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0].name, "Team AloLite");
        assert_eq!(threads[0].last_ts, 2000);

        store
            .upsert_thread(&StoredThread {
                thread_id: "123456".into(),
                name: "Team AloLite V2".into(),
                is_group: true,
                last_ts: 3000,
            })
            .unwrap();

        let threads = store.all_threads().unwrap();
        assert_eq!(threads[0].name, "Team AloLite V2");
    }

    #[test]
    fn commit_conv_archives_preserves_sqlite_name_when_cache_is_empty() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "998877".into(),
                name: "Dev Core".into(),
                is_group: true,
                last_ts: 100,
            })
            .unwrap();

        let mut cached_threads: Vec<Thread> = Vec::new();
        let archives = vec![ConvArchive {
            stem_fid: None,
            stem_gid: Some(1),
            rows: vec![RawArchiveRow {
                sender_id_num: 10,
                cli_msg_id: 500,
                glb_msg_id: 9001,
                msg_type_num: 1,
                ts: 2000,
                content_opt: Some("xin chao".into()),
                bin_net_opt: None,
            }],
        }];
        let mut fid_map = std::collections::HashMap::new();
        fid_map.insert(10, "2000001".into());
        let mut gid_map = std::collections::HashMap::new();
        gid_map.insert(1, "998877".into());

        let imported = commit_conv_archives_to_store(
            &mut store,
            &mut cached_threads,
            archives,
            &fid_map,
            &gid_map,
            "1000001",
            "Me",
            None,
        )
        .unwrap();
        assert_eq!(imported, 1);

        let stored = store.all_threads().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].name, "Dev Core");
        assert_eq!(cached_threads.len(), 1);
        assert_eq!(cached_threads[0].name, "Dev Core");
    }

    #[test]
    fn commit_conv_archives_resolves_prefixed_group_name_when_cache_uses_g_prefix() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "554433".into(),
                name: "Product Sync".into(),
                is_group: true,
                last_ts: 100,
            })
            .unwrap();

        let mut cached_threads = vec![Thread {
            id: "g554433".into(),
            name: "Nhóm g554433".into(),
            is_group: true,
            ..Default::default()
        }];
        let archives = vec![ConvArchive {
            stem_fid: None,
            stem_gid: Some(2),
            rows: vec![RawArchiveRow {
                sender_id_num: 10,
                cli_msg_id: 501,
                glb_msg_id: 9002,
                msg_type_num: 1,
                ts: 2500,
                content_opt: Some("hello".into()),
                bin_net_opt: None,
            }],
        }];
        let fid_map = std::collections::HashMap::new();
        let mut gid_map = std::collections::HashMap::new();
        gid_map.insert(2, "554433".into());

        commit_conv_archives_to_store(
            &mut store,
            &mut cached_threads,
            archives,
            &fid_map,
            &gid_map,
            "1000001",
            "Me",
            None,
        )
        .unwrap();

        assert_eq!(cached_threads.len(), 1);
        assert_eq!(cached_threads[0].name, "Product Sync");
    }

    #[test]
    fn persist_resolved_thread_names_updates_sqlite_when_restarted() {
        let mut store = MessageStore::open(":memory:").unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "776655".into(),
                name: "Nhóm 776655".into(),
                is_group: true,
                last_ts: 1000,
            })
            .unwrap();

        let resolved = vec![
            Thread {
                id: "776655".into(),
                name: "Nhóm Dự Án".into(),
                is_group: true,
                ..Default::default()
            },
            Thread {
                id: "889900".into(),
                name: "Nhóm 889900".into(),
                is_group: true,
                ..Default::default()
            },
        ];
        persist_resolved_thread_names_in_store(&mut store, &resolved).unwrap();

        let mut fresh: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut fresh, 10).unwrap();
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].id, "776655");
        assert_eq!(fresh[0].name, "Nhóm Dự Án");
    }

    #[test]
    fn unread_last_seen_id_is_monotonic_across_hydrate_and_persist_inv6() {
        use crate::protocol::messaging::unread::UnreadState;
        use crate::protocol::messaging::ChatMessage;

        let mut store = MessageStore::open(":memory:").unwrap();
        let mut unread = UnreadState::default();
        unread.advance_seen("100");
        unread.observe(&[ChatMessage {
            id: "105".into(),
            sender: "Alice".into(),
            text: "New msg".into(),
            ts: 1700000105,
            is_outgoing: false,
            ..Default::default()
        }]);
        assert_eq!(unread.count(), 1);

        let thread = Thread {
            id: "u_10".into(),
            name: "Alice".into(),
            unread,
            messages: vec![ChatMessage {
                id: "105".into(),
                sender: "Alice".into(),
                text: "New msg".into(),
                ts: 1700000105,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        persist_threads(&mut store, &[thread]).unwrap();

        store.mark_thread_seen("u_10", "105").unwrap();
        let mut restarted: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut restarted, 20).unwrap();
        assert_eq!(restarted.len(), 1);
        assert_eq!(restarted[0].unread.last_seen_id.as_deref(), Some("105"));
        assert_eq!(restarted[0].unread.count(), 0);

        let mut older_unread = UnreadState::default();
        older_unread.advance_seen("90");
        let older_thread = Thread {
            id: "u_10".into(),
            name: "Alice".into(),
            unread: older_unread,
            ..Default::default()
        };
        persist_threads(&mut store, &[older_thread]).unwrap();

        let mut after_older: Vec<Thread> = Vec::new();
        store.hydrate_threads(&mut after_older, 20).unwrap();
        assert_eq!(after_older[0].unread.last_seen_id.as_deref(), Some("105"));
    }

    #[test]
    fn unread_cursor_and_poll_state_commit_atomically_inv6() {
        use crate::protocol::messaging::polling::PollState;
        use crate::protocol::messaging::ChatMessage;

        let mut store = MessageStore::open(":memory:").unwrap();
        let ps = PollState {
            last_action_id: "999888777".into(),
            last_action_id_other: "111222333".into(),
            ..Default::default()
        };

        let mut t = Thread {
            id: "g_55".into(),
            name: "Core".into(),
            is_group: true,
            messages: vec![ChatMessage {
                id: "500".into(),
                sender: "Bob".into(),
                text: "Hello".into(),
                ts: 1700000500,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        t.unread.advance_seen("500");

        persist_threads_with_poll_state(&mut store, &[t], Some(&ps)).unwrap();

        let loaded_ps = store.load_poll_state().unwrap().unwrap();
        assert_eq!(loaded_ps.last_action_id, "999888777");
        assert_eq!(loaded_ps.last_action_id_other, "111222333");
    }

    #[test]
    fn ws_queue_state_persists_atomically_and_roundtrips() {
        let mut store = MessageStore::open(":memory:").unwrap();
        assert_eq!(store.load_ws_queue_state().unwrap(), None);

        let mut ws = crate::protocol::socket::WsQueueState::default();
        ws.update_from_payload(
            510,
            1,
            &serde_json::json!({
                "data": {
                    "lastActionId": "14762018147282",
                    "queueStatus": {
                        "510_1": { "lastId": "14762018147282", "ids": ["14762018147282"] }
                    }
                }
            }),
        );

        let t = Thread {
            id: "peer_ws".into(),
            name: "Alice".into(),
            messages: vec![crate::protocol::ChatMessage {
                id: "14762018147282".into(),
                sender: "Alice".into(),
                text: "Realtime".into(),
                ts: 1700000900,
                is_outgoing: false,
                ..Default::default()
            }],
            ..Default::default()
        };

        let inserted = persist_threads_with_ws_state(&mut store, &[t], Some(&ws)).unwrap();
        assert_eq!(inserted, 1);

        let loaded_ws = store.load_ws_queue_state().unwrap().unwrap();
        assert_eq!(loaded_ws, ws);
        assert_eq!(
            loaded_ws.cursor_for(510, 1).0,
            serde_json::json!("14762018147282")
        );
    }

    #[test]
    fn migration_v2_upgrades_v1_db_and_rejects_future_schema() {
        let dir = std::env::temp_dir().join(format!(
            "alolite_mig_v2_{}_{}",
            std::process::id(),
            crate::clock::unix_now()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");
        let db_str = db_path.to_str().unwrap();

        {
            let conn = rusqlite::Connection::open(db_str).unwrap();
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
                INSERT INTO threads (thread_id, name, is_group, last_ts) VALUES ('t1', 'Legacy', 0, 100);
                PRAGMA user_version = 1;",
            )
            .unwrap();
        }

        let store = MessageStore::open(db_str).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);
        let unreads = store.load_thread_unreads().unwrap();
        assert!(unreads.contains_key("t1"));
        assert_eq!(unreads["t1"].last_seen_id, None);

        store
            .conn
            .execute_batch("PRAGMA user_version = 99;")
            .unwrap();
        drop(store);

        let err = MessageStore::open(db_str).err().unwrap();
        assert!(err.to_string().contains("99"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn call_message_roundtrips_outcome_and_duration_without_v3_migration() {
        use crate::protocol::messaging::{CallOutcome, ChatMessage, MessageKind};

        let mut store = MessageStore::open(":memory:").unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 2, "must not bump SQLite schema to v3");

        let call_msg = ChatMessage {
            id: "call_9001".into(),
            kind: MessageKind::Call,
            sender: "Tôi".into(),
            sender_id: Some("0".into()),
            text: "Cuộc gọi thoại (01:23)".into(),
            time: "12:00".into(),
            is_outgoing: true,
            ts: 1_700_000_000_000,
            call_outcome: Some(CallOutcome::Completed),
            call_duration_secs: Some(83),
            ..Default::default()
        };

        let mut sm = StoredMessage::from(&call_msg);
        sm.thread_id = "peer-1".into();
        assert_eq!(sm.msg_type, "chat.call");

        assert!(store.upsert_message(&sm).unwrap());
        assert!(!store.upsert_message(&sm).unwrap());

        let mut threads = vec![Thread {
            id: "peer-1".into(),
            name: "Bạn bè".into(),
            ..Default::default()
        }];
        store.hydrate_threads(&mut threads, 20).unwrap();

        assert_eq!(threads[0].messages.len(), 1);
        let hydrated = &threads[0].messages[0];
        assert_eq!(hydrated.id, "call_9001");
        assert_eq!(hydrated.kind, MessageKind::Call);
        assert_eq!(hydrated.call_outcome, Some(CallOutcome::Completed));
        assert_eq!(hydrated.call_duration_secs, Some(83));
    }
}
