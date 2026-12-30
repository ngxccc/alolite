use super::*;
use alolite_protocol::messaging::threads::ChatMessage;

#[test]
fn merge_thread_updates_preserves_newest_preview_and_time_when_older_batch_arrives() {
    let mut threads = vec![Thread {
        id: "grp-1".into(),
        name: "Group 1".into(),
        preview: "[Hình ảnh]".into(),
        time: "22:33".into(),
        is_group: true,
        messages: vec![ChatMessage {
            id: "8551018856434".into(),
            sender: "Tôi".into(),
            text: "[Hình ảnh]".into(),
            time: "22:33".into(),
            is_outgoing: true,
            ts: 1_796_139_231_165,
            link_src: Some("Hình ảnh Zalo".into()),
            ..Default::default()
        }],
        ..Default::default()
    }];
    threads[0].presentation.last_message_ts = 1_796_139_231_165;
    threads[0].presentation.last_outgoing = true;

    let older_batch = vec![Thread {
        id: "grp-1".into(),
        name: "Group 1".into(),
        preview: "@User old msg".into(),
        time: "23:24".into(),
        is_group: true,
        messages: vec![ChatMessage {
            id: "8504410877945".into(),
            sender: "User".into(),
            text: "@User old msg".into(),
            time: "23:24".into(),
            is_outgoing: false,
            ts: 1_795_019_063_228,
            ..Default::default()
        }],
        ..Default::default()
    }];

    merge_thread_updates_in_memory(&mut threads, &older_batch);

    assert_eq!(threads[0].preview, "[Hình ảnh]");
    assert_eq!(threads[0].time, "22:33");
    assert!(threads[0].presentation.last_outgoing);
    assert_eq!(
        threads[0].messages.last().map(|m| m.id.as_str()),
        Some("8551018856434")
    );
}

#[test]
fn thread_cache_isolates_by_explicit_active_uin_without_session_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(&root).unwrap();
    let paths = AppPaths::new(&root);

    save_threads_cache(
        &paths,
        "111",
        &[Thread {
            id: "t-111".into(),
            name: "Account 111".into(),
            ..Default::default()
        }],
    );
    save_threads_cache(
        &paths,
        "222",
        &[Thread {
            id: "t-222".into(),
            name: "Account 222".into(),
            ..Default::default()
        }],
    );

    let loaded_111 = load_threads_cache(&paths, "111");
    let loaded_222 = load_threads_cache(&paths, "222");
    assert_eq!(loaded_111.len(), 1);
    assert_eq!(loaded_111[0].id, "t-111");
    assert_eq!(loaded_222.len(), 1);
    assert_eq!(loaded_222[0].id, "t-222");
    // Without a live `session.json`, empty active_uin must not leak global cache.
    assert!(load_threads_cache(&paths, "").is_empty());

    update_cached_thread_unread(&paths, "111", "t-111", Some("500"), Some(true));
    let updated_111 = load_threads_cache(&paths, "111");
    assert!(updated_111[0].unread.marked_unread);
    assert_eq!(updated_111[0].unread.last_seen_id.as_deref(), Some("500"));
}

#[test]
fn merge_thread_updates_preserves_resolved_name_over_generic_name() {
    let mut threads = vec![Thread {
        id: "10001".into(),
        name: "Alice".into(),
        ..Default::default()
    }];
    let stale_update = vec![Thread {
        id: "10001".into(),
        name: "Người dùng 10001".into(),
        ..Default::default()
    }];

    merge_thread_updates_in_memory(&mut threads, &stale_update);

    assert_eq!(threads[0].name, "Alice");
}

#[test]
fn save_threads_cache_with_active_uin_does_not_write_global_threads_cache() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    save_threads_cache(
        &paths,
        "111",
        &[Thread {
            id: "t-111".into(),
            name: "Account 111".into(),
            ..Default::default()
        }],
    );
    assert!(paths.account_threads_cache_file("111").exists());
    assert!(!paths.threads_cache_file().exists());
}

#[test]
fn remove_cached_thread_drops_matching_aliases_and_preserves_siblings() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    save_threads_cache(
        &paths,
        "111",
        &[
            Thread {
                id: "g42".into(),
                name: "Group 42".into(),
                is_group: true,
                ..Default::default()
            },
            Thread {
                id: "u99".into(),
                name: "Keep".into(),
                ..Default::default()
            },
        ],
    );

    remove_cached_thread(
        &paths,
        "111",
        &["42".into(), "g42".into(), "group_42".into()],
    );

    let remaining = load_threads_cache(&paths, "111");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "u99");
}

