use std::collections::{HashMap, HashSet};

use anyhow::Result;

use super::db::{open_readonly_snapshot, PrivateTempDir, PrivateTempFile};
use super::models::{MessageStore, StoredMessage, StoredThread};
use super::thread_cache::{load_threads_cache, merge_thread_updates_in_memory, save_threads_cache};
use super::threads::{persist_threads, upsert_thread_on_conn};
use alolite_common::data_dir::AppPaths;
use alolite_protocol::messaging::threads::{is_generic_thread_name, Thread};
use alolite_protocol::sync::{
    build_synced_message_content, is_excluded_archive_msg_type, parse_bin_net_tlv,
    ParsedProtoPartition,
};
use alolite_protocol::wire::strip_group_prefix;

#[derive(Debug, Clone)]
pub struct RawArchiveRow {
    pub sender_id_num: i64,
    pub cli_msg_id: i64,
    pub glb_msg_id: i64,
    pub msg_type_num: i64,
    pub ts: i64,
    pub content_opt: Option<String>,
    pub bin_net_opt: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct ConvArchive {
    pub stem_fid: Option<i64>,
    pub stem_gid: Option<i64>,
    pub rows: Vec<RawArchiveRow>,
}

pub fn extract_conv_archives_from_entries(
    db_entries: Vec<(String, Vec<u8>)>,
    raw_uid: Option<i64>,
) -> Result<(Vec<ConvArchive>, Vec<i64>, Vec<i64>)> {
    let temp_dir = PrivateTempDir::new("alolite_sync")?;

    let mut fids = Vec::new();
    let mut gids = Vec::new();
    if let Some(uid) = raw_uid.filter(|&u| u > 0) {
        fids.push(uid);
    }
    let mut archives = Vec::with_capacity(db_entries.len());

    for (name, db_bytes) in db_entries {
        let stem = name.trim_end_matches(".db");
        let (stem_fid, stem_gid) = if let Some(rest) = stem.strip_prefix("group_") {
            let gid = rest.parse::<i64>().ok().filter(|&id| id > 0);
            if let Some(g) = gid {
                gids.push(g);
            }
            (None, gid)
        } else {
            let fid = stem.parse::<i64>().ok().filter(|&id| id > 0);
            if let Some(f) = fid {
                fids.push(f);
            }
            (fid, None)
        };
        if stem_fid.is_none() && stem_gid.is_none() {
            continue;
        }
        let Ok(scratch_file) = PrivateTempFile::from_bytes_in(temp_dir.path(), "conv", &db_bytes)
        else {
            continue;
        };
        let Ok(conn) = open_readonly_snapshot(scratch_file.path()) else {
            continue;
        };
        let mut rows_out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT SenderId, CliMsgId, GlbMsgId, MsgStatus, MsgType, TimeStamp, MsgContent, BinNet
             FROM ChatContent
             WHERE MsgStatus > 0
             ORDER BY TimeStamp ASC",
        ) {
            if let Ok(mapped) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<Vec<u8>>>(7)?,
                ))
            }) {
                for r in mapped.flatten() {
                    let (
                        sender_id_num,
                        cli_msg_id,
                        glb_msg_id,
                        status,
                        msg_type_num,
                        ts,
                        content_opt,
                        bin_net_opt,
                    ) = r;
                    if status <= 0 || is_excluded_archive_msg_type(msg_type_num) {
                        continue;
                    }
                    if sender_id_num > 0 {
                        fids.push(sender_id_num);
                    }
                    if let Some(bn) = &bin_net_opt {
                        if let Some(parsed) = parse_bin_net_tlv(bn) {
                            if let Some(oid) =
                                parsed.quote.and_then(|q| q.owner_id).filter(|&id| id > 0)
                            {
                                fids.push(oid);
                            }
                        }
                    }
                    rows_out.push(RawArchiveRow {
                        sender_id_num,
                        cli_msg_id,
                        glb_msg_id,
                        msg_type_num,
                        ts,
                        content_opt,
                        bin_net_opt,
                    });
                }
            }
        }
        drop(conn);
        if !rows_out.is_empty() {
            archives.push(ConvArchive {
                stem_fid,
                stem_gid,
                rows: rows_out,
            });
        }
    }
    drop(temp_dir);
    Ok((archives, fids, gids))
}

struct ArchiveIngestContext {
    resolved_my_raw_uid: Option<i64>,
    known_names: HashMap<String, String>,
    stored_group_ids: HashSet<String>,
    cached_group_ids: HashSet<String>,
}

