use super::*;
use crate::core::engine::threads::prefs::ThreadPresentationPatch;
use alolite_protocol::messaging::polling::PollState;
use alolite_protocol::messaging::ChatMessage;
use alolite_protocol::socket::WsQueueState;

#[tokio::test]
async fn persist_poll_batch_rejects_stale_epoch_after_account_switch() {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("alolite_store_handle_test_{ts}"));
    std::fs::create_dir_all(&root).unwrap();
    let db_file = root.join("store.db");
    let db_str = db_file.to_string_lossy().to_string();

    let store = StoreHandle::new(AppPaths::new(&root), Some(db_str.clone()), "uin_a");
    let stale_epoch = store.current_epoch();
    let new_epoch = store.switch_account("uin_b");
    assert_ne!(stale_epoch, new_epoch);

    let res = store
        .persist_poll_batch_for(
            "uin_a",
            stale_epoch,
            vec![Thread {
                id: "t1".into(),
                name: "Alice".into(),
                ..Default::default()
            }],
            PollState::default(),
        )
        .await;

    assert!(matches!(res, Err(StoreError::StaleEpoch))); // (INV-3)
    assert_eq!(store.thread_count_for("uin_b").await, 0); // (INV-3)

    let ws_res = store
        .persist_ws_batch_for(
            "uin_a",
            stale_epoch,
            Vec::new(),
            Some(WsQueueState::default()),
        )
        .await;
    assert!(matches!(ws_res, Err(StoreError::StaleEpoch))); // (INV-3)

    drop(std::fs::remove_dir_all(&root));
}

#[tokio::test]
async fn persist_ws_batch_saves_and_reloads_cursor() {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("alolite_ws_handle_test_{ts}"));
    std::fs::create_dir_all(&root).unwrap();
    let db_file = root.join("ws.db");
    let db_str = db_file.to_string_lossy().to_string();

    let store = StoreHandle::new(AppPaths::new(&root), Some(db_str.clone()), "uin_a");
    let epoch = store.current_epoch();
    let mut ws = WsQueueState::default();
    ws.update_from_payload(
        511,
        1,
        &serde_json::json!({ "data": { "lastActionId": "9000001" } }),
    );

    store
        .persist_ws_batch_for("uin_a", epoch, Vec::new(), Some(ws.clone()))
        .await
        .unwrap();

    let reloaded = store.load_ws_queue_state_for("uin_a").await;
    assert_eq!(reloaded, ws);

    drop(std::fs::remove_dir_all(&root));
}

#[tokio::test]
async fn in_memory_store_skips_disk_threads_cache_writes() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let store = StoreHandle::new(paths.clone(), Some(":memory:".into()), "uin_mem");
    let epoch = store.current_epoch();
    let thread = Thread {
        id: "t_mem".into(),
        name: "Memory".into(),
        ..Default::default()
    };

    store.persist_threads(vec![thread.clone()]).await;
    store.mark_thread_unread("t_mem", true).await;
    store.mark_thread_seen("t_mem", "100").await;
    store
        .apply_thread_presentation_patches_for(
            "uin_mem",
            epoch,
            vec![
                ThreadPresentationPatch::pinned("t_mem", false, true),
                ThreadPresentationPatch::muted("t_mem", false, true, None),
                ThreadPresentationPatch::hidden("t_mem", false, true),
            ],
        )
        .await
        .unwrap();
    store
        .persist_poll_batch_for("uin_mem", epoch, vec![thread.clone()], PollState::default())
        .await
        .unwrap();
    store
        .persist_refresh_for("uin_mem", epoch, vec![thread.clone()], None)
        .await
        .unwrap();
    store
        .persist_ws_batch_for("uin_mem", epoch, vec![thread.clone()], None)
        .await
        .unwrap();
    store
        .persist_resolved_names_for("uin_mem", epoch, vec![thread])
        .await
        .unwrap();
    store.wipe_local_data().await;

    assert!(!paths.threads_cache_file().exists());
    assert!(!paths.account_threads_cache_file("uin_mem").exists());
}

#[tokio::test]
async fn run_epoch_guarded_rejects_mismatched_uin_even_with_current_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let store = StoreHandle::new(paths.clone(), Some(":memory:".into()), "uin_a");
    let epoch_a = store.current_epoch();

    let res = store
        .persist_poll_batch_for(
            "uin_b",
            epoch_a,
            vec![Thread {
                id: "t1".into(),
                name: "Leak".into(),
                ..Default::default()
            }],
            PollState::default(),
        )
        .await;

    assert!(matches!(res, Err(StoreError::StaleEpoch))); // (INV-3)
    assert!(!store.matches_account_epoch("uin_b", epoch_a));
    assert!(store.matches_account_epoch("uin_a", epoch_a));
}

