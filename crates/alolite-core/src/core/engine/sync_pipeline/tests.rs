use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::Mutex as StdMutex;

use serde_json::json;

use super::transport::SyncTransport;
use super::*;
use crate::core::engine::store_handle::StoreError;
use alolite_protocol::messaging::polling::{CloudMessagesPage, PollBatch};
use alolite_protocol::session::SessionError;
use alolite_protocol::socket::WsEvent;
use alolite_protocol::LastMsgsBatch;
use alolite_storage::MessageStore;

struct FakeSyncTransport {
    poll_results: StdMutex<VecDeque<anyhow::Result<PollBatch>>>,
    last_msgs_results: StdMutex<VecDeque<anyhow::Result<LastMsgsBatch>>>,
    last_msgs_calls: AtomicU32,
    last_seen_results: StdMutex<VecDeque<anyhow::Result<serde_json::Value>>>,
    last_seen_calls: AtomicU32,
    resolved_names: StdMutex<Vec<(String, String)>>,
    friends_result: StdMutex<Option<anyhow::Result<Vec<Thread>>>>,
    groups_result: StdMutex<Option<anyhow::Result<Vec<Thread>>>>,
    cloud_results: StdMutex<HashMap<String, CloudMessagesPage>>,
    mute_result: StdMutex<Option<anyhow::Result<MuteSnapshot>>>,
    pinned_result: StdMutex<Option<anyhow::Result<Vec<PinnedThreadRef>>>>,
    aliases_result: StdMutex<Option<anyhow::Result<HashMap<String, String>>>>,
    on_poll: StdMutex<Option<Box<dyn FnMut() + Send>>>,
}

impl FakeSyncTransport {
    fn new(
        poll_results: Vec<anyhow::Result<PollBatch>>,
        last_msgs_results: Vec<anyhow::Result<LastMsgsBatch>>,
    ) -> Self {
        Self {
            poll_results: StdMutex::new(poll_results.into()),
            last_msgs_results: StdMutex::new(last_msgs_results.into()),
            last_msgs_calls: AtomicU32::new(0),
            last_seen_results: StdMutex::new(VecDeque::new()),
            last_seen_calls: AtomicU32::new(0),
            resolved_names: StdMutex::new(Vec::new()),
            friends_result: StdMutex::new(None),
            groups_result: StdMutex::new(None),
            cloud_results: StdMutex::new(HashMap::new()),
            mute_result: StdMutex::new(None),
            pinned_result: StdMutex::new(None),
            aliases_result: StdMutex::new(None),
            on_poll: StdMutex::new(None),
        }
    }
}

impl SyncTransport for FakeSyncTransport {
    async fn get_chat_from_polling(&self, ps: &mut PollState) -> anyhow::Result<PollBatch> {
        if let Some(cb) = self.on_poll.lock().unwrap().as_mut() {
            cb();
        }
        let next = self
            .poll_results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(PollBatch::from_wire(json!({}), 0)));
        if next.is_ok() {
            ps.last_action_id = "999".to_string();
        }
        next
    }

    async fn get_last_msgs(&self, _thread_ids: &[String]) -> anyhow::Result<LastMsgsBatch> {
        self.last_msgs_calls.fetch_add(1, Ordering::Relaxed);
        self.last_msgs_results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(LastMsgsBatch::new(json!({}))))
    }

    async fn get_last_seen(
        &self,
        _group_ids: &[String],
        _user_ids: &[String],
    ) -> anyhow::Result<serde_json::Value> {
        self.last_seen_calls.fetch_add(1, Ordering::Relaxed);
        self.last_seen_results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(json!({})))
    }

    async fn resolve_thread_names(&self, threads: &mut [Thread]) {
        let map = self.resolved_names.lock().unwrap();
        for t in threads.iter_mut() {
            if let Some((_, name)) = map.iter().find(|(id, _)| id == &t.id) {
                t.name = name.clone();
            }
        }
    }

    async fn get_friends(&self) -> anyhow::Result<Vec<Thread>> {
        self.friends_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(Vec::new()))
    }

    async fn get_groups(&self) -> anyhow::Result<Vec<Thread>> {
        self.groups_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(Vec::new()))
    }

    async fn get_cloud_messages(
        &self,
        conv_id: &str,
        _global_msg_id: &str,
        _is_old: bool,
        _count: u32,
    ) -> anyhow::Result<CloudMessagesPage> {
        Ok(self
            .cloud_results
            .lock()
            .unwrap()
            .remove(conv_id)
            .unwrap_or_else(|| CloudMessagesPage::from_wire(json!({}))))
    }

    async fn get_mute_snapshot(&self, now_unix: i64) -> anyhow::Result<MuteSnapshot> {
        self.mute_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(MuteSnapshot::from_wire(json!({}), now_unix)))
    }

    async fn get_pinned_refs(&self) -> anyhow::Result<Vec<PinnedThreadRef>> {
        self.pinned_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(Vec::new()))
    }

    async fn get_contact_aliases(&self) -> anyhow::Result<HashMap<String, String>> {
        self.aliases_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(HashMap::new()))
    }
}