fn build_archive_ingest_context(
    store: &MessageStore,
    cached_threads: &[Thread],
    fid_map: &HashMap<i64, String>,
    my_uid: &str,
    raw_uid: Option<i64>,
) -> Result<ArchiveIngestContext> {
    let resolved_my_raw_uid = raw_uid.filter(|&u| u > 0).or_else(|| {
        (!my_uid.is_empty())
            .then(|| {
                fid_map
                    .iter()
                    .find(|(_, mapped_uid)| mapped_uid.as_str() == my_uid)
                    .map(|(&fid, _)| fid)
            })
            .flatten()
    });

    let mut known_names: HashMap<String, String> = HashMap::new();
    let mut stored_group_ids: HashSet<String> = HashSet::new();
    for st in store.all_threads()? {
        if st.is_group && !st.thread_id.is_empty() {
            stored_group_ids.insert(st.thread_id.clone());
        }
        if !st.thread_id.is_empty() && !is_generic_thread_name(&st.name) {
            known_names.insert(st.thread_id.clone(), st.name.clone());
            if st.is_group {
                known_names.insert(strip_group_prefix(&st.thread_id).to_string(), st.name);
            }
        }
    }
    let mut cached_group_ids: HashSet<String> = HashSet::new();
    for t in cached_threads {
        if t.is_group && !t.id.is_empty() {
            cached_group_ids.insert(t.id.clone());
        }
        if !t.id.is_empty() && !is_generic_thread_name(&t.name) {
            known_names.insert(t.id.clone(), t.name.clone());
            if t.is_group {
                known_names.insert(strip_group_prefix(&t.id).to_string(), t.name.clone());
            }
        }
    }

    Ok(ArchiveIngestContext {
        resolved_my_raw_uid,
        known_names,
        stored_group_ids,
        cached_group_ids,
    })
}