#[test]
fn remove_cached_message_updates_summary_unread_and_clears_when_empty() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut thread = Thread {
        id: "g42".into(),
        name: "Group 42".into(),
        is_group: true,
        preview: "Newest msg".into(),
        time: "10:05".into(),
        messages: vec![
            ChatMessage {
                id: "m1".into(),
                sender: "Alice".into(),
                text: "Older msg".into(),
                time: "10:00".into(),
                ts: 1_700_000_000_000,
                is_outgoing: false,
                ..Default::default()
            },
            ChatMessage {
                id: "m2".into(),
                sender: "Bob".into(),
                text: "Newest msg".into(),
                time: "10:05".into(),
                ts: 1_700_000_300_000,
                is_outgoing: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    thread.presentation.last_message_ts = 1_700_000_300_000;
    thread.presentation.last_message_id = "m2".into();
    thread.presentation.last_sender = "Bob".into();
    thread.presentation.last_outgoing = true;
    thread.unread.unread_ids.insert("m2".into());
    thread.unread.mention_ids.insert("m2".into());

    save_threads_cache(&paths, "111", &[thread]);

    remove_cached_message(
        &paths,
        "111",
        &["42".into(), "g42".into(), "group_42".into()],
        "m2",
        1_700_000_300_000,
    );

    let after_first = load_threads_cache(&paths, "111");
    assert_eq!(after_first[0].messages.len(), 1);
    assert_eq!(after_first[0].messages[0].id, "m1");
    assert_eq!(after_first[0].preview, "Older msg");
    assert_eq!(after_first[0].time, "10:00");
    assert_eq!(after_first[0].presentation.last_message_id, "m1");
    assert_eq!(
        after_first[0].presentation.last_message_ts,
        1_700_000_000_000
    );
    assert_eq!(after_first[0].presentation.last_sender, "Alice");
    assert!(!after_first[0].presentation.last_outgoing);
    assert!(after_first[0].unread.unread_ids.is_empty());
    assert!(after_first[0].unread.mention_ids.is_empty());

    remove_cached_message(&paths, "111", &["g42".into()], "m1", 1_700_000_000_000);
    let after_second = load_threads_cache(&paths, "111");
    assert!(after_second[0].messages.is_empty());
    assert!(after_second[0].preview.is_empty());
    assert!(after_second[0].time.is_empty());
    assert_eq!(after_second[0].presentation.last_message_ts, 0);
    assert!(after_second[0].presentation.last_message_id.is_empty());
}

#[test]
fn delete_message_does_not_resurrect_after_cache_reload_and_hydrate() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let db_path = paths.account_history_db("111").unwrap();
    alolite_common::data_dir::ensure_parent_dir(&db_path).unwrap();

    let thread = Thread {
        id: "g42".into(),
        name: "Group 42".into(),
        is_group: true,
        preview: "Delete me".into(),
        time: "10:05".into(),
        messages: vec![
            ChatMessage {
                id: "m1".into(),
                sender: "Alice".into(),
                sender_id: Some("1001".into()),
                text: "Keep me".into(),
                time: "10:00".into(),
                ts: 1_700_000_000_000,
                is_outgoing: false,
                ..Default::default()
            },
            ChatMessage {
                id: "m2".into(),
                sender: "Bob".into(),
                sender_id: Some("1002".into()),
                text: "Delete me".into(),
                time: "10:05".into(),
                ts: 1_700_000_300_000,
                is_outgoing: false,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let mut store = MessageStore::open(&db_path).unwrap();
    store
        .upsert_thread(&crate::models::StoredThread {
            thread_id: thread.id.clone(),
            name: thread.name.clone(),
            is_group: thread.is_group,
            last_ts: 1_700_000_300_000,
        })
        .unwrap();
    for m in &thread.messages {
        let mut sm = crate::models::StoredMessage::from(m);
        sm.thread_id = thread.id.clone();
        store.upsert_message(&sm).unwrap();
    }
    save_threads_cache(&paths, "111", &[thread]);

    let aliases = vec!["42".into(), "g42".into(), "group_42".into()];
    store
        .delete_message_aliases(&aliases, "m2", 1_700_000_300_000)
        .unwrap();
    remove_cached_message(&paths, "111", &aliases, "m2", 1_700_000_300_000);

    // Simulate app restart: load from accounts/111_threads.json then hydrate from SQLite
    let mut restarted = load_threads_cache(&paths, "111");
    store.hydrate_threads(&mut restarted, 20).unwrap();

    assert_eq!(restarted.len(), 1);
    assert_eq!(restarted[0].messages.len(), 1);
    assert_eq!(restarted[0].messages[0].id, "m1");
    assert_eq!(restarted[0].messages[0].sender_id.as_deref(), Some("1001"));
    assert_eq!(restarted[0].preview, "Keep me");

    // Verify SQLite threads.last_ts was rolled back to m1's timestamp
    let stored_threads = store.all_threads().unwrap();
    assert_eq!(stored_threads[0].last_ts, 1_700_000_000_000);
}

#[test]
fn apply_cached_thread_presentation_patches_batches_and_composes_updates() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let uin = "9001";
    let initial = vec![
        Thread {
            id: "u1".into(),
            name: "Alice".into(),
            is_group: false,
            ..Default::default()
        },
        Thread {
            id: "g555".into(),
            name: "Core".into(),
            is_group: true,
            ..Default::default()
        },
    ];
    save_threads_cache(&paths, uin, &initial);

    assert!(!apply_cached_thread_presentation_patches(&paths, uin, &[]));

    let patches = vec![
        ThreadPresentationPatch::pinned("u1", false, true),
        ThreadPresentationPatch::hidden("u1", false, true),
        ThreadPresentationPatch::muted("group_555", true, true, Some(1_900_000_000)),
    ];
    assert!(apply_cached_thread_presentation_patches(
        &paths, uin, &patches
    ));

    let loaded = load_threads_cache(&paths, uin);
    let u1 = loaded.iter().find(|t| t.id == "u1").unwrap();
    assert!(u1.presentation.pinned);
    assert!(u1.presentation.hidden);

    let grp = loaded.iter().find(|t| t.id == "g555").unwrap();
    assert!(grp.presentation.muted);
    assert!(grp.unread.muted);
    assert_eq!(grp.unread.muted_until, Some(1_900_000_000));
}

#[test]
fn per_path_cache_lock_isolates_accounts_and_stays_stable_across_creation() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let paths_a = AppPaths::new(dir_a.path());
    let paths_b = AppPaths::new(dir_b.path());

    let lock_a1_before = cache_lock_for(&paths_a, "111");
    let lock_a2 = cache_lock_for(&paths_a, "222");
    let lock_b1 = cache_lock_for(&paths_b, "111");

    assert!(!Arc::ptr_eq(&lock_a1_before, &lock_a2));
    assert!(!Arc::ptr_eq(&lock_a1_before, &lock_b1));

    save_threads_cache(&paths_a, "111", &[]);
    let lock_a1_after = cache_lock_for(&paths_a, "111");
    assert!(Arc::ptr_eq(&lock_a1_before, &lock_a1_after));
}

#[test]
fn save_threads_cache_streaming_roundtrips_and_trims_to_preload_limit() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let total_msgs = MessageStore::PRELOAD_MSGS + 7;
    let messages: Vec<ChatMessage> = (0..total_msgs)
        .map(|i| ChatMessage {
            id: format!("m_{i:03}"),
            sender: "Alice".into(),
            text: format!("Message {i}"),
            time: "10:00".into(),
            ts: 1_700_000_000_000 + i as i64,
            is_outgoing: i % 2 == 0,
            ..Default::default()
        })
        .collect();
    let thread = Thread {
        id: "u_stream".into(),
        name: "Alice".into(),
        preview: "Message last".into(),
        time: "10:00".into(),
        avatar: Some("https://example.invalid/a.jpg".into()),
        is_group: false,
        messages,
        ..Default::default()
    };

    save_threads_cache(&paths, "stream_uin", &[thread]);
    let loaded = load_threads_cache(&paths, "stream_uin");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, "u_stream");
    assert_eq!(loaded[0].messages.len(), MessageStore::PRELOAD_MSGS);
    assert_eq!(loaded[0].messages[0].id, "m_007");
    assert_eq!(
        loaded[0].messages.last().map(|m| m.id.as_str()),
        Some("m_026")
    );
}

