use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{params, Connection};

use super::db::with_immediate_tx_on_conn;

pub const CURRENT_SCHEMA_VERSION: i64 = 11;

pub(crate) fn check_supported_schema_version(user_version: i64) -> Result<()> {
    if user_version > CURRENT_SCHEMA_VERSION {
        anyhow::bail!(
            "Cơ sở dữ liệu SQLite có phiên bản schema ({user_version}) mới hơn phiên bản ứng dụng hỗ trợ ({CURRENT_SCHEMA_VERSION}). Vui lòng nâng cấp AloLite."
        );
    }
    Ok(())
}

pub(crate) fn bootstrap_and_migrate(conn: &Connection) -> Result<()> {
    let user_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    check_supported_schema_version(user_version)?;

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
        CREATE TABLE IF NOT EXISTS threads (
            thread_id TEXT PRIMARY KEY,
            name TEXT,
            is_group INTEGER,
            last_ts INTEGER
        );",
    )?;

    if user_version < 1 {
        migrate_v1(conn)?;
    }
    if user_version < 2 {
        migrate_v2(conn)?;
    }
    if user_version < 3 {
        migrate_v3(conn)?;
    }
    if user_version < 4 {
        migrate_v4(conn)?;
    }
    if user_version < 5 {
        migrate_v5(conn)?;
    }
    if user_version < 6 {
        migrate_v6(conn)?;
    }
    if user_version < 7 {
        migrate_v7(conn)?;
    }
    if user_version < 8 {
        migrate_v8(conn)?;
    }
    if user_version < 9 {
        migrate_v9(conn)?;
    }
    if user_version < 10 {
        migrate_v10(conn)?;
    }
    if user_version < 11 {
        migrate_v11(conn)?;
    }
    Ok(())
}

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut cols = HashSet::new();
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for name in rows {
        cols.insert(name?);
    }
    Ok(cols)
}

fn migrate_v1(conn: &Connection) -> Result<()> {
    with_immediate_tx_on_conn(conn, |conn| {
        conn.execute_batch(
            "DELETE FROM messages WHERE text = 'sendBubbleMessage';
             PRAGMA user_version = 1;",
        )?;
        Ok(())
    })
}

fn migrate_v2(conn: &Connection) -> Result<()> {
    let existing_cols = table_columns(conn, "threads")?;
    with_immediate_tx_on_conn(conn, |conn| {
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
    })
}

fn migrate_v3(conn: &Connection) -> Result<()> {
    let existing_cols = table_columns(conn, "messages")?;
    with_immediate_tx_on_conn(conn, |conn| {
        for (col, def) in [
            ("text_folded", "TEXT NOT NULL DEFAULT ''"),
            ("sender_name_folded", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if !existing_cols.contains(col) {
                conn.execute_batch(&format!("ALTER TABLE messages ADD COLUMN {col} {def};"))?;
            }
        }

        // Backfill folded columns for any pre-existing messages before rebuilding the FTS5 index.
        let mut rows_to_backfill: Vec<(i64, String, String)> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT rowid, COALESCE(text, ''), COALESCE(sender_name, '')
                 FROM messages
                 WHERE (text_folded = '' AND text <> '')
                    OR (sender_name_folded = '' AND sender_name <> '')",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            for row in rows {
                rows_to_backfill.push(row?);
            }
        }
        if !rows_to_backfill.is_empty() {
            let mut upd = conn.prepare(
                "UPDATE messages SET text_folded = ?1, sender_name_folded = ?2 WHERE rowid = ?3",
            )?;
            for (rowid, text, sender_name) in rows_to_backfill {
                let tf = crate::common::strip_vn_diacritics(&text);
                let sf = crate::common::strip_vn_diacritics(&sender_name);
                upd.execute(params![tf, sf, rowid])?;
            }
        }

        conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                text_folded,
                sender_name_folded,
                content='messages',
                content_rowid='rowid',
                tokenize='unicode61'
            );
            CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO messages_fts(rowid, text_folded, sender_name_folded)
                VALUES (new.rowid, new.text_folded, new.sender_name_folded);
            END;
            CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, text_folded, sender_name_folded)
                VALUES ('delete', old.rowid, old.text_folded, old.sender_name_folded);
            END;
            CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE OF text_folded, sender_name_folded ON messages BEGIN
                INSERT INTO messages_fts(messages_fts, rowid, text_folded, sender_name_folded)
                VALUES ('delete', old.rowid, old.text_folded, old.sender_name_folded);
                INSERT INTO messages_fts(rowid, text_folded, sender_name_folded)
                VALUES (new.rowid, new.text_folded, new.sender_name_folded);
            END;
            INSERT INTO messages_fts(messages_fts) VALUES('rebuild');
            PRAGMA user_version = 3;",
        )?;
        Ok(())
    })
}

