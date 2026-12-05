use std::sync::Arc;

use anyhow::Result;

use super::mutations::ThreadMutationTransport;
use super::*;
use crate::protocol::messaging::threads::{
    DeleteConversationAnchor, HiddenChatSnapshot, PinnedThreadRef,
};
use crate::protocol::messaging::unread::MuteSnapshot;
use crate::protocol::session::LoginInfo;
use crate::protocol::wire::ActionAck;

#[test]
fn apply_synced_profile_updates_and_preserves_login_avatar() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(LoginInfo {
        uin: "100".into(),
        display_name: "Old Name".into(),
        avatar: String::new(),
        zpw_enk: String::new(),
        zpw_sek: String::new(),
        send2me_id: String::new(),
    });

    let updated = apply_synced_profile(
        &mut s,
        "100",
        "New Name",
        Some("https://s160-26-ava-talk.zadn.vn/sample.jpg"),
    );
    assert_eq!(
        updated.as_deref(),
        Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
    );
    assert_eq!(
        s.login.as_ref().map(|l| l.avatar.as_str()),
        Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
    );
    assert_eq!(
        s.login.as_ref().map(|l| l.display_name.as_str()),
        Some("New Name")
    );

    let preserved = apply_synced_profile(&mut s, "100", "", None);
    assert_eq!(
        preserved.as_deref(),
        Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
    );
    assert_eq!(
        s.login.as_ref().map(|l| l.avatar.as_str()),
        Some("https://s160-26-ava-talk.zadn.vn/sample.jpg")
    );
}

struct StubThreadTransport {
    pin_err: Option<&'static str>,
    mute_ack: ActionAck,
    hide_ack: ActionAck,
    delete_ack: ActionAck,
    delete_err: Option<&'static str>,
    mute_snapshot: std::collections::HashMap<String, i64>,
    hidden_pin_ack: ActionAck,
    reset_pin_ack: ActionAck,
    on_before_return: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for StubThreadTransport {
    fn default() -> Self {
        Self {
            pin_err: None,
            mute_ack: ActionAck::ok(),
            hide_ack: ActionAck::ok(),
            delete_ack: ActionAck::ok(),
            delete_err: None,
            mute_snapshot: std::collections::HashMap::new(),
            hidden_pin_ack: ActionAck::ok(),
            reset_pin_ack: ActionAck::ok(),
            on_before_return: None,
        }
    }
}

impl ThreadMutationTransport for StubThreadTransport {
    async fn update_pinned(
        &self,
        _thread_id: &str,
        _is_group: bool,
        _pin: bool,
    ) -> Result<ActionAck> {
        if let Some(cb) = &self.on_before_return {
            cb();
        }
        if let Some(msg) = self.pin_err {
            anyhow::bail!("{msg}");
        }
        Ok(ActionAck::ok())
    }

    async fn set_muted(
        &self,
        _thread_id: &str,
        _is_group: bool,
        _duration_sec: i64,
        _mute: bool,
    ) -> Result<ActionAck> {
        if let Some(cb) = &self.on_before_return {
            cb();
        }
        Ok(self.mute_ack.clone())
    }

    async fn get_mute_snapshot(&self, _now_unix: i64) -> Result<MuteSnapshot> {
        let mut snap = MuteSnapshot::default();
        snap.mutes = self.mute_snapshot.clone();
        Ok(snap)
    }

    async fn set_hidden(
        &self,
        _thread_id: &str,
        _is_group: bool,
        _hide: bool,
    ) -> Result<ActionAck> {
        if let Some(cb) = &self.on_before_return {
            cb();
        }
        Ok(self.hide_ack.clone())
    }

    async fn delete_conversation(
        &self,
        _thread_id: &str,
        _is_group: bool,
        _anchor: &DeleteConversationAnchor,
    ) -> Result<ActionAck> {
        if let Some(msg) = self.delete_err {
            anyhow::bail!("{msg}");
        }
        Ok(self.delete_ack.clone())
    }