#[test]
fn noop_cache_updates_skip_file_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let uin = "dirty_check_uin";
    let mut initial = Thread {
        id: "u1".into(),
        name: "Alice".into(),
        preview: "Hello".into(),
        time: "10:00".into(),
        is_group: false,
        messages: vec![ChatMessage {
            id: "500".into(),
            sender: "Alice".into(),
            text: "Hello".into(),
            time: "10:00".into(),
            ts: 1_700_000_000_000,
            is_outgoing: false,
            ..Default::default()
        }],
        ..Default::default()
    };
    initial.presentation.pinned = true;
    initial.presentation.muted = true;
    initial.presentation.hidden = false;
    initial.presentation.last_message_id = "500".into();
    initial.presentation.last_message_ts = 1_700_000_000_000;
    initial.presentation.last_sender = "Alice".into();
    initial.unread.last_seen_id = Some("500".into());
    initial.unread.muted = true;
    initial.unread.muted_until = Some(1_900_000_000);
    initial.unread.marked_unread = false;

    save_threads_cache(&paths, uin, &[initial.clone()]);
    let cache_path = paths.account_threads_cache_file(uin);
    assert!(cache_path.is_file());

    #[cfg(unix)]
    let ino_before = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&cache_path).unwrap());

    // Identical presentation patch returns false and skips rewrite.
    assert!(!apply_cached_thread_presentation_patches(
        &paths,
        uin,
        &[
            ThreadPresentationPatch::pinned("u1", false, true),
            ThreadPresentationPatch::muted("u1", false, true, Some(1_900_000_000)),
            ThreadPresentationPatch::hidden("u1", false, false),
        ],
    ));
    update_cached_thread_presentation(
        &paths,
        uin,
        "u1",
        false,
        Some(true),
        Some((true, Some(1_900_000_000))),
        Some(false),
    );

    // Identical unread update (same or older seen ID, already empty unread/mention sets) skips rewrite.
    update_cached_thread_unread(&paths, uin, "u1", Some("500"), Some(false));
    update_cached_thread_unread(&paths, uin, "u1", Some("400"), Some(false));

    // Identical merge update skips rewrite.
    let mut mem = vec![initial.clone()];
    assert!(!merge_thread_updates_in_memory(
        &mut mem,
        &[initial.clone()]
    ));
    merge_threads_into_cache(&paths, uin, &[initial]);

    #[cfg(unix)]
    {
        let ino_after =
            std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&cache_path).unwrap());
        assert_eq!(
            ino_after, ino_before,
            "no-op cache updates must not rewrite the cache file"
        );
    }
}