fn migrate_v4(conn: &Connection) -> Result<()> {
    // Supports cursor-based history pagination:
    // WHERE thread_id = ?1 AND (ts, msg_id) < (?2, ?3) ORDER BY ts DESC, msg_id DESC LIMIT ?4
    with_immediate_tx_on_conn(conn, |conn| {
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_messages_thread_ts_id
                 ON messages(thread_id, ts DESC, msg_id DESC);
             PRAGMA user_version = 4;",
        )?;
        Ok(())
    })
}

fn migrate_v5(conn: &Connection) -> Result<()> {
    // Supports deterministic FIFO outbox replay ordering:
    // SELECT ... FROM pending_mutations ORDER BY client_updated_at_ms ASC LIMIT ?1
    with_immediate_tx_on_conn(conn, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS pending_mutations (
                 entity_id TEXT NOT NULL,
                 op_kind TEXT NOT NULL,
                 thread_id TEXT NOT NULL,
                 is_group INTEGER NOT NULL,
                 payload_json TEXT NOT NULL,
                 client_updated_at_ms INTEGER NOT NULL,
                 attempt_count INTEGER NOT NULL DEFAULT 0,
                 last_error TEXT,
                 PRIMARY KEY (entity_id, op_kind)
             );
             CREATE INDEX IF NOT EXISTS idx_pending_mutations_updated
                 ON pending_mutations(client_updated_at_ms ASC);
             PRAGMA user_version = 5;",
        )?;
        Ok(())
    })
}