fn resolve_archive_thread(
    conv: &ConvArchive,
    ctx: &ArchiveIngestContext,
    fid_map: &HashMap<i64, String>,
    gid_map: &HashMap<i64, String>,
) -> Option<StoredThread> {
    let is_group = conv.stem_gid.is_some();
    let raw_tid = if is_group {
        conv.stem_gid.and_then(|g| gid_map.get(&g)).cloned()?
    } else {
        conv.stem_fid.and_then(|f| fid_map.get(&f)).cloned()?
    };

    let clean_tid = strip_group_prefix(&raw_tid).to_string();
    let g_prefixed = format!("g{clean_tid}");
    let thread_id = if is_group && ctx.stored_group_ids.contains(&clean_tid) {
        clean_tid.clone()
    } else if is_group
        && (ctx.stored_group_ids.contains(&g_prefixed)
            || ctx.cached_group_ids.contains(&g_prefixed))
    {
        g_prefixed.clone()
    } else {
        raw_tid
    };

    let max_ts = conv.rows.iter().map(|r| r.ts).max().unwrap_or(0);
    let name = ctx
        .known_names
        .get(&thread_id)
        .or_else(|| is_group.then(|| ctx.known_names.get(&clean_tid)).flatten())
        .or_else(|| is_group.then(|| ctx.known_names.get(&g_prefixed)).flatten())
        .cloned()
        .unwrap_or_else(|| {
            if is_group {
                format!("Nhóm {thread_id}")
            } else {
                format!("Người dùng {thread_id}")
            }
        });

    Some(StoredThread {
        thread_id,
        name,
        is_group,
        last_ts: max_ts,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "maps a single archive message row using shared ingest context"
)]
fn build_archive_stored_message(
    row: RawArchiveRow,
    thread_id: &str,
    is_group: bool,
    ctx: &ArchiveIngestContext,
    fid_map: &HashMap<i64, String>,
    my_uid: &str,
    my_name: &str,
) -> Option<StoredMessage> {
    let mapped_sender = fid_map.get(&row.sender_id_num).cloned();
    let is_outgoing = row.sender_id_num == 0
        || ctx.resolved_my_raw_uid == Some(row.sender_id_num)
        || (!my_uid.is_empty() && mapped_sender.as_deref() == Some(my_uid));

    let sender_id = if is_outgoing {
        my_uid.to_string()
    } else if let Some(ms) = mapped_sender {
        ms
    } else if is_group {
        row.sender_id_num.to_string()
    } else {
        thread_id.to_string()
    };

    let sender_name = if is_outgoing {
        my_name.to_string()
    } else {
        ctx.known_names.get(&sender_id).cloned().unwrap_or_default()
    };

    let msg_id = if row.glb_msg_id > 0 {
        row.glb_msg_id.to_string()
    } else {
        row.cli_msg_id.to_string()
    };
    if msg_id.is_empty() || msg_id == "0" {
        return None;
    }

    let (text, msg_type, mut raw_json) = build_synced_message_content(
        row.msg_type_num,
        row.content_opt.as_deref(),
        row.bin_net_opt.as_deref(),
        fid_map,
    );
    if text.is_empty() && raw_json.is_empty() {
        return None;
    }
    if row.cli_msg_id > 0 {
        if raw_json.is_empty() {
            raw_json = serde_json::json!({
                "client_message_id": row.cli_msg_id.to_string()
            })
            .to_string();
        } else if let Ok(serde_json::Value::Object(mut map)) =
            serde_json::from_str::<serde_json::Value>(&raw_json)
        {
            map.entry("client_message_id")
                .or_insert_with(|| serde_json::json!(row.cli_msg_id.to_string()));
            raw_json = serde_json::Value::Object(map).to_string();
        }
    }

    Some(StoredMessage {
        msg_id,
        thread_id: thread_id.to_string(),
        sender_id,
        sender_name,
        text,
        msg_type,
        ts: row.ts,
        is_outgoing,
        raw_json,
        is_recalled: false,
    })
}

/// `INV-4`: message rows are deduplicated idempotently by `msg_id`.
#[allow(
    clippy::too_many_arguments,
    reason = "ingests unpacked mobile backup archives with identity maps"
)]
pub fn commit_conv_archives_to_store(
    store: &mut MessageStore,
    cached_threads: &mut Vec<Thread>,
    conv_archives: Vec<ConvArchive>,
    fid_map: &HashMap<i64, String>,
    gid_map: &HashMap<i64, String>,
    my_uid: &str,
    my_name: &str,
    raw_uid: Option<i64>,
) -> Result<usize> {
    let ctx = build_archive_ingest_context(store, cached_threads, fid_map, my_uid, raw_uid)?;

    let imported = store.with_immediate_tx(|store| {
        let mut imported = 0usize;
        for conv in conv_archives {
            let Some(thread) = resolve_archive_thread(&conv, &ctx, fid_map, gid_map) else {
                continue;
            };
            store.upsert_thread(&thread)?;

            for row in conv.rows {
                let Some(sm) = build_archive_stored_message(
                    row,
                    &thread.thread_id,
                    thread.is_group,
                    &ctx,
                    fid_map,
                    my_uid,
                    my_name,
                ) else {
                    continue;
                };
                if store.upsert_message(&sm)? {
                    imported += 1;
                }
            }
        }
        Ok(imported)
    })?;

    if let Err(err) = store.hydrate_threads(cached_threads, 50) {
        alolite_common::logger::log_error(
            "storage::sync_ingest",
            &format!("hydrate_threads: {err}"),
        );
    }
    Ok(imported)
}

#[allow(
    clippy::too_many_arguments,
    reason = "commits unpacked mobile backup archives and updates threads cache"
)]
pub fn commit_mobile_backup_in_store(
    store: &mut MessageStore,
    paths: &AppPaths,
    my_uid: &str,
    my_name: &str,
    conv_archives: Vec<ConvArchive>,
    fid_map: &HashMap<i64, String>,
    gid_map: &HashMap<i64, String>,
    raw_uid: Option<i64>,
    persist_cache: bool,
) -> Result<(usize, Vec<Thread>)> {
    let mut cached_threads = if persist_cache {
        load_threads_cache(paths, my_uid)
    } else {
        Vec::new()
    };
    let imported = commit_conv_archives_to_store(
        store,
        &mut cached_threads,
        conv_archives,
        fid_map,
        gid_map,
        my_uid,
        my_name,
        raw_uid,
    )?;
    if persist_cache {
        save_threads_cache(paths, my_uid, &cached_threads);
    }
    Ok((imported, cached_threads))
}

