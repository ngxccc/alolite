use super::*;
use crate::protocol::session::Session;
use crate::storage::{MessageStore, StoredMessage};

#[tokio::test]
async fn core_engine_runs_ui_free_and_queries_sqlite_store() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let db_file = std::env::temp_dir().join(format!("alolite-core-test-{nonce}.db"));
    let db_path = db_file.to_string_lossy().into_owned();

    {
        let mut store = MessageStore::open(&db_path).unwrap();
        store
            .upsert_thread(&crate::storage::StoredThread {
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
            })
            .unwrap();
    }

    let session = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::headless(session, &db_path);

    let st = engine.status().await;
    assert!(!st.logged_in);
    assert_eq!(st.threads_in_db, 1);

    let hits = engine.search_messages("CoreEngine", 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].msg_id, "m_core_1");

    let msgs = engine.get_messages("t_core", 10).await.unwrap();
    assert_eq!(msgs.len(), 1);

    let _ = std::fs::remove_file(&db_file);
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

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::with_db_path(session, ":memory:", sink);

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

    use crate::protocol::messaging::Thread;
    use crate::protocol::registry::ws;
    use crate::protocol::session::LoginInfo;
    use crate::protocol::socket::WsEvent;

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
    impl CoreEventSink for CollectSink {
        fn emit(&self, ev: CoreEvent) {
            self.0.lock().unwrap().push(ev);
        }
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let db_file = std::env::temp_dir().join(format!("alolite-ws-engine-{nonce}.db"));
    let db_path = db_file.to_string_lossy().into_owned();

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let mut session = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
        false,
    )
    .unwrap();
    session.login = Some(LoginInfo {
        uin: "uin_ws_engine".into(),
        display_name: "Tester".into(),
        ..Default::default()
    });
    let engine = CoreEngine::with_db_path(session, &db_path, sink);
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

    let s_snap = engine.session_arc().lock().await.clone();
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

    let _ = std::fs::remove_file(&db_file);
    let _ = std::fs::remove_file(format!("{db_path}-wal"));
    let _ = std::fs::remove_file(format!("{db_path}-shm"));
}

#[tokio::test]
async fn bootstrap_snapshot_syncs_pin_mute_hide_from_engine_settings() {
    use crate::protocol::messaging::Thread;

    let session = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::headless(session, ":memory:");

    let mut settings = engine.settings();
    settings.pinned_threads.push("g12345".into());
    settings.muted_threads.insert("g12345".into(), -1);
    settings.hidden_threads.insert("u_hidden".into());
    engine.save_settings(settings);

    let preloaded = vec![
        Thread {
            id: "12345".into(),
            name: "Group A".into(),
            is_group: true,
            ..Default::default()
        },
        Thread {
            id: "u_hidden".into(),
            name: "Hidden User".into(),
            is_group: false,
            ..Default::default()
        },
    ];

    let snap = engine.bootstrap_snapshot(preloaded).await;
    let grp = snap.threads.iter().find(|t| t.id == "12345").unwrap();
    assert!(grp.presentation.pinned);
    assert!(grp.presentation.muted);
    assert!(grp.unread.muted);
    assert!(!grp.presentation.hidden);

    let hidden = snap.threads.iter().find(|t| t.id == "u_hidden").unwrap();
    assert!(hidden.presentation.hidden);
    assert!(!hidden.presentation.pinned);
}