fn test_store(tag: &str, uin: &str) -> (tempfile::TempDir, String, StoreHandle) {
    let dir = tempfile::tempdir().unwrap();
    let db_str = dir
        .path()
        .join(format!("sync_pipe_{tag}.db"))
        .to_string_lossy()
        .into_owned();
    let store = StoreHandle::new(
        alolite_common::data_dir::AppPaths::new(dir.path()),
        Some(db_str.clone()),
        uin,
    );
    (dir, db_str, store)
}

fn wire_msg(msg_id: &str, uid_from: &str, id_to: &str, ts_ms: i64) -> serde_json::Value {
    json!({
        "msgId": msg_id,
        "uidFrom": uid_from,
        "idTo": id_to,
        "content": format!("msg {msg_id}"),
        "msgType": "webchat",
        "ts": ts_ms.to_string(),
        "dName": "Alice"
    })
}

#[tokio::test]
async fn poll_tick_persists_messages_unread_and_poll_cursor_when_batch_arrives_inv6() {
    let (_dir, db_str, store) = test_store("inv6", "uin_test");
    store
        .persist_threads(vec![Thread {
            id: "peer_1".into(),
            name: "peer_1".into(),
            ..Default::default()
        }])
        .await;
    store.mark_thread_seen("peer_1", "1000").await;
    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let failures = AtomicU32::new(0);
    let paused = AtomicU64::new(0);
    let known_threads = StdMutex::new(vec![("peer_1".into(), "peer_1".into(), false)]);

    let batch = PollBatch::from_wire(
        json!({
            "data": {
                "msgs": [wire_msg("1001", "peer_1", "peer_1", 1_700_000_000_000)],
                "more": 0
            }
        }),
        100,
    );
    let transport = FakeSyncTransport::new(vec![Ok(batch)], vec![]);
    *transport.resolved_names.lock().unwrap() = vec![("peer_1".into(), "Alice".into())];

    let outcome = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_test",
            known_threads: &known_threads,
            now_secs: 100,
        },
    )
    .await;

    match outcome {
        PollTickOutcome::Updated { threads, .. } => {
            assert_eq!(threads.len(), 1);
            assert_eq!(threads[0].name, "Alice");
            assert!(threads[0].unread.unread_ids.contains("1001")); // (INV-6)
        }
        _ => panic!("expected Updated outcome"),
    }

    let stored_msgs = store.messages_for("peer_1", 10).await.unwrap();
    assert_eq!(stored_msgs.len(), 1); // (INV-6)
    assert_eq!(stored_msgs[0].msg_id, "1001"); // (INV-6)

    let ms = MessageStore::open_with_keyring(
        &db_str,
        &alolite_common::keyring_store::MasterKeyStore::default(),
    )
    .unwrap();
    let ps = ms
        .load_poll_state()
        .unwrap()
        .expect("poll_state persisted atomically"); // (INV-6)
    assert_eq!(ps.last_action_id, "999"); // (INV-6)
    drop(ms);
    assert_eq!(
        known_threads.lock().unwrap().as_slice(),
        &[("peer_1".into(), "Alice".into(), false)]
    );
}

#[tokio::test]
async fn poll_tick_recovers_via_get_last_msgs_when_has_reset_is_true() {
    let (_dir, _db_str, store) = test_store("reset", "uin_reset");
    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let failures = AtomicU32::new(0);
    let paused = AtomicU64::new(0);
    let known_threads = StdMutex::new(Vec::new());

    let reset_batch = PollBatch::from_wire(
        json!({
            "data": {
                "resetLastActionId": "1",
                "more": 0
            }
        }),
        100,
    );
    let fallback_batch = LastMsgsBatch::new(json!({
        "data": [{
            "idTo": "peer_2",
            "message": wire_msg("2002", "peer_2", "peer_2", 1_700_000_001_000)
        }]
    }));
    let transport = FakeSyncTransport::new(vec![Ok(reset_batch)], vec![Ok(fallback_batch)]);

    let outcome = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_reset",
            known_threads: &known_threads,
            now_secs: 100,
        },
    )
    .await;

    assert_eq!(transport.last_msgs_calls.load(Ordering::Relaxed), 1);
    assert!(matches!(outcome, PollTickOutcome::Updated { ref threads, .. } if threads.len() == 1));
    assert_eq!(store.messages_for("peer_2", 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn poll_tick_backs_off_when_transient_errors_repeat() {
    let (_dir, _db_str, store) = test_store("backoff", "uin_err");
    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let failures = AtomicU32::new(0);
    let paused = AtomicU64::new(0);
    let known_threads = StdMutex::new(Vec::new());

    let transport = FakeSyncTransport::new(
        vec![
            Err(anyhow::anyhow!("HTTP 400")),
            Err(anyhow::anyhow!("HTTP 400")),
            Err(anyhow::anyhow!("HTTP 400")),
        ],
        vec![],
    );

    let o1 = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_err",
            known_threads: &known_threads,
            now_secs: 100,
        },
    )
    .await;
    assert!(matches!(
        o1,
        PollTickOutcome::TransientError {
            first_failure: true,
            ..
        }
    ));

    let o2 = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_err",
            known_threads: &known_threads,
            now_secs: 101,
        },
    )
    .await;
    assert!(matches!(
        o2,
        PollTickOutcome::TransientError {
            first_failure: false,
            ..
        }
    ));

    let o3 = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_err",
            known_threads: &known_threads,
            now_secs: 102,
        },
    )
    .await;
    assert!(matches!(
        o3,
        PollTickOutcome::TransientError {
            first_failure: false,
            ..
        }
    ));
    assert_eq!(paused.load(Ordering::Relaxed), 107);

    let o_paused = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_err",
            known_threads: &known_threads,
            now_secs: 105,
        },
    )
    .await;
    assert!(matches!(o_paused, PollTickOutcome::Paused));
}