#[test]
fn merge_thread_updates_with_policy_handles_preserve_and_overwrite_recalls() {
    use alolite_protocol::messaging::{MessageKind, RecallPolicy, RECALLED_PLACEHOLDER};

    let make_initial = || {
        vec![Thread {
            id: "t1".into(),
            name: "Alice".into(),
            preview: "Original text".into(),
            time: "10:00".into(),
            messages: vec![ChatMessage {
                id: "m1".into(),
                kind: MessageKind::Text,
                sender: "Alice".into(),
                text: "Original text".into(),
                time: "10:00".into(),
                ts: 1_000,
                ..Default::default()
            }],
            ..Default::default()
        }]
    };
    let recall_update = vec![Thread {
        id: "t1".into(),
        messages: vec![ChatMessage {
            id: "m1".into(),
            kind: MessageKind::Recall,
            text: RECALLED_PLACEHOLDER.into(),
            ts: 5_000,
            is_recalled: true,
            ..Default::default()
        }],
        ..Default::default()
    }];

    let mut preserved = make_initial();
    assert!(merge_thread_updates_in_memory_with_policy(
        &mut preserved,
        &recall_update,
        RecallPolicy::Preserve,
    ));
    assert!(preserved[0].messages[0].is_recalled);
    assert_eq!(preserved[0].messages[0].text, "Original text");
    assert_eq!(preserved[0].messages[0].ts, 1_000);
    // Repeat recall delivery is idempotent (INV-4, INV-R1).
    assert!(!merge_thread_updates_in_memory_with_policy(
        &mut preserved,
        &recall_update,
        RecallPolicy::Preserve,
    ));

    let mut overwritten = make_initial();
    assert!(merge_thread_updates_in_memory_with_policy(
        &mut overwritten,
        &recall_update,
        RecallPolicy::Overwrite,
    ));
    assert!(overwritten[0].messages[0].is_recalled);
    assert_eq!(overwritten[0].messages[0].text, RECALLED_PLACEHOLDER);
}

#[test]
fn threads_cache_is_encrypted_at_rest_and_roundtrips() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let paths = AppPaths::new(dir.clone());
    let secret_text = "SUPER_SECRET_MESSAGE_CONTENT_98765";
    let thread = Thread {
        id: "1001".into(),
        name: "Secret Contact".into(),
        preview: secret_text.into(),
        ..Thread::default()
    };
    save_threads_cache(&paths, "u123", &[thread]);

    let raw_bytes = std::fs::read(paths.account_threads_cache_file("u123")).unwrap();
    let raw_str = String::from_utf8_lossy(&raw_bytes);
    assert!(
        !raw_str.contains(secret_text),
        "threads_cache must not store plaintext message content on disk"
    );
    assert!(
        !raw_str.contains("Secret Contact"),
        "threads_cache must not store plaintext thread names on disk"
    );

    let loaded = load_threads_cache(&paths, "u123");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].preview, secret_text);
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort test temp dir cleanup"
    )]
    let _ = std::fs::remove_dir_all(&dir);
}
