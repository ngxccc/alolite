use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

pub mod crypto;
pub mod payload;

pub use crypto::*;
pub use payload::*;

use super::db::{open_readonly_snapshot, PrivateTempFile};
use super::models::{MessageStore, StoredMessage, StoredThread};
use super::threads::persist_threads;
use alolite_common::keyring_store::MasterKeyStore;
use alolite_protocol::messaging::Thread;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub threads_imported: usize,
    pub messages_imported: usize,
    pub sources_read: Vec<String>,
}

fn log_import_warn(context: &str, err: &anyhow::Error) {
    alolite_common::logger::log_tag(
        "storage::importer",
        alolite_common::logger::LogLevel::Warn,
        &format!("{context}: {err}"),
    );
}

fn copy_store_into_dst(
    src_store: &MessageStore,
    dst: &mut MessageStore,
    file_path: &std::path::Path,
    report: &mut ImportReport,
) -> Result<()> {
    let src_threads = src_store.all_threads().unwrap_or_default();
    let msg_sql = format!(
        "SELECT {} FROM messages ORDER BY ts ASC",
        StoredMessage::SELECT_COLS
    );
    let (tc, mc) = dst.with_immediate_tx(|dst| {
        let mut t_cnt = 0;
        let mut m_cnt = 0;
        for st in &src_threads {
            dst.upsert_thread(st)?;
            t_cnt += 1;
        }
        let mut stmt = src_store.conn.prepare(&msg_sql)?;
        let rows = stmt.query_map([], StoredMessage::from_row)?;
        for r in rows {
            let sm = r?;
            if dst.upsert_message(&sm)? {
                m_cnt += 1;
            }
        }
        Ok((t_cnt, m_cnt))
    })?;

    report.threads_imported += tc;
    report.messages_imported += mc;
    report.sources_read.push(
        file_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
    );
    Ok(())
}

pub fn import_history_from_path(
    src: &std::path::Path,
    dst_db_path: impl AsRef<std::path::Path>,
) -> Result<ImportReport> {
    import_history_from_path_with_keyring(src, dst_db_path, &MasterKeyStore::default())
}

pub fn import_history_from_path_with_keyring(
    src: &std::path::Path,
    dst_db_path: impl AsRef<std::path::Path>,
    key_store: &MasterKeyStore,
) -> Result<ImportReport> {
    let dst_db_path = dst_db_path.as_ref();
    if !src.exists() {
        anyhow::bail!("Đường dẫn nguồn không tồn tại: {}", src.display());
    }
    let mut dst = MessageStore::open_with_keyring(dst_db_path, key_store)?;
    let mut report = ImportReport::default();

    let mut files_to_import = Vec::new();
    if src.is_dir() {
        for candidate in [
            alolite_common::data_dir::LEGACY_HISTORY_DB_FILENAME,
            "ctdozlite_history.db",
            alolite_common::data_dir::THREADS_CACHE_FILENAME,
            "export.json",
        ] {
            let p = src.join(candidate);
            if p.is_file() {
                files_to_import.push(p);
            }
        }
        if let Ok(entries) = std::fs::read_dir(src) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() && !files_to_import.contains(&p) {
                    if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                        if matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "db" | "sqlite" | "sqlite3" | "json"
                        ) {
                            files_to_import.push(p);
                        }
                    }
                }
            }
        }
    } else {
        files_to_import.push(src.to_path_buf());
    }

    if files_to_import.is_empty() {
        anyhow::bail!(
            "Không tìm thấy tệp dữ liệu lịch sử (.db, .sqlite, .json) trong {}",
            src.display()
        );
    }

    for file_path in files_to_import {
        if let Ok(canon_src) = std::fs::canonicalize(&file_path) {
            if let Ok(canon_dst) = std::fs::canonicalize(dst_db_path) {
                if canon_src == canon_dst {
                    continue;
                }
            }
        }
        let bytes = std::fs::read(&file_path)?;
        if bytes.starts_with(b"SQLite format 3") {
            let src_store = MessageStore::open_unencrypted(&file_path)?;
            copy_store_into_dst(&src_store, &mut dst, &file_path, &mut report)?;
        } else if let Ok(text) = std::str::from_utf8(&bytes) {
            if let Ok(threads) = serde_json::from_str::<Vec<Thread>>(text) {
                let added = persist_threads(&mut dst, &threads)?;
                report.threads_imported += threads.len();
                report.messages_imported += added;
                report.sources_read.push(
                    file_path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into(),
                );
            } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(text) {
                if let Some(arr) = val.get("threads").and_then(|v| v.as_array()) {
                    let threads: Vec<Thread> = arr
                        .iter()
                        .filter_map(|item| serde_json::from_value(item.clone()).ok())
                        .collect();
                    if !threads.is_empty() {
                        let added = persist_threads(&mut dst, &threads)?;
                        report.threads_imported += threads.len();
                        report.messages_imported += added;
                        report.sources_read.push(
                            file_path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into(),
                        );
                    }
                }
            }
        } else if bytes.len() >= 4096 {
            if let Some(decrypted_bytes) = try_decrypt_zalo_pc_database(&bytes) {
                match PrivateTempFile::from_bytes("alolite_import", &decrypted_bytes) {
                    Ok(tmp) => {
                        let file_label = file_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string();
                        // Scope Connection so it drops before PrivateTempFile cleans up on Windows.
                        let res = {
                            open_readonly_snapshot(tmp.path()).and_then(|src_conn| {
                                import_official_zalo_pc_db(
                                    &src_conn,
                                    &mut dst,
                                    &file_path,
                                    &mut report,
                                )
                            })
                        };
                        if let Err(err) = res {
                            log_import_warn(
                                &format!("failed to import decrypted DB {file_label}"),
                                &err,
                            );
                        }
                    }
                    Err(err) => log_import_warn("failed to stage decrypted DB temp file", &err),
                }
            } else if let Ok(src_store) =
                MessageStore::open_with_keyring_readonly(&file_path, key_store)
            {
                copy_store_into_dst(&src_store, &mut dst, &file_path, &mut report)?;
            }
        }
    }

    if src.is_dir() {
        if let Err(err) = scan_and_import_zalo_data_dir(src, &mut dst, &mut report) {
            log_import_warn("failed to scan Zalo data directory", &err);
        }
    }

    Ok(report)
}