#[tokio::test]
async fn poll_tick_resets_backoff_when_session_expires() {
    let (_dir, _db_str, store) = test_store("expired", "uin_exp");
    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let failures = AtomicU32::new(3);
    let paused = AtomicU64::new(50);
    let known_threads = StdMutex::new(Vec::new());

    let transport =
        FakeSyncTransport::new(vec![Err(SessionError::new(600, "expired").into())], vec![]);

    let o_exp = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_exp",
            known_threads: &known_threads,
            now_secs: 110,
        },
    )
    .await;
    assert!(matches!(o_exp, PollTickOutcome::SessionExpired));
    assert_eq!(failures.load(Ordering::Relaxed), 0);
    assert_eq!(paused.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn ws_ingest_hydrates_unreads_observes_inv6_resolves_names_and_updates_known_threads() {
    use alolite_protocol::registry::ws;
    use alolite_protocol::socket::{WsEvent, WsQueueState};

    let (_dir, _db_str, store) = test_store("ws_inv6", "uin_ws");
    store
        .persist_threads(vec![Thread {
            id: "peer_1".into(),
            name: "peer_1".into(),
            ..Default::default()
        }])
        .await;
    store.mark_thread_seen("peer_1", "1000").await;

    let known_threads = StdMutex::new(vec![("peer_1".into(), "peer_1".into(), false)]);
    let transport = FakeSyncTransport::new(vec![], vec![]);
    *transport.resolved_names.lock().unwrap() = vec![
        ("peer_1".into(), "Alice".into()),
        ("peer_2".into(), "Bob".into()),
    ];

    let mut ws_cursor = WsQueueState::default();
    ws_cursor.update_from_payload(510, 1, &json!({ "data": { "lastActionId": "88001" } }));
    let ev = WsEvent {
        cmd: ws::PUSH_MSG_1_1,
        sub_cmd: 0,
        version: 1,
        payload: json!({
            "data": {
                "msgs": [
                    wire_msg("1001", "peer_1", "peer_1", 1_700_000_002_000),
                    wire_msg("2001", "peer_2", "peer_2", 1_700_000_003_000)
                ]
            }
        }),
        ws_cursor_snapshot: Some(ws_cursor.clone()),
    };

    let epoch = store.current_epoch();
    let outcome = MessageSyncPipeline::ingest_ws_event(
        &transport,
        &store,
        &known_threads,
        "uin_ws",
        epoch,
        "",
        &ev,
        100,
    )
    .await;

    assert!(!outcome.stale_epoch);
    let t1 = outcome
        .threads
        .iter()
        .find(|t| t.id == "peer_1")
        .expect("peer_1 updated");
    assert_eq!(t1.name, "Alice");
    assert!(t1.unread.unread_ids.contains("1001")); // (INV-6)

    let t2 = outcome
        .threads
        .iter()
        .find(|t| t.id == "peer_2")
        .expect("peer_2 discovered");
    assert_eq!(t2.name, "Bob");

    let stored_p1 = store.messages_for("peer_1", 10).await.unwrap();
    assert_eq!(stored_p1.len(), 1); // (INV-6)
    assert_eq!(stored_p1[0].msg_id, "1001"); // (INV-6)
    assert_eq!(store.load_ws_queue_state_for("uin_ws").await, ws_cursor); // (INV-6)

    let kt = known_threads.lock().unwrap().clone();
    assert!(kt.contains(&("peer_1".into(), "Alice".into(), false)));
    assert!(kt.contains(&("peer_2".into(), "Bob".into(), false)));
}

#[tokio::test]
async fn refresh_threads_unifies_roster_poll_cloud_mute_unreads_and_known_threads() {
    use alolite_protocol::messaging::polling::CloudMessagesPage;
    use alolite_protocol::messaging::unread::MuteSnapshot;

    let (_dir, _db_str, store) = test_store("refresh", "uin_refresh");
    store
        .persist_threads(vec![Thread {
            id: "peer_1".into(),
            name: "peer_1".into(),
            ..Default::default()
        }])
        .await;
    store.mark_thread_seen("peer_1", "1000").await;

    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let known_threads = StdMutex::new(Vec::new());

    let reset_batch = PollBatch::from_wire(
        json!({
            "data": {
                "msgs": [wire_msg("1001", "peer_1", "peer_1", 1_700_000_005_000)],
                "resetLastActionId": "1",
                "more": 0
            }
        }),
        200,
    );
    let fallback_batch = LastMsgsBatch::new(json!({
        "data": [{
            "idTo": "g12345",
            "isGroup": 1,
            "message": wire_msg("3001", "member_1", "g12345", 1_700_000_006_000)
        }]
    }));
    let transport = FakeSyncTransport::new(vec![Ok(reset_batch)], vec![Ok(fallback_batch)]);
    *transport.friends_result.lock().unwrap() = Some(Ok(vec![Thread {
        id: "peer_1".into(),
        name: "Alice".into(),
        ..Default::default()
    }]));
    *transport.groups_result.lock().unwrap() = Some(Ok(vec![Thread {
        id: "g12345".into(),
        name: "Nhóm g12345".into(),
        is_group: true,
        ..Default::default()
    }]));
    *transport.cloud_results.lock().unwrap() = HashMap::from([
        (
            "send2me_1".to_string(),
            CloudMessagesPage::from_wire(json!({
                "data": {
                    "msgs": [wire_msg("4000", "uin_refresh", "send2me_1", 1_700_000_004_000)]
                }
            })),
        ),
        (
            "g12345".to_string(),
            CloudMessagesPage::from_wire(json!({
                "data": {
                    "msgs": [wire_msg("3000", "member_1", "g12345", 1_700_000_005_500)]
                }
            })),
        ),
    ]);
    *transport.mute_result.lock().unwrap() = Some(Ok(MuteSnapshot::from_wire(
        json!({
            "data": {
                "chatEntries": [],
                "groupChatEntries": [{ "id": "12345", "duration": -1 }]
            }
        }),
        200,
    )));
    *transport.resolved_names.lock().unwrap() = vec![("g12345".into(), "Core Team".into())];

    let outcome = MessageSyncPipeline::refresh_threads(
        &transport,
        SyncRefreshContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            known_threads: &known_threads,
            uin: "uin_refresh",
            send2me_id: "send2me_1",
            now_unix: 200,
            reload_poll_state_always: true,
        },
        |_| {},
    )
    .await;

    assert!(!outcome.stale_epoch);
    assert!(outcome.errors.is_empty());
    let p1 = outcome
        .threads
        .iter()
        .find(|t| t.id == "peer_1")
        .expect("peer_1 present");
    assert!(p1.unread.unread_ids.contains("1001")); // (INV-6)

    let grp = outcome
        .threads
        .iter()
        .find(|t| t.id == "g12345")
        .expect("group present");
    assert_eq!(grp.name, "Core Team");
    assert!(grp.unread.muted);
    assert!(grp.messages.iter().any(|m| m.id == "3000"));
    assert!(grp.messages.iter().any(|m| m.id == "3001"));

    let cloud = outcome
        .threads
        .iter()
        .find(|t| t.id == "send2me_1")
        .expect("send2me present");
    assert_eq!(cloud.messages.len(), 1);

    let kt = known_threads.lock().unwrap().clone();
    assert!(kt.contains(&("peer_1".into(), "Alice".into(), false)));
    assert!(kt.contains(&("g12345".into(), "Core Team".into(), true)));
    assert_eq!(
        store
            .load_poll_state_for("uin_refresh")
            .await
            .unwrap()
            .last_action_id,
        "999"
    ); // (INV-6)
}

