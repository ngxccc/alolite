use super::*;
use alolite_protocol::session::Session;
use alolite_storage::{MessageStore, StoredMessage};

#[tokio::test]
async fn core_engine_runs_ui_free_and_queries_sqlite_store() {
    let dir = tempfile::tempdir().unwrap();
    let db_file = dir.path().join("core-test.db");
    let db_path = db_file.to_string_lossy().into_owned();

    {
        let mut store = MessageStore::open_with_keyring(
            &db_path,
            &alolite_common::keyring_store::MasterKeyStore::default(),
        )
        .unwrap();
        store
            .upsert_thread(&alolite_storage::StoredThread {
                thread_id: "t_core".into(),
                name: "Bob".into(),
                is_group: false,
                last_ts: 123_456,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m_core_1".into(),
                thread_id: "t_core".into(),
                sender_id: "u1".into(),
                sender_name: "Bob".into(),
                text: "CoreEngine runs without egui".into(),
                msg_type: "chat.text".into(),
                ts: 123_456,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    }

    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(&db_path)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let st = engine.status().await;
    assert!(!st.logged_in);
    assert_eq!(st.threads_in_db, 1);

    let hits = engine.search_messages("CoreEngine", 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].msg_id, "m_core_1");

    let msgs = engine.get_messages("t_core", 10).await.unwrap();
    assert_eq!(msgs.len(), 1);
}

#[tokio::test]
async fn sync_phone_messages_emits_finished_error_when_already_running() {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex as StdMutex};

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
    impl CoreEventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    engine
        .sync_state
        .phone_running
        .store(true, Ordering::SeqCst);

    engine.sync_phone_messages(Vec::new(), false).await;
    assert!(events.lock().unwrap().is_empty());

    engine.sync_phone_messages(Vec::new(), true).await;

    let captured = events.lock().unwrap();
    assert!(
        matches!(
            captured.as_slice(),
            [CoreEvent::PhoneSyncFinished {
                threads,
                error: Some(msg),
                cancelled: false,
                ..
            }] if threads.is_empty() && !msg.is_empty()
        ),
        "expected PhoneSyncFinished with empty threads and error, got: {captured:?}"
    );
}