fn scan_and_import_zalo_data_dir(
    root: &std::path::Path,
    dst: &mut MessageStore,
    report: &mut ImportReport,
) -> Result<()> {
    let mut cipher_key = recover_zalo_localstorage_key(root);
    if cipher_key.is_empty() {
        cipher_key = crypto::FALLBACK_ZALO_PC_CIPHER_KEY.to_string();
    }

    let mut message_dirs = Vec::new();
    let mut index_files = Vec::new();

    let prod = root.join("Database").join("_production");
    if let Ok(entries) = std::fs::read_dir(&prod) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let msg_dir = p.join("Core").join("Message");
                if msg_dir.is_dir() {
                    message_dirs.push(msg_dir);
                }
                let idx_file = p.join("Core").join("Index.db");
                if idx_file.is_file() {
                    index_files.push(idx_file);
                }
            }
        }
    }

    let mut id_to_name: std::collections::HashMap<String, (String, bool)> =
        std::collections::HashMap::new();
    for idx_path in index_files {
        if let Ok(bytes) = std::fs::read(&idx_path) {
            if let Some(dec) = decrypt_sqlcipher_bytes(&bytes, cipher_key.as_bytes()) {
                match PrivateTempFile::from_bytes("alolite_idx", &dec) {
                    Ok(tmp) => {
                        let res = {
                            open_readonly_snapshot(tmp.path())
                                .and_then(|conn| query_names_from_index_db(&conn, &mut id_to_name))
                        };
                        if let Err(err) = res {
                            log_import_warn("failed to read contact names from Index.db", &err);
                        }
                    }
                    Err(err) => log_import_warn("failed to stage Index.db temp file", &err),
                }
            }
        }
    }

    for msg_dir in message_dirs {
        if let Ok(entries) = std::fs::read_dir(msg_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("db") {
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or_default()
                        .to_string();
                    if let Ok(bytes) = std::fs::read(&p) {
                        if let Some(dec) = decrypt_sqlcipher_bytes(&bytes, cipher_key.as_bytes()) {
                            match PrivateTempFile::from_bytes("alolite_msg", &dec) {
                                Ok(tmp) => {
                                    let thread_id = stem.clone();
                                    let (t_name, is_group) =
                                        id_to_name.get(&thread_id).cloned().unwrap_or_else(|| {
                                            (
                                                format!("Người dùng {thread_id}"),
                                                thread_id.starts_with('g'),
                                            )
                                        });
                                    let res = {
                                        open_readonly_snapshot(tmp.path()).and_then(|conn| {
                                            import_message_table(
                                                &conn,
                                                dst,
                                                &thread_id,
                                                &t_name,
                                                is_group,
                                                &cipher_key,
                                                report,
                                            )
                                        })
                                    };
                                    if let Err(err) = res {
                                        log_import_warn(
                                            &format!(
                                                "failed to import message table for thread {thread_id}"
                                            ),
                                            &err,
                                        );
                                    }
                                }
                                Err(err) => {
                                    log_import_warn("failed to stage message DB temp file", &err)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

fn read_friend_names_from_table(
    conn: &Connection,
    table: &str,
    out: &mut std::collections::HashMap<String, (String, bool)>,
) -> Result<()> {
    let sql = format!("SELECT userId, displayName, zaloName FROM {table}");
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return Ok(());
    };
    let rows = stmt.query_map([], |r| {
        let uid: String = r.get(0)?;
        let dname: String = r.get(1).unwrap_or_default();
        let zname: String = r.get(2).unwrap_or_default();
        let name = if !zname.is_empty() { zname } else { dname };
        Ok((uid, name))
    })?;
    for r in rows.flatten() {
        if !r.0.is_empty() && !r.1.is_empty() {
            out.insert(r.0, (r.1, false));
        }
    }
    Ok(())
}

fn query_names_from_index_db(
    conn: &Connection,
    out: &mut std::collections::HashMap<String, (String, bool)>,
) -> Result<()> {
    for table in ["friends_info", "friend"] {
        read_friend_names_from_table(conn, table, out)?;
    }
    if let Ok(mut stmt) = conn.prepare("SELECT userId, displayName FROM [group]") {
        let rows = stmt.query_map([], |r| {
            let uid: String = r.get(0)?;
            let dname: String = r.get(1).unwrap_or_default();
            Ok((uid, dname))
        })?;
        for r in rows.flatten() {
            if !r.0.is_empty() && !r.1.is_empty() {
                let mut gid = r.0.clone();
                out.insert(gid.clone(), (r.1.clone(), true));
                if !gid.starts_with('g') {
                    gid.insert(0, 'g');
                    out.insert(gid, (r.1, true));
                }
            }
        }
    }
    Ok(())
}

fn import_message_table(
    src_conn: &Connection,
    dst: &mut MessageStore,
    thread_id: &str,
    thread_name: &str,
    is_group: bool,
    cipher_key: &str,
    report: &mut ImportReport,
) -> Result<()> {
    let mut stmt = match src_conn.prepare(
        "SELECT msgId, cliMsgId, fromUid, toUid, dName, msgType, sendDttm, message, quote
         FROM message ORDER BY CAST(sendDttm AS INTEGER) ASC",
    ) {
        Ok(s) => s,
        Err(_) => return Ok(()),
    };

    let mut msgs = Vec::new();
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0).unwrap_or_default(),
            row.get::<_, String>(1).unwrap_or_default(),
            row.get::<_, String>(2).unwrap_or_default(),
            row.get::<_, String>(3).unwrap_or_default(),
            row.get::<_, String>(4).unwrap_or_default(),
            row.get::<_, i64>(5).unwrap_or(1),
            row.get::<_, String>(6).unwrap_or_default(),
            row.get::<_, String>(7).unwrap_or_default(),
            row.get::<_, Option<String>>(8).unwrap_or_default(),
        ))
    })?;

    for r in rows.flatten() {
        let (msg_id, cli_msg_id, from_uid, _to_uid, dname, mtype, send_dttm, raw_msg, quote_str) =
            r;
        let ts: i64 = send_dttm.parse().unwrap_or(0);
        let is_outgoing = from_uid == "0" || from_uid.is_empty();
        let (text, mut meta) = decode_zalo_cipher_payload_with_meta(&raw_msg, cipher_key, mtype);
        if let Some(q) = quote_str {
            if !q.is_empty() {
                meta.insert("quote".into(), serde_json::Value::String(q));
            }
        }
        let msg_type_str = match mtype {
            1 => "chat.text",
            2 => "chat.photo",
            4 => "chat.sticker",
            6 => "chat.link",
            18 => "chat.video",
            19 => "chat.file",
            _ => "chat.text",
        };
        msgs.push(StoredMessage {
            msg_id: if !msg_id.is_empty() {
                msg_id
            } else {
                cli_msg_id
            },
            thread_id: thread_id.to_string(),
            sender_id: from_uid,
            sender_name: if !dname.is_empty() {
                dname
            } else if is_outgoing {
                "Tôi".into()
            } else {
                thread_name.into()
            },
            text,
            msg_type: msg_type_str.to_string(),
            ts,
            is_outgoing,
            raw_json: if meta.is_empty() {
                String::new()
            } else {
                serde_json::Value::Object(meta).to_string()
            },
            is_recalled: false,
        });
    }

    if msgs.is_empty() {
        return Ok(());
    }

    let last_ts = msgs.iter().map(|m| m.ts).max().unwrap_or(0);
    let added = dst.with_immediate_tx(|dst| {
        dst.upsert_thread(&StoredThread {
            thread_id: thread_id.to_string(),
            name: thread_name.to_string(),
            is_group,
            last_ts,
        })?;
        let mut count = 0usize;
        for m in &msgs {
            if dst.upsert_message(m)? {
                count += 1;
            }
        }
        Ok(count)
    })?;

    report.threads_imported += 1;
    report.messages_imported += added;
    report
        .sources_read
        .push(format!("ZaloPC: {thread_name} ({thread_id})"));
    Ok(())
}

fn import_official_zalo_pc_db(
    src_conn: &Connection,
    dst: &mut MessageStore,
    file_path: &std::path::Path,
    report: &mut ImportReport,
) -> Result<()> {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("import_pc");
    import_message_table(
        src_conn,
        dst,
        stem,
        stem,
        stem.starts_with('g'),
        crypto::FALLBACK_ZALO_PC_CIPHER_KEY,
        report,
    )
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use alolite_common::keyring_store::InMemoryKeyringBackend;
    use alolite_protocol::messaging::ChatMessage;
    use std::sync::Arc;

    #[test]
    fn import_history_from_path_migrates_sqlite_and_json_directory() {
        let dir = tempfile::tempdir().unwrap();
        let src_json = dir.path().join("threads_cache.json");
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

        let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));
        let dst_db = dir.path().join("imported.db");
        let rep = import_history_from_path_with_keyring(dir.path(), &dst_db, &key_store).unwrap();

        assert_eq!(rep.threads_imported, 1);
        assert_eq!(rep.messages_imported, 1);

        let store = MessageStore::open_with_keyring(&dst_db, &key_store).unwrap();
        let loaded = store.messages_for("t_json", 10).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, "Text from JSON");
    }

    #[test]
    fn query_names_from_index_db_reads_friends_and_groups() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE friends_info (userId TEXT, displayName TEXT, zaloName TEXT);
             INSERT INTO friends_info VALUES ('u1', 'Disp1', 'Zalo1');
             CREATE TABLE friend (userId TEXT, displayName TEXT, zaloName TEXT);
             INSERT INTO friend VALUES ('u2', 'Disp2', '');
             CREATE TABLE [group] (userId TEXT, displayName TEXT);
             INSERT INTO [group] VALUES ('1234', 'Core Team');",
        )
        .unwrap();

        let mut names = std::collections::HashMap::new();
        query_names_from_index_db(&conn, &mut names).unwrap();
        assert_eq!(names.get("u1"), Some(&("Zalo1".into(), false)));
        assert_eq!(names.get("u2"), Some(&("Disp2".into(), false)));
        assert_eq!(names.get("1234"), Some(&("Core Team".into(), true)));
        assert_eq!(names.get("g1234"), Some(&("Core Team".into(), true)));
    }

    #[test]
    fn import_message_table_rolls_back_atomically_on_mid_batch_error() {
        let src_conn = Connection::open_in_memory().unwrap();
        src_conn
            .execute_batch(
                "CREATE TABLE message (
                    msgId TEXT, cliMsgId TEXT, fromUid TEXT, toUid TEXT,
                    dName TEXT, msgType INTEGER, sendDttm TEXT, message TEXT, quote TEXT
                 );
                 INSERT INTO message VALUES ('m1', 'c1', 'u1', '0', 'Alice', 1, '1000', '', NULL);
                 INSERT INTO message VALUES ('m_bad', 'c2', 'u1', '0', 'Alice', 1, '2000', '', NULL);",
            )
            .unwrap();

        let mut dst = MessageStore::open_in_memory().unwrap();
        dst.conn
            .execute_batch(
                "CREATE TRIGGER fail_on_m_bad BEFORE INSERT ON messages
                 WHEN NEW.msg_id = 'm_bad'
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated import failure');
                 END;",
            )
            .unwrap();

        let mut report = ImportReport::default();
        let err = import_message_table(
            &src_conn,
            &mut dst,
            "t_atomic",
            "Alice",
            false,
            "",
            &mut report,
        )
        .unwrap_err();
        assert!(err.to_string().contains("simulated import failure"));
        assert!(dst.is_autocommit());
        assert!(dst.all_threads().unwrap().is_empty());
        assert!(dst.messages_for("t_atomic", 10).unwrap().is_empty());
        assert_eq!(report.threads_imported, 0);
        assert_eq!(report.messages_imported, 0);
    }
}
