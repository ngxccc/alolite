#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "Integration test assertions"
)]

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use alolite_core::common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
use alolite_core::storage::{
    MessageCursor, MessageStore, SqliteStorePool, StoredMessage, StoredThread,
    CURRENT_SCHEMA_VERSION,
};

fn temp_db_path(name: &str) -> (PathBuf, PathBuf) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("alolite_hist_page_{name}_{nonce}"));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("history.db");
    (dir, db)
}

fn test_key_store() -> MasterKeyStore {
    MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()))
}

#[test]
fn migrate_v2_database_adds_composite_index_and_bumps_user_version() {
    let (dir, db_path) = temp_db_path("migrate_v2_v3");
    {
        // Build a plaintext v2 DB without idx_messages_thread_ts_id.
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
            CREATE INDEX idx_thread_ts ON messages(thread_id, ts);
            CREATE TABLE threads (
                thread_id TEXT PRIMARY KEY,
                name TEXT,
                is_group INTEGER,
                last_ts INTEGER,
                last_seen_id TEXT,
                unread_ids_json TEXT NOT NULL DEFAULT '[]',
                mention_ids_json TEXT NOT NULL DEFAULT '[]',
                is_marked_unread INTEGER NOT NULL DEFAULT 0,
                is_muted INTEGER NOT NULL DEFAULT 0,
                muted_until INTEGER
            );
            CREATE TABLE sync_state (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL
            );
            INSERT INTO threads (thread_id, name, is_group, last_ts) VALUES ('t1', 'Alice', 0, 2000);
            INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
            VALUES
                ('m1', 't1', 'u1', 'Alice', 'first', 'chat.text', 1000, 0, ''),
                ('m2', 't1', 'u1', 'Alice', 'second', 'chat.text', 2000, 0, '');
            PRAGMA user_version = 2;",
        )
        .unwrap();
    }

    let key_store = test_key_store();
    let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
    let version: i64 = store
        .conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
    assert_eq!(version, 4);

    let index_exists: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_messages_thread_ts_id'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(index_exists, 1);

    let page = store.messages_page("t1", None, 1).unwrap();
    assert_eq!(page.messages.len(), 1);
    assert_eq!(page.messages[0].msg_id, "m2");
    assert!(page.has_more);
    let page2 = store
        .messages_page("t1", page.next_cursor.as_ref(), 1)
        .unwrap();
    assert_eq!(page2.messages.len(), 1);
    assert_eq!(page2.messages[0].msg_id, "m1");
    assert!(!page2.has_more);

    drop(std::fs::remove_dir_all(&dir));
}

#[test]
fn single_thread_hydration_reads_only_target_thread_page() {
    let mut store = MessageStore::open_in_memory().unwrap();
    for t_idx in 0..5 {
        let tid = format!("thread-{t_idx}");
        store
            .upsert_thread(&StoredThread {
                thread_id: tid.clone(),
                name: format!("User {t_idx}"),
                is_group: false,
                last_ts: 10_000,
            })
            .unwrap();
        for m_idx in 0..10 {
            store
                .upsert_message(&StoredMessage {
                    msg_id: format!("m-{t_idx}-{m_idx:02}"),
                    thread_id: tid.clone(),
                    sender_id: format!("u-{t_idx}"),
                    sender_name: format!("User {t_idx}"),
                    text: format!("hello {m_idx}"),
                    msg_type: "chat.text".into(),
                    ts: 1_700_000_000_000 + (m_idx as i64) * 1000,
                    is_outgoing: false,
                    raw_json: String::new(),
                })
                .unwrap();
        }
    }

    let (thread, has_more, next_cursor) = store
        .hydrate_thread_page_readonly("thread-2", false, None, 4)
        .unwrap();
    assert_eq!(thread.id, "thread-2");
    assert_eq!(thread.name, "User 2");
    assert_eq!(thread.messages.len(), 4);
    assert_eq!(thread.messages[0].id, "m-2-06");
    assert_eq!(thread.messages[3].id, "m-2-09");
    assert!(has_more);
    assert_eq!(
        next_cursor,
        Some(MessageCursor {
            before_ts: 1_700_000_006_000,
            before_msg_id: Some("m-2-06".into()),
        })
    );

    let (older_thread, has_more_2, next_cursor_2) = store
        .hydrate_thread_page_readonly("thread-2", false, next_cursor.as_ref(), 4)
        .unwrap();
    assert_eq!(older_thread.messages.len(), 4);
    assert_eq!(older_thread.messages[0].id, "m-2-02");
    assert_eq!(older_thread.messages[3].id, "m-2-05");
    assert!(has_more_2);
    assert!(next_cursor_2.is_some());
}