#[tokio::test]
async fn handle_ws_event_routes_through_pipeline_for_inv6_unreads_and_known_threads() {
    use std::sync::{Arc, Mutex as StdMutex};

    use serde_json::json;

    use alolite_protocol::messaging::Thread;
    use alolite_protocol::registry::ws;
    use alolite_protocol::session::LoginInfo;
    use alolite_protocol::socket::WsEvent;

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
    impl CoreEventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let db_file = dir.path().join("ws-engine.db");
    let db_path = db_file.to_string_lossy().into_owned();

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let mut session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    session.login = Some(LoginInfo {
        uin: "uin_ws_engine".into(),
        display_name: "Tester".into(),
        zpw_enk: String::new(),
        zpw_sek: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    let engine = CoreEngine::builder(session)
        .db_path(&db_path)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine
        .store
        .persist_threads(vec![Thread {
            id: "peer_1".into(),
            name: "Alice".into(),
            ..Default::default()
        }])
        .await;
    engine.store.mark_thread_seen("peer_1", "1000").await;
    engine.set_known_threads(vec![("peer_1".into(), "Alice".into(), false)]);

    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let ev = WsEvent {
        cmd: ws::PUSH_MSG_1_1,
        sub_cmd: 0,
        version: 1,
        payload: json!({
            "data": {
                "msgs": [{
                    "msgId": "1002",
                    "uidFrom": "peer_1",
                    "idTo": "peer_1",
                    "content": "ws push hello",
                    "msgType": "webchat",
                    "ts": "1700000005000",
                    "dName": "Alice"
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };

    engine.handle_ws_event(&s_snap, ev).await;

    {
        let captured = events.lock().unwrap();
        let updated_threads = captured
            .iter()
            .find_map(|e| match e {
                CoreEvent::ThreadsUpdated(t) => Some(t),
                _ => None,
            })
            .expect("ThreadsUpdated emitted");
        assert_eq!(updated_threads.len(), 1);
        assert!(updated_threads[0].unread.unread_ids.contains("1002")); // (INV-6)
    }
    assert_eq!(
        engine.known_threads_snapshot(),
        vec![("peer_1".into(), "Alice".into(), false)]
    );
    assert_eq!(engine.get_messages("peer_1", 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn bootstrap_snapshot_syncs_pin_mute_hide_from_engine_settings() {
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::messaging::Thread;
    use alolite_protocol::session::LoginInfo;
    use alolite_storage::save_threads_cache;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.zpw_sek = Some("sek_bootstrap_test".into());
    session.secret_key = Some(vec![7u8; 32]);
    session.login = Some(LoginInfo {
        uin: "100".into(),
        display_name: "Tester".into(),
        avatar: "https://example.com/me.jpg".into(),
        zpw_enk: String::new(),
        zpw_sek: String::new(),
        send2me_id: String::new(),
    });
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let mut settings = engine.settings();
    settings.pinned_threads.push("g12345".into());
    settings.muted_threads.insert("g12345".into(), -1);
    settings.hidden_threads.insert("u_hidden".into());
    engine.save_settings(settings);

    let mut group = Thread {
        id: "12345".into(),
        name: "Group A".into(),
        preview: "Latest msg".into(),
        avatar: Some("https://example.com/group.jpg".into()),
        is_group: true,
        ..Default::default()
    };
    group.presentation.member_count = Some(2);
    group.presentation.members = vec![
        alolite_protocol::messaging::threads::SidebarMember {
            id: "100".into(),
            name: "Tester".into(),
            avatar: None,
        },
        alolite_protocol::messaging::threads::SidebarMember {
            id: "200".into(),
            name: "Member".into(),
            avatar: None,
        },
    ];

    let hidden_user = Thread {
        id: "u_hidden".into(),
        name: "Hidden User".into(),
        avatar: Some("https://example.com/user.jpg".into()),
        is_group: false,
        ..Default::default()
    };

    save_threads_cache(&paths, "100", &[group, hidden_user]);

    let snap = engine.bootstrap_snapshot().await;
    let grp = snap.threads.iter().find(|t| t.id == "12345").unwrap();
    assert!(grp.presentation.pinned);
    assert!(grp.presentation.muted);
    assert!(grp.unread.muted);
    assert!(!grp.presentation.hidden);

    let hidden = snap.threads.iter().find(|t| t.id == "u_hidden").unwrap();
    assert!(hidden.presentation.hidden);
    assert!(!hidden.presentation.pinned);
}

#[tokio::test]
async fn load_startup_session_and_bootstrap_snapshot_hydrate_session_and_threads_via_core_engine() {
    use crate::core::events::{CoreEvent, CoreEventSink};
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::messaging::Thread;
    use alolite_protocol::session::LoginInfo;
    use alolite_storage::{save_threads_cache, MessageStore, StoredMessage, StoredThread};

    struct DesktopTestSink;
    impl CoreEventSink for DesktopTestSink {
        fn emit(&self, _event: CoreEvent) {}
        fn is_headless(&self) -> bool {
            false
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());

    {
        let mut seed = Session::new(paths.clone(), false, false).unwrap();
        seed.imei = "a".repeat(69);
        seed.zpw_sek = Some("sek_startup_test".into());
        seed.session_key = Some("skey_startup_test".into());
        seed.secret_key = Some(vec![7u8; 32]);
        seed.login = Some(LoginInfo {
            uin: "420042".into(),
            display_name: "Startup User".into(),
            avatar: String::new(),
            send2me_id: String::new(),
            zpw_enk: String::new(),
            zpw_sek: "sek_startup_test".into(),
        });
        seed.save_device_identity(paths.device_file()).unwrap();
        seed.save_to_file(paths.session_file()).unwrap();

        let thread = Thread {
            id: "peer_start".into(),
            name: "Peer Start".into(),
            is_group: false,
            ..Default::default()
        };
        save_threads_cache(&paths, "420042", &[thread]);
        let db_path = alolite_storage::db_path_for_account(&paths, "420042");
        let mut store = MessageStore::open_with_keyring(
            &db_path,
            &alolite_common::keyring_store::MasterKeyStore::default(),
        )
        .unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "peer_start".into(),
                name: "Peer Start".into(),
                is_group: false,
                last_ts: 1_700_000_000_000,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m_start_1".into(),
                thread_id: "peer_start".into(),
                sender_id: "peer_start".into(),
                sender_name: "Peer Start".into(),
                text: "Loaded inside CoreEngine".into(),
                msg_type: "chat.text".into(),
                ts: 1_700_000_000_000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    }

    let fresh_session = Session::new(paths.clone(), false, false).unwrap();
    let engine = CoreEngine::builder(fresh_session)
        .sink(Arc::new(DesktopTestSink))
        .build();

    tokio::join!(engine.load_startup_session(), engine.load_startup_session(),);

    let snap = engine.bootstrap_snapshot().await;
    assert!(snap.logged_in); // (INV-3)
    assert_eq!(snap.uin, "420042");
    assert_eq!(snap.display_name, "Startup User");
    assert_eq!(snap.threads.len(), 1);
    assert_eq!(snap.threads[0].id, "peer_start");
    assert_eq!(snap.threads[0].messages.len(), 1);
    assert_eq!(snap.threads[0].messages[0].text, "Loaded inside CoreEngine");
    assert_eq!(
        engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .imei,
        "a".repeat(69)
    );
}

#[tokio::test]
async fn export_custom_stickers_template_runs_inside_core_engine() {
    use crate::core::stickers::load_custom_sticker_packs;
    use alolite_common::data_dir::AppPaths;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());

    let session = Session::new(paths.clone(), false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let exported_path = engine.export_custom_stickers_template().await.unwrap();
    assert_eq!(
        exported_path,
        paths.custom_stickers_file().display().to_string()
    );
    let packs = load_custom_sticker_packs(paths.custom_stickers_file());
    assert_eq!(packs.len(), 1);
}

#[tokio::test]
async fn persist_call_audio_settings_serializes_without_blocking_or_session_lock_inv3_inv9() {
    use crate::core::events::{CoreEvent, CoreEventSink};
    use crate::core::settings::AppSettings;
    use alolite_common::data_dir::AppPaths;

    struct DesktopTestSink;
    impl CoreEventSink for DesktopTestSink {
        fn emit(&self, _event: CoreEvent) {}
        fn is_headless(&self) -> bool {
            false
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());

    let session = Session::new(paths.clone(), false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .sink(Arc::new(DesktopTestSink))
        .build();

    // Hold CoreEngine::session mutex on a separate OS thread across call audio updates to prove INV-9 isolation.
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let session_arc = Arc::clone(engine.session_arc());
    let holder = std::thread::spawn(move || {
        let _session_guard = session_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        locked_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    locked_rx.recv().unwrap();

    tokio::time::timeout(
        Duration::from_millis(50),
        engine.set_call_devices(Some("mic-studio".into()), Some("spk-desk".into())),
    )
    .await
    .expect("set_call_devices must not block on CoreEngine::session or disk I/O (INV-3, INV-9)")
    .unwrap();

    engine.set_call_audio_config(false, true, 125, 90);
    engine.set_call_audio_config(true, false, 88, 112);

    engine.flush_settings().await;
    release_tx.send(()).unwrap();
    holder.join().unwrap();
    let persisted = AppSettings::load(paths.settings_file());
    assert_eq!(persisted.selected_mic_device, "mic-studio");
    assert_eq!(persisted.selected_speaker_device, "spk-desk");
    assert!(persisted.auto_mic_agc);
    assert!(!persisted.auto_speaker_agc);
    assert_eq!(persisted.mic_gain_percent, 88);
    assert_eq!(persisted.speaker_gain_percent, 112);
}

#[tokio::test]
async fn settings_owner_does_not_block_caller_and_serializes_out_of_order_writes_inv3() {
    let dir = tempfile::tempdir().unwrap();
    let settings_file = dir.path().join("app_settings.json");

    let first_write_started = Arc::new(tokio::sync::Notify::new());
    let release_first_write = Arc::new(tokio::sync::Notify::new());
    let write_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen_mic_values = Arc::new(StdMutex::new(Vec::<u32>::new()));

    let started_c = Arc::clone(&first_write_started);
    let release_c = Arc::clone(&release_first_write);
    let count_c = Arc::clone(&write_count);
    let seen_c = Arc::clone(&seen_mic_values);
    let path_c = settings_file.clone();

    let owner = SettingsOwner::with_writer(
        crate::core::settings::AppSettings::default(),
        settings_file.clone(),
        true,
        Arc::new(move |snapshot, path| {
            let idx = count_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            seen_c.lock().unwrap().push(snapshot.mic_gain_percent);
            if idx == 0 {
                started_c.notify_one();
                let rt = tokio::runtime::Handle::current();
                rt.block_on(release_c.notified());
            }
            snapshot.save(path);
            let _ = &path_c;
        }),
    );

    let _ = owner.update_with(|s| s.mic_gain_percent = 41);
    first_write_started.notified().await;

    // While the first disk write is blocked, caller updates must return immediately without blocking (INV-3).
    let start = std::time::Instant::now();
    let _ = owner.update_with(|s| s.mic_gain_percent = 77);
    let _ = owner.update_with(|s| s.mic_gain_percent = 99);
    assert!(
        start.elapsed() < Duration::from_millis(50),
        "update_with blocked caller while disk writer was busy"
    );

    release_first_write.notify_one();
    owner.flush().await;

    let final_disk = crate::core::settings::AppSettings::load(&settings_file);
    assert_eq!(final_disk.mic_gain_percent, 99);
    assert_eq!(seen_mic_values.lock().unwrap().last().copied(), Some(99));
}

#[tokio::test]
async fn builder_respects_explicit_app_paths_and_call_audio_mode() {
    use alolite_call_media::engine::CallAudioMode;
    use alolite_common::data_dir::AppPaths;

    let session_dir = tempfile::tempdir().unwrap();
    let explicit_dir = tempfile::tempdir().unwrap();
    let session_paths = AppPaths::new(session_dir.path());
    let explicit_paths = AppPaths::new(explicit_dir.path());
    let session = Session::new(session_paths, false, false).unwrap();

    let null_engine = CoreEngine::builder(session.clone())
        .paths(explicit_paths.clone())
        .db_path(":memory:")
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build();
    assert_eq!(null_engine.paths().data_dir(), explicit_paths.data_dir());
    assert_eq!(
        null_engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .paths()
            .data_dir(),
        explicit_paths.data_dir()
    );
    assert_eq!(null_engine.call_audio_mode(), CallAudioMode::Null);

    let system_engine = CoreEngine::builder(session)
        .paths(explicit_paths.clone())
        .db_path(":memory:")
        .call_audio_mode(CallAudioMode::System)
        .persist_settings(false)
        .build();
    assert_eq!(system_engine.paths().data_dir(), explicit_paths.data_dir());
    assert_eq!(
        system_engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .paths()
            .data_dir(),
        explicit_paths.data_dir()
    );
    assert_eq!(system_engine.call_audio_mode(), CallAudioMode::System);
}

#[tokio::test]
async fn engine_autoreply_add_and_clear_allocate_monotonic_ids_and_persist() {
    use crate::core::autoreply::load_autoreply_rules;
    use alolite_call_media::engine::CallAudioMode;
    use alolite_common::data_dir::AppPaths;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let session = Session::new(paths.clone(), false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .paths(paths.clone())
        .db_path(":memory:")
        .call_audio_mode(CallAudioMode::Null)
        .build();

    let rules = engine
        .add_autoreply_rule("giá", "100k", "contains")
        .await
        .unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, "rule_1");

    let rules = engine
        .add_autoreply_rule("ship", "free", "exact")
        .await
        .unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[1].id, "rule_2");

    // Simulate deleting rule_2, then adding a new rule: ID must advance to rule_3.
    engine
        .save_autoreply_rules(vec![rules[0].clone()])
        .await
        .unwrap();
    let rules = engine
        .add_autoreply_rule("hello", "world", "prefix")
        .await
        .unwrap();
    assert_eq!(
        rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec!["rule_1", "rule_3"]
    );

    let cleared = engine.clear_autoreply_rules().await.unwrap();
    assert!(cleared.is_empty());
    let rules = engine
        .add_autoreply_rule("ping", "pong", "exact")
        .await
        .unwrap();
    assert_eq!(rules[0].id, "rule_4");
    assert_eq!(load_autoreply_rules(paths.autoreply_file()), rules);
}

#[tokio::test]
async fn transfer_after_login_triggers_auto_sync_only_when_armed_and_matching_imei() {
    use std::sync::{Arc, Mutex as StdMutex};

    use alolite_protocol::sync::MobileSyncControlEvent;

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
    impl CoreEventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let mut session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    session.imei = "device-a".into();
    session.login = None;
    let s_snap = session.clone();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    engine
        .handle_sync_control_event(
            &s_snap,
            MobileSyncControlEvent::TransferAfterLogin {
                temp_key: "tk-restart".into(),
                imei: Some("device-a".into()),
            },
        )
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(engine.sync_state.latest_mobile_temp_key(), "tk-restart");
    assert!(events.lock().unwrap().is_empty());

    engine.sync_state.arm_auto_phone_sync();
    engine
        .handle_sync_control_event(
            &s_snap,
            MobileSyncControlEvent::TransferAfterLogin {
                temp_key: "tk-other".into(),
                imei: Some("device-b".into()),
            },
        )
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(engine.sync_state.latest_mobile_temp_key(), "tk-restart");
    assert!(events.lock().unwrap().is_empty());

    engine
        .handle_sync_control_event(
            &s_snap,
            MobileSyncControlEvent::TransferAfterLogin {
                temp_key: "tk-fresh".into(),
                imei: Some("device-a".into()),
            },
        )
        .await;

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while std::time::Instant::now() < deadline {
        if events
            .lock()
            .unwrap()
            .iter()
            .any(|ev| matches!(ev, CoreEvent::PhoneSyncFinished { .. }))
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    let finished_count = events
        .lock()
        .unwrap()
        .iter()
        .filter(|ev| matches!(ev, CoreEvent::PhoneSyncFinished { .. }))
        .count();
    assert_eq!(finished_count, 1);
    assert_eq!(engine.sync_state.latest_mobile_temp_key(), "tk-fresh");

    engine
        .handle_sync_control_event(
            &s_snap,
            MobileSyncControlEvent::TransferAfterLogin {
                temp_key: "tk-duplicate".into(),
                imei: Some("device-a".into()),
            },
        )
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let finished_after = events
        .lock()
        .unwrap()
        .iter()
        .filter(|ev| matches!(ev, CoreEvent::PhoneSyncFinished { .. }))
        .count();
    assert_eq!(finished_after, 1);
}

#[tokio::test]
async fn export_diagnostic_report_collects_scrubbed_logs_and_excludes_secrets() {
    use alolite_common::data_dir::AppPaths;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    std::fs::create_dir_all(paths.accounts_dir()).unwrap();
    std::fs::create_dir_all(paths.app_logs_dir()).unwrap();
    std::fs::create_dir_all(paths.crash_logs_dir()).unwrap();

    std::fs::write(
        paths.app_log_file(),
        "[E/http] failed at https://chat.zalo.me/api?zpw_sek=SECRET_TOKEN&imei=SECRET_IMEI\n",
    )
    .unwrap();
    std::fs::write(
        AppPaths::rotated_log_file(&paths.app_log_file()),
        "[W/sync] older rotated warning\n",
    )
    .unwrap();
    std::fs::write(
        paths.crash_log_file(),
        "[E/panic] panicked at core with token=RAW_PANIC_TOKEN\n",
    )
    .unwrap();
    std::fs::write(
        paths.session_file(),
        r#"{"zpw_sek":"DO_NOT_EXPORT_SESSION"}"#,
    )
    .unwrap();
    std::fs::write(paths.account_history_db("100"), b"DO_NOT_EXPORT_HISTORY_DB").unwrap();

    let session = Session::new(paths.clone(), false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let exported = engine.export_diagnostic_report().await.unwrap();
    let exported_path = PathBuf::from(&exported);
    assert!(exported_path.starts_with(paths.diagnostics_dir()));
    assert!(exported_path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&exported_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }

    let content = std::fs::read_to_string(&exported_path).unwrap();
    assert!(content.contains("=== AloLite Diagnostic Report ==="));
    assert!(content.contains("--- crash.log ---"));
    assert!(content.contains("--- latest.log.1 ---"));
    assert!(content.contains("--- latest.log ---"));
    assert!(content.contains("older rotated warning"));
    assert!(content.contains("zpw_sek=<redacted>"));
    assert!(!content.contains("SECRET_TOKEN"));
    assert!(!content.contains("SECRET_IMEI"));
    assert!(!content.contains("RAW_PANIC_TOKEN"));
    assert!(!content.contains("DO_NOT_EXPORT_SESSION"));
    assert!(!content.contains("DO_NOT_EXPORT_HISTORY_DB"));
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "multi-phase account-switch isolation integration test"
)]
async fn switch_account_isolates_threads_db_cookies_and_drops_stale_ws_events() {
    use std::sync::{Arc, Mutex as StdMutex};

    use reqwest::cookie::CookieStore;
    use serde_json::json;

    use crate::core::events::{CoreEvent, CoreEventSink};
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::messaging::Thread;
    use alolite_protocol::registry::ws;
    use alolite_protocol::session::LoginInfo;
    use alolite_protocol::socket::WsEvent;
    use alolite_storage::{save_threads_cache, MessageStore, StoredMessage, StoredThread};

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
    impl CoreEventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
        fn is_headless(&self) -> bool {
            false
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    std::fs::create_dir_all(paths.accounts_dir()).unwrap();

    // Seed Account A (live) and Account B (saved) in the same AppPaths.
    let mut sess_a = Session::new(paths.clone(), false, false).unwrap();
    sess_a.zpw_sek = Some("sek_a".into());
    sess_a.secret_key = Some(vec![1u8; 32]);
    sess_a.login = Some(LoginInfo {
        uin: "1001".into(),
        display_name: "Account A".into(),
        zpw_sek: "sek_a".into(),
        zpw_enk: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    sess_a.set_zpw_sek("sek_a".into());
    let chat_url = reqwest::Url::parse("https://tt-chat-wpa.zaloapp.com").unwrap();
    sess_a
        .jar
        .add_cookie_str("zpsid=acc_a_sid; Path=/", &chat_url);
    sess_a.save_to_file(paths.session_file()).unwrap();
    sess_a
        .save_to_file(paths.account_session_file("1001"))
        .unwrap();

    // Leave secret_key = None on Account B so switch_account never hits the live network.
    let mut sess_b = Session::new(paths.clone(), false, false).unwrap();
    sess_b.zpw_sek = Some("sek_b".into());
    sess_b.login = Some(LoginInfo {
        uin: "2002".into(),
        display_name: "Account B".into(),
        zpw_sek: "sek_b".into(),
        zpw_enk: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    sess_b
        .save_to_file(paths.account_session_file("2002"))
        .unwrap();

    let seed_account_data = |uin: &str, tid: &str, tname: &str, msg_id: &str, body: &str| {
        save_threads_cache(
            &paths,
            uin,
            &[Thread {
                id: tid.into(),
                name: tname.into(),
                ..Default::default()
            }],
        );
        let db_path = alolite_storage::db_path_for_account(&paths, uin);
        let mut store = MessageStore::open_with_keyring(
            &db_path,
            &alolite_common::keyring_store::MasterKeyStore::default(),
        )
        .unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: tid.into(),
                name: tname.into(),
                is_group: false,
                last_ts: 1_700_000_000_000,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: msg_id.into(),
                thread_id: tid.into(),
                sender_id: tid.into(),
                sender_name: tname.into(),
                text: body.into(),
                msg_type: "chat.text".into(),
                ts: 1_700_000_000_000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    };
    seed_account_data("1001", "thread_a", "Alice A", "m_a_1", "Hello A");
    seed_account_data("2002", "thread_b", "Bob B", "m_b_1", "Hello B");

    // Decoy legacy globals holding Account A data must never leak into Account B.
    std::fs::copy(
        paths.account_threads_cache_file("1001"),
        paths.threads_cache_file(),
    )
    .unwrap();
    std::fs::copy(paths.account_history_db("1001"), paths.legacy_history_db()).unwrap();

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(sess_a.clone())
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    let epoch_a = engine.store.current_epoch();

    engine.switch_account("2002").await;

    // 1. AccountSwitched event contains ONLY Account B's threads.
    let switched_threads = events
        .lock()
        .unwrap()
        .iter()
        .find_map(|ev| match ev {
            CoreEvent::AccountSwitched { uin, threads, .. } if uin == "2002" => {
                Some(threads.clone())
            }
            _ => None,
        })
        .expect("AccountSwitched for 2002 emitted");
    assert_eq!(switched_threads.len(), 1);
    assert_eq!(switched_threads[0].id, "thread_b");
    assert_eq!(switched_threads[0].messages.len(), 1);
    assert_eq!(switched_threads[0].messages[0].text, "Hello B");

    // 2. Session cookies and secret_key from Account A are gone.
    {
        let s_now = engine
            .session_arc()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(s_now.secret_key, None);
        let cookies = s_now
            .jar
            .cookies(&chat_url)
            .and_then(|v| v.to_str().ok().map(str::to_string))
            .unwrap_or_default();
        assert!(cookies.contains("zpw_sek=sek_b"));
        assert!(!cookies.contains("acc_a_sid"));
        assert!(!cookies.contains("sek_a"));
    }

    // 3. Stale Account A WS event at epoch_a is dropped without touching Account B DB or UI.
    let ev_count_before = events.lock().unwrap().len();
    let stale_ws = WsEvent {
        cmd: ws::PUSH_MSG_1_1,
        sub_cmd: 0,
        version: 1,
        payload: json!({
            "data": {
                "msgs": [{
                    "msgId": "m_a_stale",
                    "uidFrom": "thread_a",
                    "idTo": "thread_a",
                    "content": "Stale A message",
                    "msgType": "webchat",
                    "ts": "1700000009000",
                    "dName": "Alice A"
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };
    engine
        .handle_ws_event_at_epoch(&sess_a, epoch_a, stale_ws)
        .await;

    assert_eq!(events.lock().unwrap().len(), ev_count_before);
    assert!(engine
        .get_messages("thread_a", 10)
        .await
        .unwrap()
        .is_empty());
    let b_msgs = engine.get_messages("thread_b", 10).await.unwrap();
    assert_eq!(b_msgs.len(), 1);
    assert_eq!(b_msgs[0].msg_id, "m_b_1");

    // 4. Account A's own DB remains intact.
    let db_a = MessageStore::open_with_keyring(
        paths.account_history_db("1001"),
        &alolite_common::keyring_store::MasterKeyStore::default(),
    )
    .unwrap();
    let a_msgs = db_a.messages_for("thread_a", 10).unwrap();
    assert_eq!(a_msgs.len(), 1);
    assert_eq!(a_msgs[0].msg_id, "m_a_1");
}

#[tokio::test]
async fn gif_commands_respect_settings_and_auth_without_network() {
    use std::sync::{Arc, Mutex as StdMutex};

    use crate::core::events::{CoreEvent, CoreEventSink};
    use crate::core::ipc::{CoreCommand, CoreErrorCode, CoreEventDto};
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::messaging::GifItem;

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
    impl CoreEventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let session = Session::new(paths, false, false).unwrap();
    let events = Arc::new(StdMutex::new(Vec::new()));
    let engine = Arc::new(
        CoreEngine::builder(session)
            .db_path(":memory:")
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .sink(Arc::new(CollectSink(Arc::clone(&events))))
            .build(),
    );

    // SendGif must require authentication.
    let sample_gif = GifItem {
        id: "gif_1".into(),
        url: "https://media.giphy.com/media/1/giphy.gif".into(),
        thumb_url: "https://media.giphy.com/media/1/200w.gif".into(),
        width: 320,
        height: 240,
    };
    let err = engine
        .dispatch_command(CoreCommand::SendGif {
            to_id: "12345".into(),
            gif: sample_gif.clone(),
            is_group: false,
        })
        .await
        .expect_err("unauthenticated SendGif must fail");
    assert_eq!(err.code, CoreErrorCode::NotLoggedIn);

    // Disabling enable_gif_search short-circuits both trending and search with empty results.
    engine.update_settings_with(|s| {
        s.enable_gif_search = false;
    });
    engine
        .dispatch_command(CoreCommand::FetchTrendingGifs {
            offset: 0,
            limit: 12,
        })
        .await
        .unwrap();
    engine
        .dispatch_command(CoreCommand::SearchGifs {
            keyword: "cat".into(),
            offset: 0,
            limit: 12,
        })
        .await
        .unwrap();

    let captured = events.lock().unwrap();
    assert!(captured.iter().any(|ev| matches!(
        ev,
        CoreEvent::TrendingGifsLoaded { items, offset: 0, has_more: false, error }
            if items.is_empty() && error.is_none()
    )));
    assert!(captured.iter().any(|ev| matches!(
        ev,
        CoreEvent::GifSearchResults { keyword, items, offset: 0, has_more: false, error }
            if keyword == "cat" && items.is_empty() && error.is_none()
    )));

    // CoreEventDto serialization round-trip for GifSent.
    let dto = CoreEventDto::from(CoreEvent::GifSent {
        client_message_id: "1731215400123".into(),
        thread_id: "12345".into(),
        msg_id: "90001".into(),
        gif: sample_gif,
    });
    let val = serde_json::to_value(dto).unwrap();
    assert_eq!(val["type"], "GifSent");
    assert_eq!(val["payload"]["thread_id"], "12345");
    assert_eq!(val["payload"]["gif"]["id"], "gif_1");
}

#[test]
fn core_engine_instances_have_isolated_privacy_policies() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let engine_a =
        CoreEngine::builder(Session::new(AppPaths::new(dir_a.path()), false, false).unwrap())
            .persist_settings(false)
            .build();
    let engine_b =
        CoreEngine::builder(Session::new(AppPaths::new(dir_b.path()), false, false).unwrap())
            .persist_settings(false)
            .build();

    let settings_a = AppSettings {
        block_typing: true,
        block_seen: true,
        ..Default::default()
    };
    engine_a.save_settings(settings_a);

    let policy_a = engine_a.session_snapshot().privacy.state();
    let policy_b = engine_b.session_snapshot().privacy.state();
    assert_eq!(policy_a, (true, false, true));
    assert_eq!(policy_b, (false, false, false));
}

#[tokio::test]
async fn auth_post_rpc_guards_reject_stale_apply_after_logout_or_switch_account() {
    use serde_json::json;

    use alolite_protocol::auth::login::LoginConfigWireData;
    use alolite_protocol::session::server_info::ServerInfoWireData;
    use alolite_protocol::session::LoginInfo;
    use alolite_protocol::wire::WireData;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    std::fs::create_dir_all(paths.accounts_dir()).unwrap();

    // Seed Account A (live) and Account B (saved) in the same AppPaths.
    let mut sess_a = Session::new(paths.clone(), false, false).unwrap();
    sess_a.zpw_sek = Some("sek_a".into());
    sess_a.secret_key = Some(vec![1u8; 32]);
    sess_a.login = Some(LoginInfo {
        uin: "1001".into(),
        display_name: "Account A".into(),
        zpw_sek: "sek_a".into(),
        zpw_enk: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    sess_a.set_zpw_sek("sek_a".into());
    sess_a.save_to_file(paths.session_file()).unwrap();
    sess_a
        .save_to_file(paths.account_session_file("1001"))
        .unwrap();

    let mut sess_b = Session::new(paths.clone(), false, false).unwrap();
    sess_b.zpw_sek = Some("sek_b".into());
    sess_b.login = Some(LoginInfo {
        uin: "2002".into(),
        display_name: "Account B".into(),
        zpw_sek: "sek_b".into(),
        zpw_enk: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    sess_b
        .save_to_file(paths.account_session_file("2002"))
        .unwrap();

    let engine = CoreEngine::builder(sess_a.clone())
        .db_path(":memory:")
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let stale_cfg = LoginConfigWireData::from_value(&json!({
        "uid": "1001",
        "zpw_sek": "sek_a_resurrected",
        "zpw_enk": "0102030405060708090a0b0c0d0e0f10",
        "dName": "Resurrected A"
    }));
    let stale_login_info = json!({
        "error_code": 0,
        "data": {
            "uid": "1001",
            "zpw_sek": "sek_a_resurrected",
            "zpw_enk": "0102030405060708090a0b0c0d0e0f10",
            "dName": "Resurrected A"
        }
    });
    let server_info = ServerInfoWireData::from_value(&json!({
        "qrFormatTrustDevice": 99
    }));

    // 1. Interleaved logout() must block every post-RPC apply from resurrecting the session.
    let (_probe_before_logout, guard_before_logout) = engine.capture_auth_rpc_probe();
    engine.logout().await;

    assert!(!engine.apply_login_password_guarded(&guard_before_logout, Some(&stale_cfg)));
    assert!(!engine.apply_login_info_guarded(&guard_before_logout, &stale_login_info));
    assert!(engine
        .apply_synced_profile_guarded(
            &guard_before_logout,
            Some(("1001".into(), "Resurrected A".into())),
            Some("https://cdn.example/a.jpg"),
            Some("https://cdn.example/fallback.jpg"),
        )
        .is_none());
    assert!(!engine.apply_server_info_guarded(&guard_before_logout, &server_info));

    {
        let s = engine.lock_session();
        assert!(!s.has_live_credentials());
        assert!(s.login.is_none());
        assert!(s.zpw_sek.is_none());
        assert!(s.secret_key.is_none());
    }

    // 2. Interleaved switch_account() must block stale Account A applies from corrupting Account B.
    {
        let mut s = engine.lock_session();
        *s = sess_a;
    }
    let (_probe_a, guard_a) = engine.capture_auth_rpc_probe();
    engine.switch_account("2002").await;

    assert!(!engine.apply_login_password_guarded(&guard_a, Some(&stale_cfg)));
    assert!(!engine.apply_login_info_guarded(&guard_a, &stale_login_info));
    assert!(engine
        .apply_synced_profile_guarded(
            &guard_a,
            Some(("1001".into(), "Account A".into())),
            Some("https://cdn.example/a.jpg"),
            Some("https://cdn.example/fallback.jpg"),
        )
        .is_none());
    assert!(!engine.apply_server_info_guarded(&guard_a, &server_info));

    {
        let s = engine.lock_session();
        assert_eq!(s.zpw_sek.as_deref(), Some("sek_b"));
        let login = s.login.as_ref().expect("Account B login preserved");
        assert_eq!(login.uin, "2002");
        assert_eq!(login.display_name, "Account B");
        assert!(login.avatar.is_empty());
    }

    // 3. Matching guard on a live session succeeds and applies profile updates.
    {
        let mut s = engine.lock_session();
        s.secret_key = Some(vec![2u8; 32]);
    }
    let (_probe_b, guard_b) = engine.capture_auth_rpc_probe();
    let updated = engine
        .apply_synced_profile_guarded(
            &guard_b,
            Some(("2002".into(), "Account B Updated".into())),
            Some("https://cdn.example/b.jpg"),
            None,
        )
        .expect("matching guard on live session must apply");
    let login_b = updated.login.as_ref().expect("Account B login present");
    assert_eq!(login_b.uin, "2002");
    assert_eq!(login_b.display_name, "Account B Updated");
    assert_eq!(login_b.avatar, "https://cdn.example/b.jpg");
}

struct TestEventSink(Arc<std::sync::Mutex<Vec<CoreEvent>>>);

impl CoreEventSink for TestEventSink {
    fn emit(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

#[tokio::test]
async fn handle_expired_session_for_epoch_deduplicates_concurrent_600_at_same_epoch() {
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::session::LoginInfo;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.zpw_sek = Some("sek_a".into());
    session.secret_key = Some(vec![1u8; 32]);
    session.login = Some(LoginInfo {
        uin: "1001".into(),
        display_name: "Account A".into(),
        avatar: String::new(),
        zpw_enk: "enk_a".into(),
        zpw_sek: "sek_a".into(),
        send2me_id: String::new(),
    });

    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn CoreEventSink> = Arc::new(TestEventSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("1001");
    engine.set_session_verified(true);
    {
        let mut ps = engine.poll_state.lock().await;
        ps.last_action_id = "9999".into();
    }

    let (_, uin, epoch) = engine.session_rpc_context();
    assert_eq!(uin, "1001");

    let (r1, r2) = tokio::join!(
        engine.handle_expired_session_for_epoch(&uin, epoch, "expired-1"),
        engine.handle_expired_session_for_epoch(&uin, epoch, "expired-2"),
    );
    assert_ne!(r1, r2, "exactly one concurrent expiry must win the CAS");

    assert!(
        !engine
            .handle_expired_session_for_epoch(&uin, epoch, "expired-3")
            .await
    );
    assert_eq!(engine.store.active_uin(), "");
    assert!(!engine.is_session_verified());
    assert_eq!(engine.poll_state.lock().await.last_action_id, "1");
    assert!(!engine.lock_session().has_live_credentials());

    let expired_events = events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, CoreEvent::SessionExpired(_)))
        .count();
    assert_eq!(expired_events, 1);
}

#[tokio::test]
async fn handle_rpc_expiry_if_needed_ignores_stale_epoch_and_non_expired_errors() {
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::session::{LoginInfo, SessionError};

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut session = Session::new(paths, false, false).unwrap();
    session.zpw_sek = Some("sek_a".into());
    session.secret_key = Some(vec![1u8; 32]);
    session.login = Some(LoginInfo {
        uin: "1001".into(),
        display_name: "Account A".into(),
        avatar: String::new(),
        zpw_enk: "enk_a".into(),
        zpw_sek: "sek_a".into(),
        send2me_id: String::new(),
    });

    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn CoreEventSink> = Arc::new(TestEventSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    let epoch_a = engine.store.switch_account("1001");

    let net_err = anyhow::anyhow!("transient network timeout");
    assert!(
        !engine
            .handle_rpc_expiry_if_needed("1001", epoch_a, &net_err, "should-not-fire")
            .await
    );
    assert_eq!(engine.store.active_uin(), "1001");
    assert_eq!(engine.store.current_epoch(), epoch_a);

    let _epoch_b = engine.store.switch_account("2002");
    let expired_err: anyhow::Error = SessionError {
        code: 600,
        message: "session expired".into(),
        url: String::new(),
    }
    .into();
    assert!(
        !engine
            .handle_rpc_expiry_if_needed("1001", epoch_a, &expired_err, "stale-a")
            .await
    );
    assert_eq!(engine.store.active_uin(), "2002");
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .all(|e| !matches!(e, CoreEvent::SessionExpired(_))));
}

#[tokio::test]
async fn logout_is_idempotent_and_preserves_saved_account_snapshot() {
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::session::LoginInfo;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.zpw_sek = Some("sek_a".into());
    session.secret_key = Some(vec![1u8; 32]);
    session.login = Some(LoginInfo {
        uin: "1001".into(),
        display_name: "Account A".into(),
        avatar: String::new(),
        zpw_enk: "enk_a".into(),
        zpw_sek: "sek_a".into(),
        send2me_id: String::new(),
    });
    std::fs::write(
        paths.session_file(),
        r#"{"login":{"uin":"1001","display_name":"Account A"}}"#,
    )
    .unwrap();
    let legacy_db = paths.legacy_history_db();
    let mut legacy_wal = legacy_db.as_os_str().to_os_string();
    legacy_wal.push("-wal");
    std::fs::write(&legacy_db, b"legacy").unwrap();
    std::fs::write(&legacy_wal, b"wal").unwrap();

    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("1001");

    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancelled_bg = Arc::clone(&cancelled);
    let mut account_rx = engine.lifecycle.account_rx();
    engine.lifecycle.spawn_account(async move {
        super::lifecycle::wait_cancelled(&mut account_rx).await;
        cancelled_bg.store(true, std::sync::atomic::Ordering::SeqCst);
    });

    engine.logout().await;
    assert!(cancelled.load(std::sync::atomic::Ordering::SeqCst));
    assert!(paths.account_session_file("1001").exists());
    assert!(!paths.session_file().exists());
    assert!(!legacy_db.exists());
    assert!(!std::path::Path::new(&legacy_wal).exists());

    engine.logout().await;
    assert!(paths.account_session_file("1001").exists());
    assert_eq!(engine.store.active_uin(), "");
    assert_eq!(engine.poll_state.lock().await.last_action_id, "1");
}

#[tokio::test]
async fn wipe_local_data_preserves_login_while_draining_tasks_and_resetting_poll_state_inv6() {
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::session::LoginInfo;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.zpw_sek = Some("sek_a".into());
    session.secret_key = Some(vec![1u8; 32]);
    session.login = Some(LoginInfo {
        uin: "1001".into(),
        display_name: "Account A".into(),
        avatar: String::new(),
        zpw_enk: "enk_a".into(),
        zpw_sek: "sek_a".into(),
        send2me_id: String::new(),
    });
    std::fs::write(paths.session_file(), b"keep-session").unwrap();
    let legacy_db = paths.legacy_history_db();
    std::fs::write(&legacy_db, b"legacy").unwrap();

    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn CoreEventSink> = Arc::new(TestEventSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    let before_epoch = engine.store.switch_account("1001");
    engine.set_session_verified(true);
    engine.set_known_threads(vec![("t1".into(), "Alice".into(), false)]);
    engine
        .poll_failures
        .store(3, std::sync::atomic::Ordering::Relaxed);
    {
        let mut ps = engine.poll_state.lock().await;
        ps.last_action_id = "8888".into();
    }

    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancelled_bg = Arc::clone(&cancelled);
    let mut account_rx = engine.lifecycle.account_rx();
    engine.lifecycle.spawn_account(async move {
        super::lifecycle::wait_cancelled(&mut account_rx).await;
        cancelled_bg.store(true, std::sync::atomic::Ordering::SeqCst);
    });

    engine.wipe_local_data().await;

    assert!(cancelled.load(std::sync::atomic::Ordering::SeqCst));
    assert!(engine.store.current_epoch() > before_epoch);
    assert_eq!(engine.store.active_uin(), "1001");
    assert!(engine.is_session_verified());
    assert!(engine.lock_session().has_live_credentials());
    assert!(paths.session_file().exists());
    assert!(!legacy_db.exists());
    assert!(engine.known_threads_snapshot().is_empty());
    assert_eq!(
        engine
            .poll_failures
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    assert_eq!(engine.poll_state.lock().await.last_action_id, "1"); // (INV-6)
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, CoreEvent::LocalDataWiped)));
}

#[tokio::test]
async fn reset_app_data_removes_all_files_and_resets_session_to_logged_out() {
    use alolite_common::data_dir::AppPaths;
    use alolite_protocol::session::LoginInfo;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.zpw_sek = Some("sek_a".into());
    session.secret_key = Some(vec![1u8; 32]);
    session.login = Some(LoginInfo {
        uin: "1001".into(),
        display_name: "Account A".into(),
        avatar: String::new(),
        zpw_enk: "enk_a".into(),
        zpw_sek: "sek_a".into(),
        send2me_id: String::new(),
    });
    std::fs::write(paths.session_file(), b"keep-session").unwrap();
    std::fs::write(paths.settings_file(), b"{}").unwrap();
    std::fs::create_dir_all(paths.accounts_dir()).unwrap();
    std::fs::write(paths.account_hidden_pin_file("1001"), b"hash").unwrap();

    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn CoreEventSink> = Arc::new(TestEventSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("1001");
    engine.set_session_verified(true);

    engine.reset_app_data().await;

    assert_eq!(engine.store.active_uin(), "");
    assert!(!engine.is_session_verified());
    assert!(!engine.lock_session().has_live_credentials());
    assert!(!paths.session_file().exists());
    assert!(!paths.settings_file().exists());
    assert!(!paths.accounts_dir().exists());
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, CoreEvent::AppDataReset)));
}

#[tokio::test]
async fn apply_login_info_guarded_hydrates_qr_confirm_session_before_secret_key_exists() {
    use serde_json::json;

    use alolite_protocol::auth::login::{apply_login_config, LoginConfigWireData};
    use alolite_protocol::wire::WireData;

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let sess = Session::new(paths, false, false).unwrap();
    let engine = CoreEngine::builder(sess)
        .db_path(":memory:")
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    // Post-qr::confirm state has `zpw_sek` + `login.uin` but not `zpw_enk` (`secret_key`) yet.
    {
        let mut s = engine.lock_session();
        s.set_zpw_sek("fixture_sek_qr".into());
        let cfg = LoginConfigWireData::from_value(&json!({
            "uid": "10001234567890123"
        }));
        apply_login_config(&mut s, &cfg);
        assert!(
            !s.has_live_credentials(),
            "secret_key is still absent until getLoginInfo runs"
        );
    }

    let (_probe, guard) = engine.capture_auth_rpc_probe();
    let login_info = json!({
        "error_code": 0,
        "data": {
            "dkey": "10001234567890123",
            "zpw_enk": "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=",
            "send2me_id": "10001234567890123_0",
            "display_name": "Fixture User"
        }
    });

    assert!(
        engine.apply_login_info_guarded(&guard, &login_info),
        "getLoginInfo must hydrate zpw_enk onto a freshly confirmed QR session"
    );

    let updated = engine
        .apply_synced_profile_guarded(
            &guard,
            Some(("10001234567890123".into(), "Fixture User".into())),
            None,
            None,
        )
        .expect("profile sync guard must succeed once zpw_enk is hydrated");
    assert!(updated.has_live_credentials());
    assert_eq!(
        updated.login.as_ref().map(|l| l.display_name.as_str()),
        Some("Fixture User")
    );

    // Must still reject expired or unauthenticated sessions.
    {
        let mut s = engine.lock_session();
        s.mark_expired();
    }
    let (_expired_probe, expired_guard) = engine.capture_auth_rpc_probe();
    assert!(!engine.apply_login_info_guarded(&expired_guard, &login_info));
}

#[tokio::test]
async fn emit_login_failed_if_pending_notifies_only_when_session_not_logged_out() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let mut sess = Session::new(paths, false, false).unwrap();
    sess.set_zpw_sek("fixture_sek".into());

    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let engine = CoreEngine::builder(sess)
        .sink(Arc::new(TestEventSink(Arc::clone(&events))))
        .db_path(":memory:")
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let (_probe, guard) = engine.capture_auth_rpc_probe();
    engine.emit_login_failed_if_pending(&guard, "missing zpw_enk");
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, CoreEvent::LoginFailed(_)))
            .count(),
        1
    );

    engine.logout().await;
    engine.emit_login_failed_if_pending(&guard, "stale failure");
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, CoreEvent::LoginFailed(_)))
            .count(),
        1
    );
}

#[tokio::test]
async fn check_url_safety_short_circuits_invalid_scheme_without_network() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let called = Arc::new(AtomicBool::new(false));
    let called_clone = Arc::clone(&called);
    let res = engine
        .check_url_safety_with(
            "javascript:alert(1)",
            Duration::from_millis(50),
            move |_| async move {
                called_clone.store(true, Ordering::SeqCst);
                Ok(true)
            },
        )
        .await;

    assert_eq!(
        res.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::InvalidScheme
    );
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn check_url_safety_caches_safe_and_unsafe_verdicts() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let calls = Arc::new(AtomicU32::new(0));
    let c1 = Arc::clone(&calls);
    let first = engine
        .check_url_safety_with(
            "https://Phish.Example/login",
            Duration::from_millis(50),
            move |_| async move {
                c1.fetch_add(1, Ordering::SeqCst);
                Ok(false)
            },
        )
        .await;
    assert_eq!(
        first.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::Unsafe
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Case-insensitive cache hit must skip the network probe.
    let c2 = Arc::clone(&calls);
    let second = engine
        .check_url_safety_with(
            "  https://phish.example/login  ",
            Duration::from_millis(50),
            move |_| async move {
                c2.fetch_add(1, Ordering::SeqCst);
                Ok(true)
            },
        )
        .await;
    assert_eq!(
        second.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::Unsafe
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn check_url_safety_falls_back_open_on_timeout_without_caching() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let timed_out = engine
        .check_url_safety_with(
            "https://slow.example/page",
            Duration::from_millis(20),
            |_| async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Ok(false)
            },
        )
        .await;
    assert_eq!(
        timed_out.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::FallbackOpen
    );

    // Timeout must not be cached, so a subsequent fast response is honored.
    let retry = engine
        .check_url_safety_with(
            "https://slow.example/page",
            Duration::from_millis(50),
            |_| async { Ok(false) },
        )
        .await;
    assert_eq!(
        retry.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::Unsafe
    );
}

#[tokio::test]
async fn check_url_safety_falls_back_open_on_error_without_caching() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let errored = engine
        .check_url_safety_with(
            "https://flaky.example/page",
            Duration::from_millis(50),
            |_| async { Err(anyhow::anyhow!("network down")) },
        )
        .await;
    assert_eq!(
        errored.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::FallbackOpen
    );

    let retry = engine
        .check_url_safety_with(
            "https://flaky.example/page",
            Duration::from_millis(50),
            |_| async { Ok(true) },
        )
        .await;
    assert_eq!(
        retry.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::Safe
    );
}

#[tokio::test]
async fn check_url_safety_falls_back_open_when_logged_out() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let safe_fallback = engine.check_url_safety("https://example.com").await;
    assert_eq!(
        safe_fallback.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::FallbackOpen
    );

    let invalid = engine.check_url_safety("file:///etc/passwd").await;
    assert_eq!(
        invalid.verdict,
        alolite_protocol::messaging::UrlSafetyVerdict::InvalidScheme
    );
}

#[tokio::test]
async fn bootstrap_snapshot_returns_under_one_second_when_profile_and_group_hosts_stall() {
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    use alolite_common::data_dir::AppPaths;
    use alolite_common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
    use alolite_protocol::messaging::Thread;
    use alolite_protocol::session::LoginInfo;
    use alolite_storage::{save_threads_cache, MessageStore, StoredMessage, StoredThread};

    // Blackhole listener: accepts TCP connections and intentionally stalls without replying.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stall_host = format!("http://{}", listener.local_addr().unwrap());

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.zpw_sek = Some("sek_offline_boot".into());
    session.secret_key = Some(vec![7u8; 32]);
    session.domains.skip_builtin_candidates = true;
    session.domains.profile = stall_host.clone();
    session.domains.group = stall_host.clone();
    session.domains.friend = stall_host.clone();
    session.login = Some(LoginInfo {
        uin: "777001".into(),
        display_name: "Offline User".into(),
        avatar: String::new(),
        zpw_enk: String::new(),
        zpw_sek: "sek_offline_boot".into(),
        send2me_id: String::new(),
    });

    let thread = Thread {
        id: "g99001".into(),
        name: "Nhóm 99001".into(),
        is_group: true,
        ..Default::default()
    };
    save_threads_cache(&paths, "777001", &[thread]);
    let db_path = alolite_storage::db_path_for_account(&paths, "777001");
    {
        let mut store = MessageStore::open_with_keyring(&db_path, &key_store).unwrap();
        store
            .upsert_thread(&StoredThread {
                thread_id: "g99001".into(),
                name: "Nhóm 99001".into(),
                is_group: true,
                last_ts: 1_700_000_000_000,
            })
            .unwrap();
        store
            .upsert_message(&StoredMessage {
                msg_id: "m_offline_1".into(),
                thread_id: "g99001".into(),
                sender_id: "peer_2".into(),
                sender_name: "Bob".into(),
                text: "Cached offline message".into(),
                msg_type: "chat.text".into(),
                ts: 1_700_000_000_000,
                is_outgoing: false,
                raw_json: String::new(),
                is_recalled: false,
            })
            .unwrap();
    }

    let engine = CoreEngine::builder(session)
        .key_store(key_store)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let started = Instant::now();
    let snap = engine.bootstrap_snapshot().await;
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_secs(1),
        "bootstrap_snapshot must return in <1s offline, took {elapsed:?}"
    ); // (INV-10)
    assert!(snap.logged_in);
    assert_eq!(snap.uin, "777001");
    assert_eq!(snap.threads.len(), 1);
    assert_eq!(snap.threads[0].id, "g99001");
    assert_eq!(snap.threads[0].messages.len(), 1);
    assert_eq!(snap.threads[0].messages[0].text, "Cached offline message");

    engine.shutdown(Duration::from_millis(200)).await;
    drop(listener);
}

#[tokio::test]
async fn persist_resolved_names_subset_preserves_already_resolved_cached_threads() {
    use alolite_common::data_dir::AppPaths;
    use alolite_common::keyring_store::{InMemoryKeyringBackend, MasterKeyStore};
    use alolite_protocol::messaging::Thread;
    use alolite_protocol::session::LoginInfo;
    use alolite_storage::{load_threads_cache, save_threads_cache};

    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(dir.path());
    let key_store = MasterKeyStore::with_backend(Arc::new(InMemoryKeyringBackend::default()));

    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.login = Some(LoginInfo {
        uin: "888001".into(),
        display_name: "Cache User".into(),
        avatar: String::new(),
        zpw_enk: String::new(),
        zpw_sek: String::new(),
        send2me_id: String::new(),
    });
    let engine = CoreEngine::builder(session)
        .key_store(key_store)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();

    let resolved = Thread {
        id: "peer_ok".into(),
        name: "Alice".into(),
        avatar: Some("https://example.com/alice.jpg".into()),
        is_group: false,
        ..Default::default()
    };
    let unresolved = Thread {
        id: "g555".into(),
        name: "Nhóm 555".into(),
        is_group: true,
        ..Default::default()
    };
    save_threads_cache(&paths, "888001", &[resolved, unresolved]);

    let updated_subset = vec![Thread {
        id: "g555".into(),
        name: "Engineering Group".into(),
        avatar: Some("https://example.com/grp.jpg".into()),
        is_group: true,
        ..Default::default()
    }];
    let epoch = engine.store.current_epoch();
    engine
        .store
        .persist_resolved_names_subset_for("888001", epoch, updated_subset)
        .await
        .unwrap();

    let cached = load_threads_cache(&paths, "888001");
    assert_eq!(cached.len(), 2); // (INV-10)
    assert!(cached
        .iter()
        .any(|t| t.id == "peer_ok" && t.name == "Alice"));
    assert!(cached
        .iter()
        .any(|t| t.id == "g555" && t.name == "Engineering Group"));
}