#[tokio::test]
async fn poll_batch_and_ws_ingest_reject_stale_epoch_via_run_epoch_guarded() {
    let (_dir, _db_str, store) = test_store("epoch_guard", "uin_a");
    let stale_epoch = store.current_epoch();
    store.switch_account("uin_b");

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

    let valid_epoch = store.current_epoch();
    let ok_res = store
        .persist_poll_batch_for(
            "uin_b",
            valid_epoch,
            vec![Thread {
                id: "t2".into(),
                name: "Bob".into(),
                ..Default::default()
            }],
            PollState {
                last_action_id: "777".into(),
                ..Default::default()
            },
        )
        .await;
    assert!(ok_res.is_ok()); // (INV-3)
    assert_eq!(
        store
            .load_poll_state_for("uin_b")
            .await
            .unwrap()
            .last_action_id,
        "777"
    );

    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let failures = AtomicU32::new(0);
    let paused = AtomicU64::new(0);
    let known_threads = StdMutex::new(Vec::new());
    let store_hook = store.clone();
    let batch = PollBatch::from_wire(
        json!({
            "data": {
                "msgs": [wire_msg("3001", "peer_x", "peer_x", 1_700_000_009_000)],
                "more": 0
            }
        }),
        120,
    );
    let transport = FakeSyncTransport::new(vec![Ok(batch)], vec![]);
    *transport.on_poll.lock().unwrap() = Some(Box::new(move || {
        store_hook.switch_account("uin_c");
    }));

    let stale_outcome = MessageSyncPipeline::poll_tick(
        &transport,
        SyncPollContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            poll_failures: &failures,
            poll_paused_until: &paused,
            uin: "uin_b",
            known_threads: &known_threads,
            now_secs: 120,
        },
    )
    .await;
    assert!(matches!(stale_outcome, PollTickOutcome::StaleEpoch)); // (INV-3)
    assert!(known_threads.lock().unwrap().is_empty());

    // Stale-account WS ingest at an outdated epoch or mismatched UIN must drop silently.
    let stale_ws_epoch = store.current_epoch();
    store.switch_account("uin_d");
    let stale_ws_ev = WsEvent {
        cmd: alolite_protocol::registry::ws::PUSH_MSG_1_1,
        sub_cmd: 0,
        version: 1,
        payload: json!({
            "data": {
                "msgs": [wire_msg("4001", "peer_leak", "peer_leak", 1_700_000_010_000)]
            }
        }),
        ws_cursor_snapshot: None,
    };
    let ws_outcome = MessageSyncPipeline::ingest_ws_event(
        &transport,
        &store,
        &known_threads,
        "uin_c",
        stale_ws_epoch,
        "",
        &stale_ws_ev,
        130,
    )
    .await;
    assert!(ws_outcome.stale_epoch);
    assert!(ws_outcome.threads.is_empty());
    assert!(known_threads.lock().unwrap().is_empty());
    assert!(store
        .messages_for("peer_leak", 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn refresh_threads_syncs_server_pinned_and_clears_unpinned_threads() {
    let (_dir, _db, store) = test_store("pin_sync", "me");
    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let known = StdMutex::new(Vec::new());

    let mut prev_pinned = Thread {
        id: "u_old_pin".into(),
        name: "Was Pinned".into(),
        ..Default::default()
    };
    prev_pinned.presentation.pinned = true;
    let mut peer_new_pin = Thread {
        id: "u_new_pin".into(),
        name: "Now Pinned".into(),
        ..Default::default()
    };
    peer_new_pin.presentation.pinned = false;
    let grp_pin = Thread {
        id: "g555".into(),
        name: "Pinned Group".into(),
        is_group: true,
        ..Default::default()
    };
    store
        .persist_refresh_for(
            "me",
            store.current_epoch(),
            vec![prev_pinned, peer_new_pin, grp_pin],
            None,
        )
        .await
        .unwrap();

    let transport = FakeSyncTransport {
        friends_result: StdMutex::new(Some(Ok(vec![
            Thread {
                id: "u_old_pin".into(),
                name: "Was Pinned".into(),
                ..Default::default()
            },
            Thread {
                id: "u_new_pin".into(),
                name: "Now Pinned".into(),
                ..Default::default()
            },
        ]))),
        groups_result: StdMutex::new(Some(Ok(vec![Thread {
            id: "g555".into(),
            name: "Pinned Group".into(),
            is_group: true,
            ..Default::default()
        }]))),
        pinned_result: StdMutex::new(Some(Ok(vec![
            PinnedThreadRef {
                thread_id: "u_new_pin".into(),
                is_group: false,
            },
            PinnedThreadRef {
                thread_id: "555".into(),
                is_group: true,
            },
        ]))),
        ..FakeSyncTransport::new(Vec::new(), Vec::new())
    };

    let outcome = MessageSyncPipeline::refresh_threads(
        &transport,
        SyncRefreshContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            known_threads: &known,
            uin: "me",
            send2me_id: "",
            now_unix: 1_700_000_000,
            reload_poll_state_always: false,
        },
        |_| {},
    )
    .await;

    assert!(!outcome.stale_epoch);
    let by_id: HashMap<&str, bool> = outcome
        .threads
        .iter()
        .map(|t| (t.id.as_str(), t.presentation.pinned))
        .collect();
    assert_eq!(by_id.get("u_old_pin"), Some(&false));
    assert_eq!(by_id.get("u_new_pin"), Some(&true));
    assert_eq!(by_id.get("g555"), Some(&true));
    assert_eq!(outcome.pinned.as_ref().map(Vec::len), Some(2));

    let mut collision_threads = vec![
        Thread {
            id: "555".into(),
            name: "User 555".into(),
            is_group: false,
            ..Default::default()
        },
        Thread {
            id: "555".into(),
            name: "Group 555".into(),
            is_group: true,
            ..Default::default()
        },
    ];
    apply_pinned_refs_to_threads(
        &[PinnedThreadRef {
            thread_id: "555".into(),
            is_group: true,
        }],
        &mut collision_threads,
    );
    assert!(!collision_threads[0].presentation.pinned);
    assert!(collision_threads[1].presentation.pinned);
}

#[tokio::test]
async fn refresh_threads_applies_contact_aliases_to_threads_and_messages() {
    let (_dir, _db_str, store) = test_store("aliases", "uin_alias");
    let cursor_gate = Mutex::new(());
    let poll_state = Mutex::new(PollState::default());
    let known_threads = StdMutex::new(Vec::new());
    let transport = FakeSyncTransport::new(vec![], vec![]);
    *transport.friends_result.lock().unwrap() = Some(Ok(vec![Thread {
        id: "1001".into(),
        name: "Nguyen Van A".into(),
        ..Default::default()
    }]));
    *transport.aliases_result.lock().unwrap() = Some(Ok(HashMap::from([(
        "1001".to_string(),
        "Anh Minh".to_string(),
    )])));

    let outcome = MessageSyncPipeline::refresh_threads(
        &transport,
        SyncRefreshContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            known_threads: &known_threads,
            uin: "uin_alias",
            send2me_id: "",
            now_unix: 100,
            reload_poll_state_always: false,
        },
        |_| {},
    )
    .await;

    assert!(!outcome.stale_epoch);
    assert_eq!(
        outcome
            .aliases
            .as_ref()
            .and_then(|m| m.get("1001"))
            .map(String::as_str),
        Some("Anh Minh")
    );
    assert_eq!(outcome.threads[0].name, "Anh Minh");
}