#[tokio::test]
async fn concurrent_persist_alias_and_refresh_succeed_without_database_locked() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(
        alolite_common::keyring_store::InMemoryKeyringBackend::default(),
    ));
    let store = StoreHandle::with_key_store(paths, None, "uin_1", key_store);
    let epoch = store.current_epoch();
    let thread = Thread {
        id: "1001".into(),
        name: "Anh Minh".into(),
        messages: vec![ChatMessage {
            id: "m1".into(),
            sender: "Anh Minh".into(),
            sender_id: Some("1001".into()),
            text: "hello".into(),
            ts: 1_700_000_000_000,
            ..Default::default()
        }],
        ..Default::default()
    };

    let mut tasks = Vec::new();
    for _ in 0..8 {
        let s1 = store.clone();
        let t1 = thread.clone();
        tasks.push(tokio::spawn(async move {
            s1.persist_alias_updates_for("uin_1", epoch, vec![t1]).await
        }));
        let s2 = store.clone();
        let t2 = thread.clone();
        tasks.push(tokio::spawn(async move {
            s2.persist_refresh_for("uin_1", epoch, vec![t2], None).await
        }));
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn commit_sync_v2_messages_runs_atomically_through_pooled_in_memory_store() {
    use alolite_protocol::sync::v2_proto::{ParsedProtoMsg, ParsedProtoPartition};

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let store = StoreHandle::new(paths.clone(), Some(":memory:".into()), "uin_sync");
    let epoch = store.current_epoch();

    let partitions = vec![
        ParsedProtoPartition {
            id: "t_sync_1".into(),
            messages: vec![
                ParsedProtoMsg {
                    client_id: 101,
                    global_id: "g_101".into(),
                    sender_id: "t_sync_1".into(),
                    content: "hello one".into(),
                    timestamp: 1_700_000_001_000,
                    ..Default::default()
                },
                ParsedProtoMsg {
                    client_id: 102,
                    global_id: "g_102".into(),
                    sender_id: "uin_sync".into(),
                    content: "hello two".into(),
                    timestamp: 1_700_000_002_000,
                    ..Default::default()
                },
            ],
        },
        ParsedProtoPartition {
            id: "t_sync_2".into(),
            messages: vec![ParsedProtoMsg {
                client_id: 103,
                global_id: "g_103".into(),
                sender_id: "t_sync_2".into(),
                content: "hello three".into(),
                timestamp: 1_700_000_003_000,
                ..Default::default()
            }],
        },
    ];

    let imported = store
        .commit_sync_v2_messages_for("uin_sync", epoch, "Me".into(), partitions)
        .await
        .unwrap();
    assert_eq!(imported, 3); // (INV-4)

    let msgs_1 = store.messages_for("t_sync_1", 10).await.unwrap();
    assert_eq!(msgs_1.len(), 2); // (INV-4)
    let msgs_2 = store.messages_for("t_sync_2", 10).await.unwrap();
    assert_eq!(msgs_2.len(), 1); // (INV-4)
    assert!(!paths.account_threads_cache_file("uin_sync").exists());
}

#[tokio::test]
async fn resolve_group_sender_id_reads_through_pool_without_separate_connection() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    // In-memory store proves resolve_group_sender_id uses the existing pool rather than opening a fresh DB.
    let store = StoreHandle::new(paths, Some(":memory:".into()), "uin_grp");
    let epoch = store.current_epoch();
    let group_thread = Thread {
        id: "g999".into(),
        name: "Design Team".into(),
        is_group: true,
        messages: vec![ChatMessage {
            id: "msg_grp_42".into(),
            sender: "Lan".into(),
            sender_id: Some("887766".into()),
            text: "ping".into(),
            ts: 1_700_000_010_000,
            ..Default::default()
        }],
        ..Default::default()
    };

    store
        .persist_thread_snapshot_for("uin_grp", epoch, group_thread)
        .await
        .unwrap();

    let resolved = store
        .resolve_group_sender_id(
            vec!["g999".into(), "999".into()],
            "msg_grp_42".into(),
            "Lan".into(),
        )
        .await;
    assert_eq!(resolved.as_deref(), Some("887766")); // (INV-3)
}