    async fn update_hidden_pin(&self, _pin_hash: &str) -> Result<ActionAck> {
        if let Some(cb) = &self.on_before_return {
            cb();
        }
        Ok(self.hidden_pin_ack.clone())
    }

    async fn reset_hidden_pin(&self) -> Result<ActionAck> {
        if let Some(cb) = &self.on_before_return {
            cb();
        }
        Ok(self.reset_pin_ack.clone())
    }

    async fn get_pinned_refs(&self) -> Result<Vec<PinnedThreadRef>> {
        Ok(Vec::new())
    }

    async fn get_hidden_conversations(&self) -> Result<HiddenChatSnapshot> {
        Ok(HiddenChatSnapshot::default())
    }
}

struct CollectSink(Arc<std::sync::Mutex<Vec<CoreEvent>>>);
impl crate::core::events::CoreEventSink for CollectSink {
    fn emit(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

#[tokio::test]
async fn pin_mute_hide_sync_app_settings_store_and_canonical_group_ids() {
    let dir = tempfile::tempdir().unwrap();
    let db_file = dir.path().join("pin-mute-hide.db");
    let db_path = db_file.to_string_lossy().into_owned();

    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let mut session = Session::new(
        crate::common::data_dir::AppPaths::new(dir.path()),
        false,
        false,
    )
    .unwrap();
    session.login = Some(LoginInfo {
        uin: "100".into(),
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
            id: "12345".into(),
            name: "Group A".into(),
            is_group: true,
            ..Default::default()
        }])
        .await;
    engine.set_known_threads(vec![("12345".into(), "Group A".into(), true)]);

    // Seed stale g-prefixed alias in AppSettings to verify canonical cleanup.
    let mut initial = engine.settings();
    initial.muted_threads.insert("g12345".into(), -1);
    engine.save_settings(initial);

    let transport = StubThreadTransport {
        mute_snapshot: [("g12345".to_string(), -1)].into_iter().collect(),
        ..Default::default()
    };

    engine
        .pin_thread_with(&transport, "g12345", true, true)
        .await
        .unwrap();
    assert_eq!(engine.settings().pinned_threads, vec!["12345".to_string()]);

    engine
        .mute_thread_with(&transport, "g12345", true, -1, true)
        .await
        .unwrap();
    assert_eq!(engine.settings().muted_threads.get("12345"), Some(&-1));
    assert!(!engine.settings().muted_threads.contains_key("g12345"));

    // Verify SQLite persisted mute state onto the matching "12345" thread row.
    let unreads = engine.store.load_thread_unreads_for("100").await;
    assert!(unreads.get("12345").is_some_and(|u| u.muted));

    // Unmute cleans up both canonical and alias keys and clears SQLite mute.
    let unmute_transport = StubThreadTransport::default();
    engine
        .mute_thread_with(&unmute_transport, "12345", true, 0, false)
        .await
        .unwrap();
    assert!(!engine.settings().muted_threads.contains_key("12345"));
    assert!(!engine.settings().muted_threads.contains_key("g12345"));
    let unreads_after = engine.store.load_thread_unreads_for("100").await;
    assert!(unreads_after.get("12345").is_some_and(|u| !u.muted));

    engine
        .hide_thread_with(&transport, "g12345", true, true)
        .await
        .unwrap();
    assert!(engine.settings().hidden_threads.contains("12345"));
    assert!(!engine.settings().hidden_threads.contains("g12345"));

    let captured = events.lock().unwrap();
    assert!(
        captured.iter().any(
            |e| matches!(e, CoreEvent::SettingsUpdated(s) if s.hidden_threads.contains("12345"))
        ),
        "expected CoreEvent::SettingsUpdated to be emitted"
    );
}

#[tokio::test]
async fn pin_mute_hide_failure_leaves_settings_and_store_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        crate::common::data_dir::AppPaths::new(dir.path()),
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

