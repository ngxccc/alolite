//! Deep message synchronization pipeline behind [`SyncTransport`] and [`StoreHandle`].
//!
//! Consolidates long-poll draining, `has_reset` preview recovery, transient-error backoff,
//! `UnreadState` observation, and atomic `INV-6` persistence so polling orchestration is
//! directly testable without live Zalo servers.

use std::future::Future;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use tokio::sync::Mutex;

use super::store_handle::StoreHandle;
use crate::protocol::messaging::polling::{
    get_chat_from_polling, get_last_msgs, PollBatch, PollState,
};
use crate::protocol::messaging::unread::MuteControlEvent;
use crate::protocol::messaging::Thread;
use crate::protocol::session::{Session, SessionStatus};
use crate::protocol::social::groups::resolve_thread_names;
use crate::protocol::sync::MobileSyncControlEvent;
use crate::protocol::LastMsgsBatch;

/// Transport seam for fetching poll batches, preview fallbacks, and thread names.
pub(super) trait SyncTransport: Send + Sync {
    fn get_chat_from_polling(
        &self,
        ps: &mut PollState,
    ) -> impl Future<Output = anyhow::Result<PollBatch>> + Send;

    fn get_last_msgs(
        &self,
        thread_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<LastMsgsBatch>> + Send;

    fn resolve_thread_names(&self, threads: &mut [Thread]) -> impl Future<Output = ()> + Send;
}

/// Production [`SyncTransport`] backed by a [`Session`] snapshot.
pub(super) struct SessionSyncTransport<'a>(pub(super) &'a Session);

impl SyncTransport for SessionSyncTransport<'_> {
    fn get_chat_from_polling(
        &self,
        ps: &mut PollState,
    ) -> impl Future<Output = anyhow::Result<PollBatch>> + Send {
        get_chat_from_polling(self.0, ps)
    }

    fn get_last_msgs(
        &self,
        thread_ids: &[String],
    ) -> impl Future<Output = anyhow::Result<LastMsgsBatch>> + Send {
        get_last_msgs(self.0, thread_ids)
    }

    fn resolve_thread_names(&self, threads: &mut [Thread]) -> impl Future<Output = ()> + Send {
        resolve_thread_names(self.0, threads)
    }
}

/// Outcome of a single [`MessageSyncPipeline::poll_tick`] execution.
pub(super) enum PollTickOutcome {
    Paused,
    SessionExpired,
    TransientError {
        message: String,
        first_failure: bool,
    },
    Updated {
        threads: Vec<Thread>,
        mute_events: Vec<MuteControlEvent>,
        sync_controls: Vec<MobileSyncControlEvent>,
    },
}

/// Stateless coordinator executing message sync steps over [`SyncTransport`] and [`StoreHandle`].
pub(super) struct MessageSyncPipeline;