fn migrate_v6(conn: &Connection) -> Result<()> {
    let existing_cols = table_columns(conn, "threads")?;
    with_immediate_tx_on_conn(conn, |conn| {
        if !existing_cols.contains("is_archived") {
            conn.execute_batch(
                "ALTER TABLE threads ADD COLUMN is_archived INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        conn.execute_batch("PRAGMA user_version = 6;")?;
        Ok(())
    })
}

fn migrate_v7(conn: &Connection) -> Result<()> {
    // Supports sorted `/keyword` hydration (ADR-0016):
    // SELECT ... FROM quick_messages ORDER BY keyword COLLATE NOCASE ASC, id ASC LIMIT ?1
    with_immediate_tx_on_conn(conn, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS quick_messages (
                 id INTEGER PRIMARY KEY NOT NULL,
                 keyword TEXT NOT NULL,
                 title TEXT NOT NULL DEFAULT '',
                 message_params TEXT NOT NULL DEFAULT '',
                 msg_type INTEGER NOT NULL DEFAULT 0,
                 media_json TEXT,
                 raw_json TEXT NOT NULL,
                 created_ts INTEGER NOT NULL DEFAULT 0,
                 updated_ts INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_quick_messages_keyword
                 ON quick_messages(keyword COLLATE NOCASE);
             PRAGMA user_version = 7;",
        )?;
        Ok(())
    })
}

fn migrate_v8(conn: &Connection) -> Result<()> {
    let existing_cols = table_columns(conn, "messages")?;
    with_immediate_tx_on_conn(conn, |conn| {
        if !existing_cols.contains("is_recalled") {
            conn.execute_batch(
                "ALTER TABLE messages ADD COLUMN is_recalled INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        conn.execute_batch(
            "UPDATE messages
             SET is_recalled = 1
             WHERE text = '[Tin nhắn đã thu hồi]'
                OR msg_type IN ('chat.undo', 'undo', '31');
             PRAGMA user_version = 8;",
        )?;
        Ok(())
    })
}

fn migrate_v9(conn: &Connection) -> Result<()> {
    let existing_cols = table_columns(conn, "threads")?;
    with_immediate_tx_on_conn(conn, |conn| {
        if !existing_cols.contains("last_seen_react_id") {
            conn.execute_batch("ALTER TABLE threads ADD COLUMN last_seen_react_id TEXT;")?;
        }
        conn.execute_batch("PRAGMA user_version = 9;")?;
        Ok(())
    })
}

fn migrate_v10(conn: &Connection) -> Result<()> {
    let existing_cols = table_columns(conn, "threads")?;
    with_immediate_tx_on_conn(conn, |conn| {
        for (col, def) in [
            ("delivered_msg_id", "TEXT NOT NULL DEFAULT ''"),
            ("read_msg_id", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if !existing_cols.contains(col) {
                conn.execute_batch(&format!("ALTER TABLE threads ADD COLUMN {col} {def};"))?;
            }
        }
        conn.execute_batch("PRAGMA user_version = 10;")?;
        Ok(())
    })
}

fn migrate_v11(conn: &Connection) -> Result<()> {
    let existing_cols = table_columns(conn, "messages")?;
    with_immediate_tx_on_conn(conn, |conn| {
        if !existing_cols.contains("client_msg_id") {
            conn.execute_batch(
                "ALTER TABLE messages ADD COLUMN client_msg_id TEXT NOT NULL DEFAULT '';",
            )?;
        }
        conn.execute_batch(
            "UPDATE messages
             SET client_msg_id = COALESCE(
                 NULLIF(CAST(json_extract(raw_json, '$.client_message_id') AS TEXT), ''),
                 NULLIF(CAST(json_extract(raw_json, '$.cliMsgId') AS TEXT), ''),
                 ''
             )
             WHERE client_msg_id = ''
               AND raw_json <> ''
               AND json_valid(raw_json) = 1
               AND (
                   json_extract(raw_json, '$.client_message_id') IS NOT NULL
                   OR json_extract(raw_json, '$.cliMsgId') IS NOT NULL
               );
             CREATE INDEX IF NOT EXISTS idx_messages_thread_client_msg_id
                 ON messages(thread_id, client_msg_id)
                 WHERE client_msg_id <> '';
             DROP INDEX IF EXISTS idx_thread_ts;
             PRAGMA user_version = 11;",
        )?;
        Ok(())
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use crate::common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
    use crate::storage::models::MessageStore;
    use std::sync::Arc;

    #[test]
    fn migration_v2_upgrades_v1_db_and_rejects_future_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test.db");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

        {
            let conn = Connection::open(&db_path).unwrap();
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

        let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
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

        let err = MessageStore::open_with_keyring(&db_path, &key_store)
            .err()
            .unwrap();
        assert!(err.to_string().contains("99"));
    }

    #[test]
    fn plaintext_db_with_newer_schema_version_is_rejected_before_migration() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("future_schema.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(&format!(
                "CREATE TABLE messages (msg_id TEXT PRIMARY KEY); PRAGMA user_version = {};",
                CURRENT_SCHEMA_VERSION + 5
            ))
            .unwrap();
        }
        assert!(std::fs::read(&db_path)
            .unwrap()
            .starts_with(b"SQLite format 3"));

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let err = MessageStore::open_with_keyring(&db_path, &key_store)
            .err()
            .expect("future schema DB must be rejected");
        assert!(err.to_string().contains("schema"));
        // File must remain untouched plaintext (not destructively migrated).
        assert!(std::fs::read(&db_path)
            .unwrap()
            .starts_with(b"SQLite format 3"));
    }

    #[test]
    fn migration_v6_adds_is_archived_column_preserving_v5_threads() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("v5_to_v6.db");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        {
            let conn = Connection::open(&db_path).unwrap();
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
                    raw_json TEXT,
                    text_folded TEXT NOT NULL DEFAULT '',
                    sender_name_folded TEXT NOT NULL DEFAULT ''
                );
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
                CREATE TABLE sync_state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                CREATE TABLE pending_mutations (
                    entity_id TEXT NOT NULL,
                    op_kind TEXT NOT NULL,
                    thread_id TEXT NOT NULL,
                    is_group INTEGER NOT NULL,
                    payload_json TEXT NOT NULL,
                    client_updated_at_ms INTEGER NOT NULL,
                    attempt_count INTEGER NOT NULL DEFAULT 0,
                    last_error TEXT,
                    PRIMARY KEY (entity_id, op_kind)
                );
                INSERT INTO threads (thread_id, name, is_group, last_ts) VALUES ('t_v5', 'Keep Me', 0, 500);
                PRAGMA user_version = 5;",
            )
            .unwrap();
        }

        let mut store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);
        let archived_before: i64 = store
            .conn
            .query_row(
                "SELECT is_archived FROM threads WHERE thread_id = 't_v5'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(archived_before, 0);

        store.set_thread_archived("t_v5", false, true).unwrap();
        let archived_after: i64 = store
            .conn
            .query_row(
                "SELECT is_archived FROM threads WHERE thread_id = 't_v5'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(archived_after, 1);

        store.save_archived_list_version(42).unwrap();
        assert_eq!(store.load_archived_list_version().unwrap(), 42);
    }

    #[test]
    fn migration_v7_upgrades_v6_db_with_quick_messages_table_and_index() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("v6_to_v7.db");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE messages (msg_id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, sender_id TEXT, sender_name TEXT, text TEXT, msg_type TEXT, ts INTEGER, is_outgoing INTEGER, raw_json TEXT, text_folded TEXT NOT NULL DEFAULT '', sender_name_folded TEXT NOT NULL DEFAULT '');
                 CREATE TABLE threads (thread_id TEXT PRIMARY KEY, name TEXT, is_group INTEGER, last_ts INTEGER, last_seen_id TEXT, unread_ids_json TEXT NOT NULL DEFAULT '[]', mention_ids_json TEXT NOT NULL DEFAULT '[]', is_marked_unread INTEGER NOT NULL DEFAULT 0, is_muted INTEGER NOT NULL DEFAULT 0, muted_until INTEGER, is_archived INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE sync_state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                 CREATE TABLE pending_mutations (entity_id TEXT NOT NULL, op_kind TEXT NOT NULL, thread_id TEXT NOT NULL, is_group INTEGER NOT NULL, payload_json TEXT NOT NULL, client_updated_at_ms INTEGER NOT NULL, attempt_count INTEGER NOT NULL DEFAULT 0, last_error TEXT, PRIMARY KEY (entity_id, op_kind));
                 PRAGMA user_version = 6;",
            )
            .unwrap();
        }

        let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);
        let cols = table_columns(&store.conn, "quick_messages").unwrap();
        assert!(cols.contains("id"));
        assert!(cols.contains("keyword"));
        assert!(cols.contains("message_params"));
        assert!(cols.contains("media_json"));
        assert!(cols.contains("raw_json"));
        let idx_count: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_quick_messages_keyword'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx_count, 1);
    }

    #[test]
    fn migration_v8_backfills_legacy_recalled_stubs_and_rejects_future_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("v7_to_v8.db");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

        {
            let conn = Connection::open(&db_path).unwrap();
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
                    raw_json TEXT,
                    text_folded TEXT NOT NULL DEFAULT '',
                    sender_name_folded TEXT NOT NULL DEFAULT ''
                );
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
                    muted_until INTEGER,
                    is_archived INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE sync_state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                CREATE TABLE pending_mutations (
                    entity_id TEXT NOT NULL,
                    op_kind TEXT NOT NULL,
                    thread_id TEXT NOT NULL,
                    is_group INTEGER NOT NULL,
                    payload_json TEXT NOT NULL,
                    client_updated_at_ms INTEGER NOT NULL,
                    attempt_count INTEGER NOT NULL DEFAULT 0,
                    last_error TEXT,
                    PRIMARY KEY (entity_id, op_kind)
                );
                CREATE TABLE quick_messages (
                    id INTEGER PRIMARY KEY,
                    keyword TEXT NOT NULL,
                    message_title TEXT NOT NULL,
                    message_params TEXT,
                    msg_type INTEGER NOT NULL DEFAULT 0,
                    media_json TEXT,
                    raw_json TEXT NOT NULL,
                    created_ts INTEGER NOT NULL DEFAULT 0,
                    updated_ts INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO messages (msg_id, thread_id, text, msg_type, ts, is_outgoing, raw_json)
                VALUES
                    ('m1', 't1', 'Normal', 'chat.text', 100, 0, ''),
                    ('m2', 't1', '[Tin nhắn đã thu hồi]', 'chat.text', 200, 0, ''),
                    ('m3', 't1', '', 'chat.undo', 300, 0, '');
                PRAGMA user_version = 7;",
            )
            .unwrap();
        }

        let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);

        let msgs = store.messages_for("t1", 10).unwrap();
        assert!(!msgs[0].is_recalled);
        assert!(msgs[1].is_recalled);
        assert!(msgs[2].is_recalled);

        store
            .conn
            .execute_batch(&format!(
                "PRAGMA user_version = {};",
                CURRENT_SCHEMA_VERSION + 1
            ))
            .unwrap();
        drop(store);
        assert!(MessageStore::open_with_keyring(&db_path, &key_store).is_err());
    }

    #[test]
    fn migration_v9_adds_last_seen_react_id_and_preserves_monotonic_updates() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("v8_to_v9.db");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        {
            let conn = Connection::open(&db_path).unwrap();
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
                    raw_json TEXT,
                    text_folded TEXT NOT NULL DEFAULT '',
                    sender_name_folded TEXT NOT NULL DEFAULT '',
                    is_recalled INTEGER NOT NULL DEFAULT 0
                );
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
                    muted_until INTEGER,
                    is_archived INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE sync_state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                CREATE TABLE pending_mutations (
                    entity_id TEXT NOT NULL,
                    op_kind TEXT NOT NULL,
                    thread_id TEXT NOT NULL,
                    is_group INTEGER NOT NULL,
                    payload_json TEXT NOT NULL,
                    client_updated_at_ms INTEGER NOT NULL,
                    attempt_count INTEGER NOT NULL DEFAULT 0,
                    last_error TEXT,
                    PRIMARY KEY (entity_id, op_kind)
                );
                CREATE TABLE quick_messages (
                    id INTEGER PRIMARY KEY NOT NULL,
                    keyword TEXT NOT NULL,
                    title TEXT NOT NULL DEFAULT '',
                    message_params TEXT NOT NULL DEFAULT '',
                    msg_type INTEGER NOT NULL DEFAULT 0,
                    media_json TEXT,
                    raw_json TEXT NOT NULL,
                    created_ts INTEGER NOT NULL DEFAULT 0,
                    updated_ts INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO threads (thread_id, name, is_group, last_ts) VALUES ('t_v8', 'Peer', 0, 800);
                PRAGMA user_version = 8;",
            )
            .unwrap();
        }

        let mut store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);

        store.mark_thread_reactions_seen("t_v8", "500").unwrap();
        store.mark_thread_reactions_seen("t_v8", "400").unwrap();
        let unreads = store.load_thread_unreads().unwrap();
        assert_eq!(unreads["t_v8"].last_seen_react_id.as_deref(), Some("500")); // (INV-6)
    }

    #[test]
    fn migration_v11_backfills_client_msg_id_creates_partial_index_and_drops_idx_thread_ts() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("v10_to_v11.db");
        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                r#"CREATE TABLE messages (
                    msg_id TEXT PRIMARY KEY,
                    thread_id TEXT NOT NULL,
                    sender_id TEXT,
                    sender_name TEXT,
                    text TEXT,
                    msg_type TEXT,
                    ts INTEGER,
                    is_outgoing INTEGER,
                    raw_json TEXT,
                    text_folded TEXT NOT NULL DEFAULT '',
                    sender_name_folded TEXT NOT NULL DEFAULT '',
                    is_recalled INTEGER NOT NULL DEFAULT 0
                );
                CREATE INDEX idx_thread_ts ON messages(thread_id, ts);
                CREATE INDEX idx_messages_thread_ts_id ON messages(thread_id, ts DESC, msg_id DESC);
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
                    muted_until INTEGER,
                    is_archived INTEGER NOT NULL DEFAULT 0,
                    last_seen_react_id TEXT,
                    delivered_msg_id TEXT NOT NULL DEFAULT '',
                    read_msg_id TEXT NOT NULL DEFAULT ''
                );
                CREATE TABLE sync_state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                CREATE TABLE pending_mutations (
                    entity_id TEXT NOT NULL,
                    op_kind TEXT NOT NULL,
                    thread_id TEXT NOT NULL,
                    is_group INTEGER NOT NULL,
                    payload_json TEXT NOT NULL,
                    client_updated_at_ms INTEGER NOT NULL,
                    attempt_count INTEGER NOT NULL DEFAULT 0,
                    last_error TEXT,
                    PRIMARY KEY (entity_id, op_kind)
                );
                CREATE TABLE quick_messages (
                    id INTEGER PRIMARY KEY NOT NULL,
                    keyword TEXT NOT NULL,
                    title TEXT NOT NULL DEFAULT '',
                    message_params TEXT NOT NULL DEFAULT '',
                    msg_type INTEGER NOT NULL DEFAULT 0,
                    media_json TEXT,
                    raw_json TEXT NOT NULL,
                    created_ts INTEGER NOT NULL DEFAULT 0,
                    updated_ts INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO messages (msg_id, thread_id, text, msg_type, ts, is_outgoing, raw_json)
                VALUES
                    ('m1', 't1', 'hello', 'chat.text', 100, 0, '{"client_message_id":"cli_100"}'),
                    ('m2', 't1', 'legacy', 'chat.text', 200, 0, '{"cliMsgId":200999}'),
                    ('m3', 't1', 'broken', 'chat.text', 300, 0, '{not-json');
                PRAGMA user_version = 10;"#,
            )
            .unwrap();
        }

        let store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        let ver: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);

        let old_idx: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_thread_ts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(old_idx, 0, "redundant idx_thread_ts should be dropped");

        let new_idx: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_messages_thread_client_msg_id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(new_idx, 1);

        let found_m1 = store
            .find_message_by_id_or_client_id("t1", "", "cli_100")
            .unwrap()
            .expect("m1 should resolve via backfilled client_msg_id");
        assert_eq!(found_m1.msg_id, "m1");

        let found_m2 = store
            .find_message_by_id_or_client_id("t1", "", "200999")
            .unwrap()
            .expect("m2 should resolve via backfilled cliMsgId");
        assert_eq!(found_m2.msg_id, "m2");

        let found_m3 = store
            .find_message_by_id_or_client_id("t1", "m3", "")
            .unwrap()
            .expect("m3 should resolve via msg_id");
        assert_eq!(found_m3.msg_id, "m3");
    }
}