    let failing_transport = StubThreadTransport {
        pin_err: Some("network error"),
        mute_ack: ActionAck {
            error_code: Some(600),
            error_message: Some("Session expired".into()),
        },
        hide_ack: ActionAck {
            error_code: Some(500),
            error_message: Some("Server error".into()),
        },
        ..Default::default()
    };

    assert!(engine
        .pin_thread_with(&failing_transport, "t1", false, true)
        .await
        .is_err());
    assert!(engine
        .mute_thread_with(&failing_transport, "t1", false, -1, true)
        .await
        .is_err());
    assert!(engine
        .hide_thread_with(&failing_transport, "t1", false, true)
        .await
        .is_err());

    let settings = engine.settings();
    assert!(settings.pinned_threads.is_empty());
    assert!(settings.muted_threads.is_empty());
    assert!(settings.hidden_threads.is_empty());
    assert!(events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn sync_mute_snapshot_into_settings_prunes_unmuted_and_emits_only_on_change() {
    let dir = tempfile::tempdir().unwrap();
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        crate::common::data_dir::AppPaths::new(dir.path()),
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
    engine.set_known_threads(vec![("12345".into(), "Group A".into(), true)]);

    let mut initial = engine.settings();
    initial.muted_threads.insert("g12345".into(), -1);
    initial.muted_threads.insert("peer_stale".into(), -1);
    engine.save_settings(initial);
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, CoreEvent::SettingsUpdated(_)))
            .count(),
        1
    );
    events.lock().unwrap().clear();

    let remote = [("g12345".to_string(), -1)]
        .into_iter()
        .collect::<std::collections::HashMap<_, _>>();
    let normalized = engine.sync_mute_snapshot_into_settings(remote.clone());
    assert_eq!(normalized.get("12345"), Some(&-1));
    assert!(!normalized.contains_key("g12345"));

    let after_first = engine.settings();
    assert_eq!(after_first.muted_threads.get("12345"), Some(&-1));
    assert!(!after_first.muted_threads.contains_key("g12345"));
    assert!(
        !after_first.muted_threads.contains_key("peer_stale"),
        "expected remotely unmuted peer_stale to be pruned"
    );
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, CoreEvent::SettingsUpdated(_)))
            .count(),
        1
    );

    events.lock().unwrap().clear();
    let _ = engine.sync_mute_snapshot_into_settings(remote);
    assert!(
        events.lock().unwrap().is_empty(),
        "unchanged mute snapshot should not re-emit SettingsUpdated"
    );
}

#[tokio::test]
async fn delete_thread_with_removes_store_cache_settings_and_emits_event() {
    use std::sync::{Arc, Mutex as StdMutex};

    struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);
    impl crate::core::events::CoreEventSink for CollectSink {
        fn emit(&self, event: CoreEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let session = Session::new(paths.clone(), false, false).unwrap();
    let events = Arc::new(StdMutex::new(Vec::new()));
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .sink(Arc::new(CollectSink(Arc::clone(&events))))
        .build();
    engine.store.switch_account("uin_del");

    let seed = vec![
        Thread {
            id: "g77".into(),
            name: "Group 77".into(),
            is_group: true,
            messages: vec![crate::protocol::messaging::ChatMessage {
                id: "m1".into(),
                text: "hello".into(),
                ts: 1000,
                ..Default::default()
            }],
            ..Default::default()
        },
        Thread {
            id: "u88".into(),
            name: "Keep User".into(),
            ..Default::default()
        },
    ];
    engine
        .store
        .persist_refresh_for("uin_del", engine.store.current_epoch(), seed, None)
        .await
        .unwrap();
    engine.update_settings_with(|s| {
        s.pinned_threads.push("g77".into());
        s.hidden_threads.insert("g77".into());
    });

    let transport = StubThreadTransport::default();
    engine
        .delete_thread_with(&transport, "g77", true, "m1")
        .await
        .unwrap();

    assert!(engine.get_messages("g77", 10).await.unwrap().is_empty());
    let cached = engine.store.load_cached_threads().await;
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].id, "u88");
    let settings = engine.settings();
    assert!(!settings.pinned_threads.iter().any(|id| id == "g77"));
    assert!(!settings.hidden_threads.contains("g77"));

    let emitted = events.lock().unwrap();
    assert!(emitted.iter().any(|ev| matches!(
        ev,
        CoreEvent::ThreadDeleted { thread_id, aliases }
            if thread_id == "g77" && aliases.contains(&"g77".to_string())
    )));
}