pub fn persist_resolved_thread_names_in_store(
    store: &mut MessageStore,
    threads: &[Thread],
) -> Result<()> {
    let tx = store
        .conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for t in threads {
        if !t.id.is_empty() && !is_generic_thread_name(&t.name) {
            let last_ts = t.messages.last().map(|m| m.ts).unwrap_or(0);
            upsert_thread_on_conn(
                &tx,
                &StoredThread {
                    thread_id: t.id.clone(),
                    name: t.name.clone(),
                    is_group: t.is_group,
                    last_ts,
                },
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// `INV-4`: batches all Sync V2 partition upserts inside a single `BEGIN IMMEDIATE` transaction.
pub fn commit_sync_v2_messages_in_store(
    store: &mut MessageStore,
    paths: &AppPaths,
    uin: &str,
    my_name: &str,
    partitions: Vec<ParsedProtoPartition>,
    persist_cache: bool,
) -> Result<usize> {
    let imported = store.with_immediate_tx(|store| {
        let mut imported = 0usize;
        for part in partitions {
            let thread_id = part.id.clone();
            for m in part.messages {
                let is_outgoing = m.sender_id == uin;
                let sender_name = if is_outgoing {
                    my_name.to_string()
                } else {
                    String::new()
                };
                let msg_id = if !m.global_id.is_empty() && m.global_id != "0" {
                    m.global_id
                } else {
                    m.client_id.to_string()
                };

                let raw_json = if m.client_id > 0 {
                    serde_json::json!({
                        "client_message_id": m.client_id.to_string()
                    })
                    .to_string()
                } else {
                    String::new()
                };

                let sm = StoredMessage {
                    msg_id,
                    thread_id: thread_id.clone(),
                    sender_id: if is_outgoing {
                        uin.to_string()
                    } else if !m.sender_id.is_empty() && m.sender_id != "0" {
                        m.sender_id.clone()
                    } else {
                        thread_id.clone()
                    },
                    sender_name,
                    text: m.content,
                    msg_type: "webchat".into(),
                    ts: m.timestamp as i64,
                    is_outgoing,
                    raw_json,
                    is_recalled: false,
                };

                if store.upsert_message(&sm)? {
                    imported += 1;
                }
            }
        }
        Ok(imported)
    })?;

    if persist_cache {
        let mut cached_threads = load_threads_cache(paths, uin);
        if let Err(err) = store.hydrate_threads(&mut cached_threads, 50) {
            alolite_common::logger::log_error(
                "storage::sync_ingest",
                &format!("hydrate_threads: {err}"),
            );
        }
        save_threads_cache(paths, uin, &cached_threads);
    }

    for temp_file in paths.sync_v2_temp_files() {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort sync v2 temp file cleanup"
        )]
        let _ = std::fs::remove_file(temp_file);
    }

    Ok(imported)
}

pub fn commit_phone_sync_in_store(
    store: &mut MessageStore,
    paths: &AppPaths,
    uin: &str,
    threads: &[Thread],
    persist_cache: bool,
) -> Result<(usize, Vec<Thread>)> {
    let n = persist_threads(store, threads)?;
    let mut merged = if persist_cache {
        load_threads_cache(paths, uin)
    } else {
        Vec::new()
    };
    merge_thread_updates_in_memory(&mut merged, threads);
    let _ = store.hydrate_threads(&mut merged, MessageStore::PRELOAD_MSGS)?;
    if persist_cache {
        save_threads_cache(paths, uin, &merged);
    }
    Ok((n, merged))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alolite_protocol::messaging::ChatMessage;

    #[test]
    fn commit_phone_sync_preserves_concurrent_backup_messages_and_hydrates_threads() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let db_path = dir.path().join("sync-test.db");
        let uin = "uin-test";

        {
            let mut store = MessageStore::open(&db_path).unwrap();
            let backup_threads = vec![
                Thread {
                    id: "10001".into(),
                    name: "Alice".into(),
                    preview: "msg two".into(),
                    messages: vec![
                        ChatMessage {
                            id: "msg-1".into(),
                            sender: "Alice".into(),
                            sender_id: Some("10001".into()),
                            text: "msg one".into(),
                            ts: 1_700_000_001_000,
                            ..Default::default()
                        },
                        ChatMessage {
                            id: "msg-2".into(),
                            sender: "Alice".into(),
                            sender_id: Some("10001".into()),
                            text: "msg two".into(),
                            ts: 1_700_000_002_000,
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                Thread {
                    id: "10002".into(),
                    name: "Bob".into(),
                    preview: "msg three".into(),
                    messages: vec![ChatMessage {
                        id: "msg-3".into(),
                        sender: "Bob".into(),
                        sender_id: Some("10002".into()),
                        text: "msg three".into(),
                        ts: 1_700_000_003_000,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ];
            persist_threads(&mut store, &backup_threads).unwrap();
            save_threads_cache(&paths, uin, &backup_threads);
        }

        let stale_snapshot = vec![
            Thread {
                id: "10001".into(),
                name: "Người dùng 10001".into(),
                messages: Vec::new(),
                ..Default::default()
            },
            Thread {
                id: "t_cloud".into(),
                name: "Cloud của tôi".into(),
                preview: "msg four".into(),
                messages: vec![ChatMessage {
                    id: "msg-4".into(),
                    sender: "Me".into(),
                    sender_id: Some(uin.into()),
                    text: "msg four".into(),
                    ts: 1_700_000_004_000,
                    is_outgoing: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        ];

        let mut store = MessageStore::open(&db_path).unwrap();
        let (added, hydrated) =
            commit_phone_sync_in_store(&mut store, &paths, uin, &stale_snapshot, true).unwrap();
        assert_eq!(added, 1);

        let dm = hydrated.iter().find(|t| t.id == "10001").unwrap();
        assert_eq!(dm.name, "Alice");
        assert_eq!(dm.messages.len(), 2); // (INV-4)

        let backup_only = hydrated.iter().find(|t| t.id == "10002").unwrap();
        assert_eq!(backup_only.messages.len(), 1); // (INV-4)

        let cloud = hydrated.iter().find(|t| t.id == "t_cloud").unwrap();
        assert_eq!(cloud.messages.len(), 1); // (INV-4)

        let reloaded = load_threads_cache(&paths, uin);
        assert_eq!(reloaded.len(), 3); // (INV-4)
        assert_eq!(
            reloaded
                .iter()
                .find(|t| t.id == "10001")
                .unwrap()
                .messages
                .len(),
            2
        );
        assert_eq!(
            reloaded
                .iter()
                .find(|t| t.id == "10002")
                .unwrap()
                .messages
                .len(),
            1
        );
        assert_eq!(
            reloaded
                .iter()
                .find(|t| t.id == "t_cloud")
                .unwrap()
                .messages
                .len(),
            1
        );

        let mem_dir = tempfile::tempdir().unwrap();
        let mem_paths = AppPaths::new(mem_dir.path());
        let mut mem_store = MessageStore::open_in_memory().unwrap();
        let (_, mem_hydrated) = commit_phone_sync_in_store(
            &mut mem_store,
            &mem_paths,
            "uin-mem",
            &stale_snapshot,
            false,
        )
        .unwrap();
        assert_eq!(mem_hydrated.len(), 2);
        assert!(!mem_paths.threads_cache_file().exists());
        assert!(!mem_paths.account_threads_cache_file("uin-mem").exists());
    }

    #[test]
    fn commit_sync_v2_preserves_group_member_sender_id_and_client_id() {
        use alolite_protocol::sync::v2_proto::{ParsedProtoMsg, ParsedProtoPartition};

        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let mut store = MessageStore::open_in_memory().unwrap();
        let partitions = vec![ParsedProtoPartition {
            id: "group_555001".into(),
            messages: vec![ParsedProtoMsg {
                client_id: 1710000000123,
                global_id: "9001001".into(),
                sender_id: "800042".into(),
                content: "group member msg".into(),
                timestamp: 1710000000200,
                ..Default::default()
            }],
        }];

        let imported =
            commit_sync_v2_messages_in_store(&mut store, &paths, "900001", "Me", partitions, true)
                .unwrap();
        assert_eq!(imported, 1);
        let msgs = store.messages_for("group_555001", 10).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].sender_id, "800042");
        assert!(msgs[0].raw_json.contains("1710000000123"));
    }

    #[test]
    fn commit_sync_v2_messages_rolls_back_atomically_on_mid_batch_error() {
        use alolite_protocol::sync::v2_proto::{ParsedProtoMsg, ParsedProtoPartition};

        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let mut store = MessageStore::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER fail_second_msg BEFORE INSERT ON messages
                 WHEN NEW.msg_id = '9001002'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected mid-batch failure');
                 END;",
            )
            .unwrap();

        let partitions = vec![ParsedProtoPartition {
            id: "10001".into(),
            messages: vec![
                ParsedProtoMsg {
                    client_id: 1,
                    global_id: "9001001".into(),
                    sender_id: "10001".into(),
                    content: "first msg".into(),
                    timestamp: 1_710_000_000_100,
                    ..Default::default()
                },
                ParsedProtoMsg {
                    client_id: 2,
                    global_id: "9001002".into(),
                    sender_id: "10001".into(),
                    content: "failing msg".into(),
                    timestamp: 1_710_000_000_200,
                    ..Default::default()
                },
            ],
        }];

        let err =
            commit_sync_v2_messages_in_store(&mut store, &paths, "900001", "Me", partitions, false);
        assert!(err.is_err()); // (INV-4)
        assert!(store.is_autocommit());
        assert!(store.messages_for("10001", 10).unwrap().is_empty()); // (INV-4)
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
}