#[tokio::test]
async fn ingest_ws_event_propagates_has_alias_sync_flag() {
    let (_dir, _db_str, store) = test_store("ws_alias", "uin_ws");
    let known_threads = StdMutex::new(Vec::new());
    let transport = FakeSyncTransport::new(vec![], vec![]);
    let ev = WsEvent {
        version: 1,
        cmd: 601,
        sub_cmd: 0,
        payload: json!({
            "data": {
                "alias": [{"act_type": "alias", "act": "{}"}]
            }
        }),
        ws_cursor_snapshot: None,
    };
    let outcome = MessageSyncPipeline::ingest_ws_event(
        &transport,
        &store,
        &known_threads,
        "uin_ws",
        store.current_epoch(),
        "",
        &ev,
        100,
    )
    .await;
    assert!(outcome.has_alias_sync);
    assert!(!outcome.stale_epoch);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "multi-phase sync pipeline concurrency and monotonicity integration test"
)]
async fn refresh_threads_releases_cursor_gate_before_slow_catchup_and_preserves_monotonic_poll_and_ws_threads(
) {
    use std::sync::Arc;
    use tokio::sync::Notify;

    struct StagedRefreshTransport {
        entered_last_msgs: Arc<Notify>,
        resume_last_msgs: Arc<Notify>,
        first_last_msgs: std::sync::atomic::AtomicBool,
    }

    impl SyncTransport for StagedRefreshTransport {
        async fn get_chat_from_polling(&self, ps: &mut PollState) -> anyhow::Result<PollBatch> {
            ps.last_action_id = "100".to_string();
            Ok(PollBatch::from_wire(json!({ "data": { "more": 0 } }), 100))
        }

        async fn get_last_msgs(&self, _thread_ids: &[String]) -> anyhow::Result<LastMsgsBatch> {
            if !self
                .first_last_msgs
                .swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                self.entered_last_msgs.notify_one();
                self.resume_last_msgs.notified().await;
            }
            Ok(LastMsgsBatch::new(json!({})))
        }

        async fn get_last_seen(
            &self,
            _group_ids: &[String],
            _user_ids: &[String],
        ) -> anyhow::Result<serde_json::Value> {
            Ok(json!({}))
        }

        async fn resolve_thread_names(&self, _threads: &mut [Thread]) {}

        async fn get_friends(&self) -> anyhow::Result<Vec<Thread>> {
            Ok(vec![Thread {
                id: "peer_refresh".into(),
                name: "Alice".into(),
                ..Default::default()
            }])
        }

        async fn get_groups(&self) -> anyhow::Result<Vec<Thread>> {
            Ok(Vec::new())
        }

        async fn get_cloud_messages(
            &self,
            _conv_id: &str,
            _global_msg_id: &str,
            _is_old: bool,
            _count: u32,
        ) -> anyhow::Result<CloudMessagesPage> {
            Ok(CloudMessagesPage::from_wire(json!({})))
        }

        async fn get_mute_snapshot(&self, now_unix: i64) -> anyhow::Result<MuteSnapshot> {
            Ok(MuteSnapshot::from_wire(json!({}), now_unix))
        }

        async fn get_pinned_refs(&self) -> anyhow::Result<Vec<PinnedThreadRef>> {
            Ok(Vec::new())
        }

        async fn get_contact_aliases(&self) -> anyhow::Result<HashMap<String, String>> {
            Ok(HashMap::new())
        }
    }

    let (_dir, _db_str, store) = test_store("narrow_gate", "uin_gate");
    let cursor_gate = Arc::new(Mutex::new(()));
    let poll_state = Arc::new(Mutex::new(PollState::default()));
    let known_threads = Arc::new(StdMutex::new(Vec::new()));
    let entered = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());

    let refresh_transport = Arc::new(StagedRefreshTransport {
        entered_last_msgs: Arc::clone(&entered),
        resume_last_msgs: Arc::clone(&resume),
        first_last_msgs: std::sync::atomic::AtomicBool::new(false),
    });

    let store_r = store.clone();
    let gate_r = Arc::clone(&cursor_gate);
    let ps_r = Arc::clone(&poll_state);
    let kt_r = Arc::clone(&known_threads);
    let transport_r = Arc::clone(&refresh_transport);
    let refresh_handle = tokio::spawn(async move {
        MessageSyncPipeline::refresh_threads(
            transport_r.as_ref(),
            SyncRefreshContext {
                store: &store_r,
                cursor_gate: &gate_r,
                poll_state: &ps_r,
                known_threads: &kt_r,
                uin: "uin_gate",
                send2me_id: "",
                now_unix: 1_700_000_000,
                reload_poll_state_always: false,
            },
            |_| {},
        )
        .await
    });

    // Wait until `refresh_threads` has finished `get_chat_from_polling` (cursor 100)
    // and entered slow `get_last_msgs` catch-up.
    entered.notified().await;

    // `cursor_gate` must already be released so a live `poll_tick` is NOT starved and can advance to 999.
    let failures = AtomicU32::new(0);
    let paused = AtomicU64::new(0);
    let live_poll_transport = FakeSyncTransport::new(
        vec![Ok(PollBatch::from_wire(
            json!({
                "data": {
                    "msgs": [wire_msg("5001", "peer_poll", "peer_poll", 1_700_000_001_000)],
                    "more": 0
                }
            }),
            100,
        ))],
        vec![],
    );
    let poll_outcome = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        MessageSyncPipeline::poll_tick(
            &live_poll_transport,
            SyncPollContext {
                store: &store,
                cursor_gate: &cursor_gate,
                poll_state: &poll_state,
                poll_failures: &failures,
                poll_paused_until: &paused,
                uin: "uin_gate",
                known_threads: &known_threads,
                now_secs: 100,
            },
        ),
    )
    .await
    .expect("poll_tick must not be starved while refresh_threads runs get_last_msgs");
    assert!(matches!(poll_outcome, PollTickOutcome::Updated { .. }));
    assert_eq!(poll_state.lock().await.last_action_id, "999"); // (INV-6)

    // Concurrently ingest a WS event adding a new thread while `refresh_threads` is still running.
    let ws_ev = WsEvent {
        cmd: alolite_protocol::registry::ws::PUSH_MSG_1_1,
        sub_cmd: 0,
        version: 1,
        payload: json!({
            "data": {
                "msgs": [wire_msg("5002", "peer_ws", "peer_ws", 1_700_000_002_000)]
            }
        }),
        ws_cursor_snapshot: None,
    };
    let ws_outcome = MessageSyncPipeline::ingest_ws_event(
        &live_poll_transport,
        &store,
        &known_threads,
        "uin_gate",
        store.current_epoch(),
        "",
        &ws_ev,
        101,
    )
    .await;
    assert!(!ws_outcome.stale_epoch);

    // Now let `refresh_threads` finish its slow catch-up and persist.
    resume.notify_one();
    let refresh_outcome = refresh_handle.await.unwrap();
    assert!(!refresh_outcome.stale_epoch);

    // Neither in-memory nor persisted `PollState` may regress from 999 back to 100 (INV-6).
    assert_eq!(poll_state.lock().await.last_action_id, "999"); // (INV-6)
    assert_eq!(
        store
            .load_poll_state_for("uin_gate")
            .await
            .unwrap()
            .last_action_id,
        "999"
    ); // (INV-6)

    // Monotonic `known_threads` merge must preserve both the refresh thread and concurrent WS/poll additions (INV-6).
    let kt = known_threads.lock().unwrap().clone();
    assert!(kt.iter().any(|(id, _, _)| id == "peer_refresh")); // (INV-6)
    assert!(kt.iter().any(|(id, _, _)| id == "peer_ws")); // (INV-6)
    assert!(kt.iter().any(|(id, _, _)| id == "peer_poll")); // (INV-6)
}