#[tokio::test]
async fn delete_thread_with_propagates_error_and_preserves_local_data() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let session = Session::new(paths, false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("uin_err");

    let seed = vec![Thread {
        id: "55001".into(),
        name: "Keep On Failure".into(),
        messages: vec![crate::protocol::messaging::ChatMessage {
            id: "m1".into(),
            sender: "55001".into(),
            text: "hello".into(),
            ts: 1000,
            ..Default::default()
        }],
        ..Default::default()
    }];
    engine
        .store
        .persist_refresh_for("uin_err", engine.store.current_epoch(), seed, None)
        .await
        .unwrap();

    let transport = StubThreadTransport {
        delete_err: Some("server rejected delete"),
        ..Default::default()
    };
    let err = engine
        .delete_thread_with(&transport, "55001", false, "c1")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("server rejected delete"));

    let cached = engine.store.load_cached_threads().await;
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].id, "55001");
}

#[tokio::test]
async fn delete_thread_with_skips_remote_when_no_valid_server_anchor_exists() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let session = Session::new(paths, false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("uin_local_only");

    let seed = vec![Thread {
        id: "u66".into(),
        name: "Local Only".into(),
        messages: vec![crate::protocol::messaging::ChatMessage {
            id: "local_123".into(),
            sender: "uin_local_only".into(),
            text: "unsent".into(),
            ts: 1000,
            is_outgoing: true,
            ..Default::default()
        }],
        ..Default::default()
    }];
    engine
        .store
        .persist_refresh_for("uin_local_only", engine.store.current_epoch(), seed, None)
        .await
        .unwrap();

    let transport = StubThreadTransport {
        delete_err: Some("remote should not be called"),
        ..Default::default()
    };
    engine
        .delete_thread_with(&transport, "u66", false, "")
        .await
        .unwrap();

    assert!(engine.store.load_cached_threads().await.is_empty());
}

#[tokio::test]
async fn resolve_delete_anchor_ignores_non_numeric_sender_name_in_1on1() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let session = Session::new(paths, false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("100001");

    let seed = vec![Thread {
        id: "7849722722307246318".into(),
        name: "Peer".into(),
        messages: vec![crate::protocol::messaging::ChatMessage {
            id: "8558233949971".into(),
            client_message_id: "1796304718676".into(),
            sender: "Display Name".into(),
            text: "hi".into(),
            ts: 1_796_304_718_676,
            is_outgoing: false,
            ..Default::default()
        }],
        ..Default::default()
    }];
    engine
        .store
        .persist_refresh_for("100001", engine.store.current_epoch(), seed, None)
        .await
        .unwrap();

    let anchor = engine
        .resolve_delete_conversation_anchor("7849722722307246318", false, "100001", "")
        .await
        .expect("should resolve numeric peer UID");
    assert_eq!(anchor.owner_id, "7849722722307246318");
    assert_eq!(anchor.cli_msg_id, "1796304718676");
    assert_eq!(anchor.global_msg_id, "8558233949971");
}