#[tokio::test]
async fn mark_thread_seen_and_set_thread_muted_serialize_cleanly_under_write_lock() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(
        alolite_common::keyring_store::InMemoryKeyringBackend::default(),
    ));
    let store = StoreHandle::with_key_store(paths, None, "uin_ser", key_store);
    let epoch = store.current_epoch();
    let thread = Thread {
        id: "2001".into(),
        name: "Minh".into(),
        messages: vec![ChatMessage {
            id: "9000100".into(),
            sender: "Minh".into(),
            sender_id: Some("2001".into()),
            text: "hey".into(),
            ts: 1_700_000_020_000,
            ..Default::default()
        }],
        ..Default::default()
    };
    store
        .persist_refresh_for("uin_ser", epoch, vec![thread.clone()], None)
        .await
        .unwrap();

    let mut tasks = Vec::new();
    for i in 0..8 {
        let s1 = store.clone();
        tasks.push(tokio::spawn(async move {
            s1.mark_thread_seen("2001", &format!("{}", 9_000_200 + i))
                .await;
        }));
        let s2 = store.clone();
        tasks.push(tokio::spawn(async move {
            s2.apply_thread_presentation_patches_for(
                "uin_ser",
                epoch,
                vec![ThreadPresentationPatch::muted(
                    "2001",
                    false,
                    i % 2 == 0,
                    None,
                )],
            )
            .await
            .unwrap();
        }));
        let s3 = store.clone();
        let t3 = thread.clone();
        tasks.push(tokio::spawn(async move {
            s3.persist_refresh_for("uin_ser", epoch, vec![t3], None)
                .await
                .unwrap();
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }

    // Apply deterministic final state and verify both SQLite and threads_cache agree (INV-6).
    store.mark_thread_seen("2001", "9000999").await;
    store
        .apply_thread_presentation_patches_for(
            "uin_ser",
            epoch,
            vec![ThreadPresentationPatch::muted(
                "2001",
                false,
                true,
                Some(1_900_000_000),
            )],
        )
        .await
        .unwrap();

    let unreads = store.load_thread_unreads_for("uin_ser").await;
    let state = unreads.get("2001").unwrap();
    assert_eq!(state.last_seen_id.as_deref(), Some("9000999")); // (INV-6)
    assert!(!state.marked_unread); // (INV-6)

    let cached = store.load_cached_threads_for("uin_ser").await;
    let cached_t = cached.iter().find(|t| t.id == "2001").unwrap();
    assert_eq!(cached_t.unread.last_seen_id.as_deref(), Some("9000999")); // (INV-6)
    assert!(cached_t.presentation.muted); // (INV-6)
    assert_eq!(cached_t.unread.muted_until, Some(1_900_000_000)); // (INV-6)
}

#[tokio::test]
async fn apply_thread_presentation_patches_batches_and_rejects_stale_epoch_inv3_inv6() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(
        alolite_common::keyring_store::InMemoryKeyringBackend::default(),
    ));
    let store = StoreHandle::with_key_store(paths, None, "uin_batch", key_store);
    let epoch = store.current_epoch();
    store
        .persist_refresh_for(
            "uin_batch",
            epoch,
            vec![
                Thread {
                    id: "1001".into(),
                    name: "Alice".into(),
                    ..Default::default()
                },
                Thread {
                    id: "2002".into(),
                    name: "Team".into(),
                    is_group: true,
                    ..Default::default()
                },
            ],
            None,
        )
        .await
        .unwrap();

    store
        .apply_thread_presentation_patches_for(
            "uin_batch",
            epoch,
            vec![
                ThreadPresentationPatch::pinned("1001", false, true),
                ThreadPresentationPatch::hidden("1001", false, true),
                ThreadPresentationPatch::muted("g2002", true, true, Some(1_950_000_000)),
                ThreadPresentationPatch::pinned("g2002", true, true),
            ],
        )
        .await
        .unwrap();

    let cached = store.load_cached_threads_for("uin_batch").await;
    let t1 = cached.iter().find(|t| t.id == "1001").unwrap();
    assert!(t1.presentation.pinned);
    assert!(t1.presentation.hidden);
    let t2 = cached.iter().find(|t| t.id == "2002").unwrap();
    assert!(t2.presentation.pinned);
    assert!(t2.presentation.muted);
    assert_eq!(t2.unread.muted_until, Some(1_950_000_000));

    let unreads = store.load_thread_unreads_for("uin_batch").await;
    assert!(unreads.get("2002").is_some_and(|u| u.muted)); // (INV-6)

    // Switching accounts invalidates the old epoch (INV-6).
    store.switch_account("uin_other");
    let stale = store
        .apply_thread_presentation_patches_for(
            "uin_batch",
            epoch,
            vec![ThreadPresentationPatch::pinned("1001", false, false)],
        )
        .await;
    assert!(matches!(stale, Err(StoreError::StaleEpoch))); // (INV-6)
}