#[tokio::test]
async fn ingest_ws_event_live_reaction_612_updates_message_reactions_and_unread_reaction_for_1_1_peer(
) {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::new(
        alolite_common::AppPaths::new(dir.path()),
        Some(":memory:".into()),
        "my_uin",
    );
    let epoch = store.current_epoch();
    let seed_thread = Thread {
        id: "peer_42".into(),
        name: "An".into(),
        messages: vec![alolite_protocol::ChatMessage {
            id: "m_100".into(),
            client_message_id: "c_100".into(),
            sender: "Me".into(),
            text: "Hello".into(),
            ts: 1_700_000_100_000,
            is_outgoing: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    store
        .persist_ws_batch_for("my_uin", epoch, vec![seed_thread], None)
        .await
        .unwrap();

    let known_threads = StdMutex::new(vec![("peer_42".to_string(), "An".to_string(), false)]);
    let transport = FakeSyncTransport::new(Vec::new(), Vec::new());
    let ws_ev = WsEvent {
        cmd: alolite_protocol::registry::ws::CTRL_PUSH_REACT,
        sub_cmd: 0,
        version: 1,
        payload: serde_json::json!({
            "error_code": 0,
            "data": {
                "reacts": [{
                    "uidFrom": "peer_42",
                    "idTo": "my_uin",
                    "msgId": "9001",
                    "ts": "1700000200000",
                    "content": r#"{"rType":5,"rIcon":"/-heart","rMsg":[{"gMsgID":"m_100","cMsgID":"c_100"}]}"#
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };

    let outcome = MessageSyncPipeline::ingest_ws_event(
        &transport,
        &store,
        &known_threads,
        "my_uin",
        epoch,
        "",
        &ws_ev,
        1_700_000_200,
    )
    .await;

    assert!(!outcome.stale_epoch);
    assert_eq!(outcome.threads.len(), 1);
    let t = &outcome.threads[0];
    assert_eq!(t.id, "peer_42");
    let ur = t
        .unread
        .unread_reaction
        .as_ref()
        .expect("unread_reaction set");
    assert_eq!(ur.msg_id, "m_100");
    assert_eq!(ur.reaction_id, "9001");
    assert_eq!(ur.react_icon, "❤️");
    assert_eq!(t.messages.len(), 1);
    assert_eq!(t.messages[0].id, "m_100");
    assert_eq!(t.messages[0].reactions, vec!["❤️".to_string()]);
}

#[tokio::test]
async fn ingest_ws_event_clear_unreads_504_and_524_clears_unread_counts() {
    let (_dir, _db_str, store) = test_store("ws_clear_unreads", "my_uin");
    let epoch = store.current_epoch();
    let known_threads = StdMutex::new(vec![
        ("peer_1".to_string(), "Alice".to_string(), false),
        ("g900".to_string(), "Group 900".to_string(), true),
    ]);
    let transport = FakeSyncTransport::new(vec![], vec![]);

    let mut peer_unread = UnreadState::default();
    peer_unread.advance_seen("100");
    let mut peer = Thread {
        id: "peer_1".into(),
        name: "Alice".into(),
        messages: vec![alolite_protocol::messaging::ChatMessage {
            id: "101".into(),
            sender: "Alice".into(),
            sender_id: Some("peer_1".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    peer.unread = peer_unread;
    peer.unread.observe(&peer.messages);
    assert_eq!(peer.unread.count(), 1);

    let mut group_unread = UnreadState::default();
    group_unread.advance_seen("200");
    let mut group = Thread {
        id: "g900".into(),
        name: "Group 900".into(),
        is_group: true,
        messages: vec![alolite_protocol::messaging::ChatMessage {
            id: "201".into(),
            sender: "Bob".into(),
            sender_id: Some("peer_2".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    group.unread = group_unread;
    group.unread.observe(&group.messages);
    assert_eq!(group.unread.count(), 1);

    store
        .persist_refresh_for("my_uin", epoch, vec![peer, group], None)
        .await
        .unwrap();

    let ev_1_1 = WsEvent {
        cmd: alolite_protocol::registry::ws::CLEAR_UNREADS_1_1,
        sub_cmd: 0,
        version: 1,
        payload: json!({
            "data": {
                "clearUnreads": [
                    { "idTo": "peer_1", "lastMsgId": "101", "isGroup": 0 }
                ]
            }
        }),
        ws_cursor_snapshot: None,
    };
    assert!(ev_1_1.is_chat_ish());
    let outcome_1_1 = MessageSyncPipeline::ingest_ws_event(
        &transport,
        &store,
        &known_threads,
        "my_uin",
        epoch,
        "",
        &ev_1_1,
        1_700_000_300,
    )
    .await;
    let updated_peer = outcome_1_1
        .threads
        .iter()
        .find(|t| t.id == "peer_1")
        .unwrap();
    assert_eq!(updated_peer.unread.count(), 0); // (INV-6)

    let ev_group = WsEvent {
        cmd: alolite_protocol::registry::ws::CLEAR_UNREADS_GROUP,
        sub_cmd: 0,
        version: 1,
        payload: json!({
            "data": {
                "clearUnreads": [
                    { "idTo": "900", "lastMsgId": "201", "isGroup": 1 }
                ]
            }
        }),
        ws_cursor_snapshot: None,
    };
    assert!(ev_group.is_chat_ish());
    let outcome_group = MessageSyncPipeline::ingest_ws_event(
        &transport,
        &store,
        &known_threads,
        "my_uin",
        epoch,
        "",
        &ev_group,
        1_700_000_301,
    )
    .await;
    let updated_group = outcome_group
        .threads
        .iter()
        .find(|t| t.id == "g900")
        .unwrap();
    assert_eq!(updated_group.unread.count(), 0); // (INV-6)
}

#[tokio::test]
async fn refresh_threads_syncs_read_points_via_get_last_seen_for_unread_threads() {
    let (_dir, _db_str, store) = test_store("refresh_last_seen", "my_uin");
    let epoch = store.current_epoch();
    let known_threads = StdMutex::new(Vec::new());
    let poll_state = Mutex::new(PollState::default());
    let cursor_gate = Mutex::new(());

    let mut peer_unread = UnreadState::default();
    peer_unread.advance_seen("100");
    let mut peer = Thread {
        id: "peer_1".into(),
        name: "Alice".into(),
        messages: vec![alolite_protocol::messaging::ChatMessage {
            id: "101".into(),
            sender: "Alice".into(),
            sender_id: Some("peer_1".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    peer.unread = peer_unread;
    peer.unread.observe(&peer.messages);
    assert_eq!(peer.unread.count(), 1);

    let mut group_unread = UnreadState::default();
    group_unread.advance_seen("200");
    let mut group = Thread {
        id: "g900".into(),
        name: "Group 900".into(),
        is_group: true,
        messages: vec![alolite_protocol::messaging::ChatMessage {
            id: "201".into(),
            sender: "Bob".into(),
            sender_id: Some("peer_2".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    group.unread = group_unread;
    group.unread.observe(&group.messages);
    assert_eq!(group.unread.count(), 1);

    store
        .persist_refresh_for("my_uin", epoch, vec![peer, group], None)
        .await
        .unwrap();

    let transport = FakeSyncTransport::new(vec![], vec![]);
    transport
        .last_seen_results
        .lock()
        .unwrap()
        .push_back(Ok(json!({
            "error_code": 0,
            "data": serde_json::to_string(&json!({
                "clearUnreadInfo": [
                    { "idTo": "peer_1", "lastMsgId": "101", "isGroup": 0 },
                    { "idTo": "900", "lastMsgId": "201", "isGroup": 1 }
                ]
            })).unwrap()
        })));

    let outcome = MessageSyncPipeline::refresh_threads(
        &transport,
        SyncRefreshContext {
            store: &store,
            cursor_gate: &cursor_gate,
            poll_state: &poll_state,
            known_threads: &known_threads,
            uin: "my_uin",
            send2me_id: "",
            now_unix: 1_700_000_400,
            reload_poll_state_always: false,
        },
        |_| {},
    )
    .await;

    assert_eq!(transport.last_seen_calls.load(Ordering::Relaxed), 1);
    let refreshed_peer = outcome.threads.iter().find(|t| t.id == "peer_1").unwrap();
    let refreshed_group = outcome.threads.iter().find(|t| t.id == "g900").unwrap();
    assert_eq!(refreshed_peer.unread.count(), 0); // (INV-6)
    assert_eq!(refreshed_group.unread.count(), 0); // (INV-6)
}