#[tokio::test]
async fn ws_hidden_chat_controls_sync_add_remove_change_pin_and_reset() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let mut session = Session::new(paths, false, false).unwrap();
    session.login = Some(crate::protocol::session::LoginInfo {
        uin: "100001".into(),
        display_name: "Me".into(),
        zpw_enk: String::new(),
        zpw_sek: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn crate::core::events::CoreEventSink> =
        Arc::new(CollectSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session.clone())
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("100001");
    engine
        .known_threads
        .lock()
        .unwrap()
        .push(("20002".into(), "Dev Group".into(), true));

    // 1. Remote Web/Mobile hides 1:1 thread "10001" and group "20002" via WS 601
    let add_ev = crate::socket::WsEvent {
        version: 1,
        cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
        sub_cmd: 0,
        payload: serde_json::json!({
            "data": {
                "controls": [{
                    "content": {
                        "act_type": "hidden_chat",
                        "act": "add_remove",
                        "data": "{\"add_items\":[{\"thread_id\":\"10001\",\"is_group\":0},{\"thread_id\":\"20002\",\"is_group\":1}],\"del_items\":[]}"
                    }
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };
    engine.handle_ws_event(&session, add_ev).await;

    let settings = engine.settings();
    assert!(settings.hidden_threads.contains("10001"));
    assert!(settings.hidden_threads.contains("20002"));
    assert!(
        events.lock().unwrap().iter().any(|e| matches!(
            e,
            CoreEvent::SettingsUpdated(s)
                if s.hidden_threads.contains("10001") && s.hidden_threads.contains("20002")
        )),
        "WS hidden_chat add_remove must emit CoreEvent::SettingsUpdated"
    );

    // 2. Remote change_pin via WS 602
    let pin_ev = crate::socket::WsEvent {
        version: 1,
        cmd: crate::protocol::registry::ws::CTRL_ACTION,
        sub_cmd: 0,
        payload: serde_json::json!({
            "data": {
                "controls": [{
                    "content": {
                        "act_type": "hidden_chat",
                        "act": "change_pin",
                        "data": { "pin": "81dc9bdb52d04dc20036dbd8313ed055" }
                    }
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };
    engine.handle_ws_event(&session, pin_ev).await;
    assert!(engine.settings().hidden_chat_pin_configured);
    let pin_disk =
        std::fs::read_to_string(engine.paths().account_hidden_pin_file("100001")).unwrap();
    assert_eq!(pin_disk, "81dc9bdb52d04dc20036dbd8313ed055");

    // 3. Remote unhide of "10001" via WS 603
    let del_ev = crate::socket::WsEvent {
        version: 1,
        cmd: crate::protocol::registry::ws::CTRL_PULL_CTRL,
        sub_cmd: 0,
        payload: serde_json::json!({
            "data": {
                "controls": [{
                    "content": {
                        "act_type": "hidden_chat",
                        "act": "add_remove",
                        "data": {
                            "add_items": [],
                            "del_items": [{ "thread_id": "10001", "is_group": 0 }]
                        }
                    }
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };
    engine.handle_ws_event(&session, del_ev).await;
    assert!(!engine.settings().hidden_threads.contains("10001"));
    assert!(engine.settings().hidden_threads.contains("20002"));

    // 4. Remote reset clears PIN and all hidden threads
    let reset_ev = crate::socket::WsEvent {
        version: 1,
        cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
        sub_cmd: 0,
        payload: serde_json::json!({
            "data": {
                "controls": [{
                    "content": {
                        "act_type": "hidden_chat",
                        "act": "reset",
                        "data": ""
                    }
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };
    engine.handle_ws_event(&session, reset_ev).await;
    assert!(!engine.settings().hidden_chat_pin_configured);
    assert!(engine.settings().hidden_threads.is_empty());
    assert!(!engine.paths().account_hidden_pin_file("100001").exists());
}

#[tokio::test]
async fn apply_hidden_chat_snapshot_syncs_pin_canonical_ids_and_emits_settings_updated() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let session = Session::new(paths, false, false).unwrap();
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn crate::core::events::CoreEventSink> =
        Arc::new(CollectSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("100001");
    engine
        .known_threads
        .lock()
        .unwrap()
        .push(("g555".into(), "Team".into(), true));

    let epoch = engine.store.current_epoch();
    engine
        .apply_hidden_chat_snapshot(
            "100001",
            epoch,
            HiddenChatSnapshot {
                pin_hash: Some("d93591bdf7860e1e4ee2fca799911215".into()),
                threads: vec![
                    crate::protocol::messaging::threads::HiddenChatThreadRef {
                        thread_id: "555".into(),
                        is_group: true,
                    },
                    crate::protocol::messaging::threads::HiddenChatThreadRef {
                        thread_id: "900".into(),
                        is_group: false,
                    },
                ],
            },
        )
        .await;

    let settings = engine.settings();
    assert!(settings.hidden_chat_pin_configured);
    assert!(settings.hidden_threads.contains("g555"));
    assert!(settings.hidden_threads.contains("900"));
    assert!(
        events.lock().unwrap().iter().any(|e| matches!(
            e,
            CoreEvent::SettingsUpdated(s)
                if s.hidden_chat_pin_configured
                    && s.hidden_threads.contains("g555")
                    && s.hidden_threads.contains("900")
        )),
        "apply_hidden_chat_snapshot must emit CoreEvent::SettingsUpdated"
    );
}

#[tokio::test]
async fn apply_pinned_snapshot_syncs_pin_and_unpin_and_emits_settings_updated() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let session = Session::new(paths, false, false).unwrap();
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn crate::core::events::CoreEventSink> =
        Arc::new(CollectSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("100001");
    engine
        .known_threads
        .lock()
        .unwrap()
        .push(("g555".into(), "Team".into(), true));
    engine.update_settings_with(|s| {
        s.pinned_threads = vec!["old_pin".into()];
    });

    let epoch = engine.store.current_epoch();
    engine
        .apply_pinned_snapshot(
            "100001",
            epoch,
            vec![
                PinnedThreadRef {
                    thread_id: "555".into(),
                    is_group: true,
                },
                PinnedThreadRef {
                    thread_id: "900".into(),
                    is_group: false,
                },
            ],
        )
        .await;

    assert_eq!(engine.settings().pinned_threads, vec!["g555", "900"]);
    assert!(events.lock().unwrap().iter().any(|e| matches!(
        e,
        CoreEvent::SettingsUpdated(s) if s.pinned_threads == vec!["g555", "900"]
    )));

    engine.store.switch_account("200002");
    engine
        .apply_pinned_snapshot("100001", epoch, Vec::new())
        .await;
    assert_eq!(engine.settings().pinned_threads, vec!["g555", "900"]);

    let new_epoch = engine.store.current_epoch();
    engine
        .apply_pinned_snapshot("200002", new_epoch, Vec::new())
        .await;
    assert!(engine.settings().pinned_threads.is_empty());
}

#[tokio::test]
async fn ws_pinned_convers_controls_sync_pin_and_unpin() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let mut session = Session::new(paths, false, false).unwrap();
    session.login = Some(crate::protocol::session::LoginInfo {
        uin: "100001".into(),
        display_name: "Me".into(),
        zpw_enk: String::new(),
        zpw_sek: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn crate::core::events::CoreEventSink> =
        Arc::new(CollectSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session.clone())
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("100001");
    engine
        .known_threads
        .lock()
        .unwrap()
        .push(("20002".into(), "Dev Group".into(), true));

    let pin_ev = crate::socket::WsEvent {
        version: 1,
        cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
        sub_cmd: 0,
        payload: serde_json::json!({
            "data": {
                "controls": [{
                    "content": {
                        "act_type": "pinned_convers",
                        "act": "update",
                        "data": "{\"pinIds\":[\"u10001\",\"g20002\"],\"action\":1,\"ts\":1731215400000}"
                    }
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };
    engine.handle_ws_event(&session, pin_ev).await;
    assert_eq!(engine.settings().pinned_threads, vec!["10001", "20002"]);

    let unpin_ev = crate::socket::WsEvent {
        version: 1,
        cmd: crate::protocol::registry::ws::CTRL_PUSH_CTRL,
        sub_cmd: 0,
        payload: serde_json::json!({
            "data": {
                "controls": [{
                    "content": {
                        "act_type": "pinned_convers",
                        "act": "update",
                        "data": { "pinIds": ["u10001"], "action": 2, "ts": 1_731_215_401_000_i64 }
                    }
                }]
            }
        }),
        ws_cursor_snapshot: None,
    };
    engine.handle_ws_event(&session, unpin_ev).await;
    assert_eq!(engine.settings().pinned_threads, vec!["20002"]);
}

#[tokio::test]
async fn hidden_pin_is_isolated_per_account_and_migrates_legacy_only_when_single_account() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.login = Some(LoginInfo {
        uin: "111".into(),
        display_name: "Account A".into(),
        zpw_enk: "enk".into(),
        zpw_sek: "sek".into(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    let engine = CoreEngine::builder(session)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("111");

    // Single-account legacy global PIN migrates on read and unlinks legacy file.
    std::fs::write(
        paths.legacy_hidden_pin_file(),
        "81dc9bdb52d04dc20036dbd8313ed055",
    )
    .unwrap();
    engine.verify_hidden_chat_pin("1234").await.unwrap();
    assert!(paths.account_hidden_pin_file("111").exists());
    assert!(!paths.legacy_hidden_pin_file().exists());

    // Switching to Account B must not inherit Account A's PIN.
    engine.store.switch_account("222");
    let err = engine.verify_hidden_chat_pin("1234").await.unwrap_err();
    assert_eq!(err.code, crate::core::ipc::CoreErrorCode::InvalidInput);

    // Multi-account directory refuses to migrate a legacy global PIN to Account B.
    std::fs::create_dir_all(paths.accounts_dir()).unwrap();
    std::fs::write(
        paths.account_session_file("111"),
        r#"{"uin":"111","display_name":"Account A"}"#,
    )
    .unwrap();
    std::fs::write(
        paths.account_session_file("222"),
        r#"{"uin":"222","display_name":"Account B"}"#,
    )
    .unwrap();
    std::fs::write(
        paths.legacy_hidden_pin_file(),
        "81dc9bdb52d04dc20036dbd8313ed055",
    )
    .unwrap();
    assert!(engine.verify_hidden_chat_pin("1234").await.is_err());
    assert!(!paths.account_hidden_pin_file("222").exists());

    // Setting and resetting PIN on Account B scopes strictly to Account B.
    let transport = StubThreadTransport::default();
    engine
        .set_hidden_chat_pin_with(&transport, "5678")
        .await
        .unwrap();
    engine.verify_hidden_chat_pin("5678").await.unwrap();
    assert!(paths.account_hidden_pin_file("222").exists());
    assert!(paths.account_hidden_pin_file("111").exists());

    engine.reset_hidden_chat_pin_with(&transport).await.unwrap();
    assert!(!paths.account_hidden_pin_file("222").exists());
    assert!(paths.account_hidden_pin_file("111").exists());
}

#[tokio::test]
async fn mid_flight_account_switch_drops_stale_preference_mutations_inv6() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let mut session = Session::new(paths.clone(), false, false).unwrap();
    session.login = Some(LoginInfo {
        uin: "111".into(),
        display_name: "Account A".into(),
        zpw_enk: "enk".into(),
        zpw_sek: "sek".into(),
        send2me_id: String::new(),
        avatar: String::new(),
    });
    let events = Arc::new(std::sync::Mutex::new(Vec::<CoreEvent>::new()));
    let sink: Arc<dyn crate::core::events::CoreEventSink> =
        Arc::new(CollectSink(Arc::clone(&events)));
    let engine = CoreEngine::builder(session)
        .sink(sink)
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("111");
    let epoch_a = engine.store.current_epoch();

    let store_for_cb = engine.store.clone();
    let switching_transport = StubThreadTransport {
        on_before_return: Some(Arc::new(move || {
            store_for_cb.switch_account("222");
        })),
        ..Default::default()
    };

    // Pin mutation that finishes after account switch must not mutate settings or emit events (INV-6).
    engine
        .pin_thread_with(&switching_transport, "thread_a", false, true)
        .await
        .unwrap();
    assert!(engine.settings().pinned_threads.is_empty());

    // Hidden chat snapshot with stale epoch must not touch Account B's PIN or settings (INV-6).
    engine
        .apply_hidden_chat_snapshot(
            "111",
            epoch_a,
            HiddenChatSnapshot {
                pin_hash: Some("81dc9bdb52d04dc20036dbd8313ed055".into()),
                threads: vec![crate::protocol::messaging::threads::HiddenChatThreadRef {
                    thread_id: "thread_a".into(),
                    is_group: false,
                }],
            },
        )
        .await;
    assert!(engine.settings().hidden_threads.is_empty());
    assert!(!engine.settings().hidden_chat_pin_configured);
    assert!(!paths.account_hidden_pin_file("222").exists());

    // Mid-flight set_hidden_chat_pin must not write PIN into the new account (INV-6).
    let store_for_cb2 = engine.store.clone();
    let switching_pin_transport = StubThreadTransport {
        on_before_return: Some(Arc::new(move || {
            store_for_cb2.switch_account("333");
        })),
        ..Default::default()
    };
    engine
        .set_hidden_chat_pin_with(&switching_pin_transport, "9999")
        .await
        .unwrap();
    assert!(!paths.account_hidden_pin_file("333").exists());
    assert!(!engine.settings().hidden_chat_pin_configured);
}

#[tokio::test]
async fn initial_host_seed_projects_pinned_hidden_and_muted_threads() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let mut session = Session::new(paths, false, false).unwrap();
    session.set_zpw_sek("sek".to_string());
    session.secret_key = Some(vec![7u8; 32]);
    session.login = Some(LoginInfo {
        uin: "100".into(),
        display_name: "Tester".into(),
        zpw_enk: "enk".into(),
        zpw_sek: "sek".into(),
        send2me_id: "cloud_100".into(),
        avatar: String::new(),
    });
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine
        .store
        .persist_threads(vec![Thread {
            id: "555".into(),
            name: "Pinned Group".into(),
            is_group: true,
            ..Default::default()
        }])
        .await;
    engine.update_settings_with(|s| {
        s.pinned_threads = vec!["g555".into()];
        s.hidden_threads.insert("555".into());
        s.muted_threads.insert("555".into(), -1);
    });

    let (threads, _) = engine.initial_host_seed().await;
    let group = threads.iter().find(|t| t.id == "555").unwrap();
    assert!(group.presentation.pinned);
    assert!(group.presentation.hidden);
    assert!(group.presentation.muted);
}

#[tokio::test]
async fn resolve_delete_conversation_anchor_falls_back_past_invalid_latest_group_message() {
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::common::data_dir::AppPaths::new(dir.path());
    let session = Session::new(paths, false, false).unwrap();
    let engine = CoreEngine::builder(session)
        .sink(Arc::new(crate::NoopEventSink))
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    engine.store.switch_account("100001");

    let seed = vec![Thread {
        id: "g555001".into(),
        name: "Dev Group".into(),
        is_group: true,
        messages: vec![
            crate::protocol::ChatMessage {
                id: "8558233949970".into(),
                client_message_id: "1796304718670".into(),
                sender: "Alice".into(),
                sender_id: Some("800004".into()),
                text: "Valid earlier message".into(),
                ts: 1_796_304_718_670,
                is_outgoing: false,
                ..Default::default()
            },
            crate::protocol::ChatMessage {
                id: "8558233949971".into(),
                client_message_id: String::new(),
                sender: "System".into(),
                sender_id: None,
                text: "System event without numeric owner".into(),
                ts: 1_796_304_718_999,
                is_outgoing: false,
                ..Default::default()
            },
        ],
        ..Default::default()
    }];
    engine
        .store
        .persist_refresh_for("100001", engine.store.current_epoch(), seed, None)
        .await
        .unwrap();

    let anchor = engine
        .resolve_delete_conversation_anchor("g555001", true, "100001", "")
        .await
        .expect("should fall back to earlier valid group message");
    assert_eq!(anchor.owner_id, "800004");
    assert_eq!(anchor.cli_msg_id, "1796304718670");
    assert_eq!(anchor.global_msg_id, "8558233949970");
}