#[tokio::test]
async fn cache_write_tracker_skips_redundant_writes_and_rewrites_on_change_or_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(
        alolite_common::keyring_store::InMemoryKeyringBackend::default(),
    ));
    let store = StoreHandle::with_key_store(paths.clone(), None, "uin_elide", key_store);
    let epoch = store.current_epoch();
    let cache_file = paths.account_threads_cache_file("uin_elide");

    let mut thread = Thread {
        id: "t_elide".into(),
        name: "Alice".into(),
        preview: "hello".into(),
        messages: vec![ChatMessage {
            id: "100".into(),
            sender: "Alice".into(),
            sender_id: Some("t_elide".into()),
            text: "hello".into(),
            ts: 1_700_000_000_000,
            ..Default::default()
        }],
        ..Default::default()
    };

    let returned = store
        .persist_refresh_for("uin_elide", epoch, vec![thread.clone()], None)
        .await
        .unwrap();
    assert_eq!(returned.len(), 1);
    assert!(cache_file.is_file());
    let mtime1 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();

    std::thread::sleep(std::time::Duration::from_millis(25));
    let _ = store
        .persist_refresh_for("uin_elide", epoch, vec![thread.clone()], None)
        .await
        .unwrap();
    let mtime2 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
    assert_eq!(mtime1, mtime2); // (INV-3)

    let _ = store
        .persist_poll_batch_for(
            "uin_elide",
            epoch,
            vec![thread.clone()],
            PollState::default(),
        )
        .await
        .unwrap();
    let mtime3 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
    assert_eq!(mtime1, mtime3); // (INV-6)

    // Mutating a persisted field (e.g. thread name) must trigger a fresh cache write.
    std::thread::sleep(std::time::Duration::from_millis(25));
    thread.name = "Alice Updated".into();
    let _ = store
        .persist_poll_batch_for("uin_elide", epoch, vec![thread], PollState::default())
        .await
        .unwrap();
    let mtime4 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
    assert!(mtime4 > mtime1);
    let reloaded = store.load_cached_threads_for("uin_elide").await;
    assert_eq!(reloaded[0].name, "Alice Updated");
    assert_eq!(reloaded[0].preview, "hello"); // newest message summary remains authoritative
}

#[tokio::test]
async fn apply_thread_presentation_patches_skips_disk_write_on_noop_patch() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(
        alolite_common::keyring_store::InMemoryKeyringBackend::default(),
    ));
    let store = StoreHandle::with_key_store(paths.clone(), None, "uin_noop", key_store);
    let epoch = store.current_epoch();
    let cache_file = paths.account_threads_cache_file("uin_noop");

    let _ = store
        .persist_refresh_for(
            "uin_noop",
            epoch,
            vec![Thread {
                id: "1001".into(),
                name: "Alice".into(),
                ..Default::default()
            }],
            None,
        )
        .await
        .unwrap();
    store
        .apply_thread_presentation_patches_for(
            "uin_noop",
            epoch,
            vec![ThreadPresentationPatch::pinned("1001", false, true)],
        )
        .await
        .unwrap();
    let mtime1 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();

    std::thread::sleep(std::time::Duration::from_millis(25));
    store
        .apply_thread_presentation_patches_for(
            "uin_noop",
            epoch,
            vec![ThreadPresentationPatch::pinned("1001", false, true)],
        )
        .await
        .unwrap();
    let mtime2 = std::fs::metadata(&cache_file).unwrap().modified().unwrap();
    assert_eq!(mtime1, mtime2);
}

#[tokio::test]
async fn record_reaction_updates_latest_message_and_skips_noop() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let store = StoreHandle::new(paths, Some(":memory:".into()), "uin_react");
    let epoch = store.current_epoch();
    let thread = Thread {
        id: "t_react".into(),
        name: "Bob".into(),
        messages: vec![ChatMessage {
            id: "m_900".into(),
            sender: "Bob".into(),
            sender_id: Some("t_react".into()),
            text: "nice".into(),
            ts: 1_700_000_050_000,
            ..Default::default()
        }],
        ..Default::default()
    };
    let _ = store
        .persist_single_thread_for("uin_react", epoch, thread)
        .await
        .unwrap();

    store.record_reaction("t_react", "m_900", ":-h").await;
    let msgs = store.messages_for("t_react", 10).await.unwrap();
    assert!(msgs[0].raw_json.contains(":-h"));
    let raw_after_first = msgs[0].raw_json.clone();

    // Repeated identical reaction is an idempotent no-op.
    store.record_reaction("t_react", "m_900", ":-h").await;
    let msgs2 = store.messages_for("t_react", 10).await.unwrap();
    assert_eq!(msgs2[0].raw_json, raw_after_first);
}