impl MessageSyncPipeline {
    /// Execute one long-poll drain, `has_reset` recovery, `UnreadState` observation, and
    /// atomic `INV-6` persistence tick.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn poll_tick<T: SyncTransport>(
        transport: &T,
        store: &StoreHandle,
        poll_state: &Mutex<PollState>,
        poll_failures: &AtomicU32,
        poll_paused_until: &AtomicU64,
        uin: &str,
        known_threads: Vec<(String, String, bool)>,
        now_secs: u64,
    ) -> PollTickOutcome {
        if now_secs < poll_paused_until.load(Ordering::Relaxed) {
            return PollTickOutcome::Paused;
        }

        let epoch = store.current_epoch();
        let stored_unreads = store.load_thread_unreads_for(uin).await;

        let mut temp_threads: Vec<Thread> = known_threads
            .into_iter()
            .map(|(id, name, is_group)| {
                let unread = stored_unreads.get(&id).cloned().unwrap_or_default();
                Thread {
                    id,
                    name,
                    is_group,
                    unread,
                    ..Default::default()
                }
            })
            .collect();

        let mut poll_err: Option<anyhow::Error> = None;
        let mut saw_reset = false;
        let mut sync_controls = Vec::new();
        let mut mute_events = Vec::new();

        for _ in 0..3 {
            let mut ps_local = poll_state.lock().await.clone();
            let poll_res = transport.get_chat_from_polling(&mut ps_local).await;
            if poll_res.is_ok() {
                *poll_state.lock().await = ps_local;
            }
            match poll_res {
                Ok(batch) => {
                    batch.merge_into(&mut temp_threads);
                    batch.merge_read_points_into(&mut temp_threads);
                    if batch.has_reset {
                        saw_reset = true;
                        crate::logger::log_error(
                            "core::poll_once",
                            "getChatFromPolling returned has_reset; running preview sync",
                        );
                    }
                    sync_controls.extend(batch.sync_controls);
                    mute_events.extend(batch.mute_events);
                    if !batch.more && !batch.has_reset {
                        break;
                    }
                }
                Err(e) => {
                    poll_err = Some(e);
                    break;
                }
            }
        }

        if poll_err.is_none() && saw_reset {
            if let Ok(preview_batch) = transport.get_last_msgs(&[]).await {
                preview_batch.merge_into(&mut temp_threads);
            }
        }

        match poll_err {
            Some(e) => {
                if SessionStatus::from_error(&e) == SessionStatus::Expired {
                    poll_failures.store(0, Ordering::Relaxed);
                    poll_paused_until.store(0, Ordering::Relaxed);
                    PollTickOutcome::SessionExpired
                } else {
                    let failures = poll_failures.fetch_add(1, Ordering::Relaxed) + 1;
                    let msg = e.to_string();
                    crate::logger::log_error("core::poll_messages", &msg);
                    if failures >= 3 {
                        let backoff_secs = 5u64 << (failures.saturating_sub(3)).min(3);
                        let pause_until = now_secs + backoff_secs.min(60);
                        poll_paused_until.store(pause_until, Ordering::Relaxed);
                    }
                    PollTickOutcome::TransientError {
                        message: msg,
                        first_failure: failures == 1,
                    }
                }
            }
            None => {
                poll_failures.store(0, Ordering::Relaxed);
                poll_paused_until.store(0, Ordering::Relaxed);
                Self::observe_unreads(&mut temp_threads, uin);
                let ps_snap = poll_state.lock().await.clone();
                let _ = store
                    .persist_poll_batch_for(uin, epoch, temp_threads.clone(), ps_snap)
                    .await;
                if !temp_threads.is_empty() {
                    transport.resolve_thread_names(&mut temp_threads).await;
                }
                PollTickOutcome::Updated {
                    threads: temp_threads,
                    mute_events,
                    sync_controls,
                }
            }
        }
    }

    /// Filter to active/fresh threads and advance each thread's `Read point` (`INV-6`).
    pub(super) fn observe_unreads(threads: &mut Vec<Thread>, uin: &str) {
        threads.retain(|t| !t.messages.is_empty() || t.unread.fresh);
        for t in threads.iter_mut() {
            t.unread.observe_for_account(&t.messages, uin);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex as StdMutex;

    use serde_json::json;

    use super::*;
    use crate::protocol::session::SessionError;
    use crate::storage::MessageStore;

    struct FakeSyncTransport {
        poll_results: StdMutex<VecDeque<anyhow::Result<PollBatch>>>,
        last_msgs_results: StdMutex<VecDeque<anyhow::Result<LastMsgsBatch>>>,
        last_msgs_calls: AtomicU32,
        resolved_names: StdMutex<Vec<(String, String)>>,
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
                resolved_names: StdMutex::new(Vec::new()),
            }
        }
    }

    impl SyncTransport for FakeSyncTransport {
        async fn get_chat_from_polling(&self, ps: &mut PollState) -> anyhow::Result<PollBatch> {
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

        async fn resolve_thread_names(&self, threads: &mut [Thread]) {
            let map = self.resolved_names.lock().unwrap();
            for t in threads.iter_mut() {
                if let Some((_, name)) = map.iter().find(|(id, _)| id == &t.id) {
                    t.name = name.clone();
                }
            }
        }
    }

    fn temp_db(tag: &str) -> (String, std::path::PathBuf) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("alolite_sync_pipe_{tag}_{ts}.db"));
        (path.to_string_lossy().to_string(), path)
    }

    fn cleanup_db(path: &std::path::Path) {
        let s = path.to_string_lossy();
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{s}-wal"));
        let _ = std::fs::remove_file(format!("{s}-shm"));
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
        let (db_str, db_path) = temp_db("inv6");
        let store = StoreHandle::new(Some(db_str.clone()), "uin_test");
        store
            .persist_threads(vec![Thread {
                id: "peer_1".into(),
                name: "peer_1".into(),
                ..Default::default()
            }])
            .await;
        store.mark_thread_seen("peer_1", "1000").await;
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);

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
            &store,
            &poll_state,
            &failures,
            &paused,
            "uin_test",
            vec![("peer_1".into(), "peer_1".into(), false)],
            100,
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

        let ms = MessageStore::open(&db_str).unwrap();
        let ps = ms
            .load_poll_state()
            .unwrap()
            .expect("poll_state persisted atomically"); // (INV-6)
        assert_eq!(ps.last_action_id, "999"); // (INV-6)
        drop(ms);
        cleanup_db(&db_path);
    }

    #[tokio::test]
    async fn poll_tick_recovers_via_get_last_msgs_when_has_reset_is_true() {
        let (db_str, db_path) = temp_db("reset");
        let store = StoreHandle::new(Some(db_str), "uin_reset");
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);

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
            &store,
            &poll_state,
            &failures,
            &paused,
            "uin_reset",
            vec![],
            100,
        )
        .await;

        assert_eq!(transport.last_msgs_calls.load(Ordering::Relaxed), 1);
        assert!(
            matches!(outcome, PollTickOutcome::Updated { ref threads, .. } if threads.len() == 1)
        );
        assert_eq!(store.messages_for("peer_2", 10).await.unwrap().len(), 1);
        cleanup_db(&db_path);
    }

    #[tokio::test]
    async fn poll_tick_backs_off_when_transient_errors_repeat() {
        let (db_str, db_path) = temp_db("backoff");
        let store = StoreHandle::new(Some(db_str), "uin_err");
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(0);
        let paused = AtomicU64::new(0);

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
            &store,
            &poll_state,
            &failures,
            &paused,
            "uin_err",
            vec![],
            100,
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
            &store,
            &poll_state,
            &failures,
            &paused,
            "uin_err",
            vec![],
            101,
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
            &store,
            &poll_state,
            &failures,
            &paused,
            "uin_err",
            vec![],
            102,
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
            &store,
            &poll_state,
            &failures,
            &paused,
            "uin_err",
            vec![],
            105,
        )
        .await;
        assert!(matches!(o_paused, PollTickOutcome::Paused));
        cleanup_db(&db_path);
    }

    #[tokio::test]
    async fn poll_tick_resets_backoff_when_session_expires() {
        let (db_str, db_path) = temp_db("expired");
        let store = StoreHandle::new(Some(db_str), "uin_exp");
        let poll_state = Mutex::new(PollState::default());
        let failures = AtomicU32::new(3);
        let paused = AtomicU64::new(50);

        let transport =
            FakeSyncTransport::new(vec![Err(SessionError::new(600, "expired").into())], vec![]);

        let o_exp = MessageSyncPipeline::poll_tick(
            &transport,
            &store,
            &poll_state,
            &failures,
            &paused,
            "uin_exp",
            vec![],
            110,
        )
        .await;
        assert!(matches!(o_exp, PollTickOutcome::SessionExpired));
        assert_eq!(failures.load(Ordering::Relaxed), 0);
        assert_eq!(paused.load(Ordering::Relaxed), 0);
        cleanup_db(&db_path);
    }
}