#[test]
fn cursor_pagination_p95_under_10ms_on_100k_row_sqlcipher_pool_fixture() {
    let (dir, db_path) = temp_db_path("bench_100k");
    let pool = SqliteStorePool::new(&db_path, test_key_store());

    const TOTAL_ROWS: usize = 100_000;
    const HOT_THREAD_ROWS: usize = 50_000;
    const BG_THREADS: usize = 50;
    const BG_ROWS_PER_THREAD: usize = (TOTAL_ROWS - HOT_THREAD_ROWS) / BG_THREADS;
    const PAGE_SIZE: usize = 50;
    const ITERATIONS: usize = 100;

    // Seed 100,000 rows in a single transaction on the write connection.
    pool.write(|store| {
        let tx = store.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO threads (thread_id, name, is_group, last_ts) VALUES (?1, ?2, 0, ?3)",
            rusqlite::params!["thread-hot", "Hot Thread", 1_700_050_000_000_i64],
        )?;
        for t in 0..BG_THREADS {
            tx.execute(
                "INSERT INTO threads (thread_id, name, is_group, last_ts) VALUES (?1, ?2, 0, ?3)",
                rusqlite::params![
                    format!("thread-bg-{t:02}"),
                    format!("Bg User {t}"),
                    1_700_001_000_000_i64
                ],
            )?;
        }

        {
            let mut stmt = tx.prepare(
                "INSERT INTO messages (msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'chat.text', ?6, ?7, '')",
            )?;
            for i in 0..HOT_THREAD_ROWS {
                // Include 4-way same-ts sibling clusters every 100 rows to exercise tie-breaking.
                let ts_bucket = if i % 100 < 4 { i - (i % 100) } else { i };
                let ts = 1_700_000_000_000_i64 + (ts_bucket as i64) * 1000;
                stmt.execute(rusqlite::params![
                    format!("hot-{i:06}"),
                    "thread-hot",
                    if i % 2 == 0 { "0" } else { "u-hot" },
                    if i % 2 == 0 { "Me" } else { "Hot Thread" },
                    format!("Benchmark message payload number {i} for cursor pagination"),
                    ts,
                    i64::from(i % 2 == 0),
                ])?;
            }
            for t in 0..BG_THREADS {
                let tid = format!("thread-bg-{t:02}");
                for i in 0..BG_ROWS_PER_THREAD {
                    let ts = 1_700_000_000_000_i64 + (i as i64) * 1000;
                    stmt.execute(rusqlite::params![
                        format!("bg-{t:02}-{i:05}"),
                        tid,
                        "u-bg",
                        "Bg User",
                        format!("Background message {i}"),
                        ts,
                        0_i64,
                    ])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    })
    .unwrap();

    // Verify fixture size and query plan on the populated 100k-row table.
    pool.read(|store| {
        let count: i64 = store
            .conn
            .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))?;
        assert_eq!(count as usize, TOTAL_ROWS);

        let mut stmt = store.conn.prepare(
            "EXPLAIN QUERY PLAN
             SELECT msg_id, thread_id, sender_id, sender_name, text, msg_type, ts, is_outgoing, raw_json
             FROM messages
             WHERE thread_id = 'thread-hot' AND (ts, msg_id) < (1700025000000, 'hot-025000')
             ORDER BY ts DESC, msg_id DESC
             LIMIT 51",
        )?;
        let plan: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(3))?
            .collect::<Result<_, _>>()?;
        let joined = plan.join(" | ");
        assert!(
            joined.contains("idx_messages_thread_ts_id"),
            "expected idx_messages_thread_ts_id on 100k fixture, got: {joined}"
        );
        assert!(
            !joined.to_ascii_uppercase().contains("TEMP B-TREE"),
            "unexpected TEMP B-TREE on 100k fixture: {joined}"
        );
        Ok(())
    })
    .unwrap();

    // Warm up one read-only connection in the pool (as in production).
    let warmup = pool
        .read(|store| store.messages_page("thread-hot", None, PAGE_SIZE))
        .unwrap();
    assert_eq!(warmup.messages.len(), PAGE_SIZE);

    // Walk 100 consecutive cursor pages (5,000 rows) and verify zero duplicates/drops.
    let mut cursor: Option<MessageCursor> = None;
    let mut seen_ids = HashSet::with_capacity(ITERATIONS * PAGE_SIZE);
    let mut latencies_ms = Vec::with_capacity(ITERATIONS);
    let mut prev_page_oldest: Option<(i64, String)> = None;

    for _ in 0..ITERATIONS {
        let start = Instant::now();
        let page = pool
            .read(|store| store.messages_page("thread-hot", cursor.as_ref(), PAGE_SIZE))
            .unwrap();
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        latencies_ms.push(elapsed_ms);

        assert_eq!(page.messages.len(), PAGE_SIZE);
        assert!(page.has_more);

        // Verify strict chronological order within the page and strictly older than previous page.
        for pair in page.messages.windows(2) {
            assert!(
                (pair[0].ts, &pair[0].msg_id) < (pair[1].ts, &pair[1].msg_id),
                "page ordering violation: {:?} >= {:?}",
                (&pair[0].ts, &pair[0].msg_id),
                (&pair[1].ts, &pair[1].msg_id),
            );
        }
        if let Some((prev_ts, ref prev_id)) = prev_page_oldest {
            let newest = page.messages.last().unwrap();
            assert!(
                (newest.ts, &newest.msg_id) < (prev_ts, prev_id),
                "cross-page cursor boundary violation"
            );
        }
        for m in &page.messages {
            assert!(
                seen_ids.insert(m.msg_id.clone()),
                "duplicate msg_id {}",
                m.msg_id
            );
        }

        let oldest = page.messages.first().unwrap();
        prev_page_oldest = Some((oldest.ts, oldest.msg_id.clone()));
        cursor = page.next_cursor;
        assert!(cursor.is_some());
    }

    assert_eq!(seen_ids.len(), ITERATIONS * PAGE_SIZE);

    latencies_ms.sort_by(|a, b| a.total_cmp(b));
    let min_ms = latencies_ms[0];
    let avg_ms = latencies_ms.iter().sum::<f64>() / latencies_ms.len() as f64;
    let p50_ms = latencies_ms[(latencies_ms.len() * 50) / 100];
    let p95_ms = latencies_ms[((latencies_ms.len() * 95) / 100).min(latencies_ms.len() - 1)];
    let p99_ms = latencies_ms[((latencies_ms.len() * 99) / 100).min(latencies_ms.len() - 1)];

    #[expect(
        clippy::print_stdout,
        reason = "benchmark test prints structured JSON metrics when run with --nocapture"
    )]
    {
        println!(
            "{{\"task\":\"cursor_history_pagination_100k_sqlcipher\",\"dataset_rows\":{TOTAL_ROWS},\"page_size\":{PAGE_SIZE},\"iterations\":{ITERATIONS},\"min_ms\":{min_ms:.3},\"avg_ms\":{avg_ms:.3},\"p50_ms\":{p50_ms:.3},\"p95_ms\":{p95_ms:.3},\"p99_ms\":{p99_ms:.3}}}"
        );
    }

    assert!(
        p95_ms < 10.0,
        "cursor pagination p95 latency {p95_ms:.3} ms exceeded 10 ms budget (min={min_ms:.3}, p50={p50_ms:.3}, p99={p99_ms:.3})"
    );

    drop(std::fs::remove_dir_all(&dir));
}
