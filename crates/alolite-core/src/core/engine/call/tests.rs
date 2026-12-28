use super::*;
use crate::core::events::CoreEventSink;
use alolite_call_media::engine::build_minimal_rtp;
use alolite_common::clock::now_ms;
use alolite_protocol::call::signaling::ExtendData;
use alolite_protocol::call::zrtp::{ControlBody, ZRTPPacket, ZrtpCmd};
use alolite_protocol::call::CallEvent;
use serde_json::json;
use tokio::net::UdpSocket;

struct CollectSink(Arc<StdMutex<Vec<CoreEvent>>>);

impl CoreEventSink for CollectSink {
    fn emit(&self, ev: CoreEvent) {
        self.0.lock().unwrap().push(ev);
    }
}

fn test_signal(cmd: u16, call_id: u32, caller_id: &str) -> CallSignalWireData {
    CallSignalWireData::from_value(&json!({
        "cmd": cmd,
        "callId": call_id,
        "sessId": format!("sess-{call_id}"),
        "callerId": caller_id,
        "calleeId": "self-1",
        "isVideo": 0,
        "extendData": "{\"srtpMode\":1,\"maxFT\":60}"
    }))
}

#[tokio::test]
async fn headless_engine_ignores_401_and_never_opens_audio_device() {
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 1001, "peer-1"))
        .await;

    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
    assert_eq!(engine.call_manager.audio_device_opened_count(), 0);
}

#[tokio::test]
async fn incoming_401_emits_call_state_changed_and_enforces_single_call_invariant() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 2001, "peer-1"))
        .await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);
    assert_eq!(engine.call_snapshot().call_id, Some(2001));

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 2001, "peer-1"))
        .await;
    assert_eq!(engine.call_snapshot().call_id, Some(2001));

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 2002, "peer-2"))
        .await;
    assert_eq!(engine.call_snapshot().call_id, Some(2001));
    assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);

    let captured = events.lock().unwrap();
    assert!(captured.iter().any(|ev| matches!(
        ev,
        CoreEvent::CallStateChanged {
            phase: CallPhase::IncomingRinging,
            call_id: Some(2001),
            is_incoming: true,
            ..
        }
    )));
}

#[tokio::test]
async fn ring_timeout_transitions_to_idle_and_emits_call_state_changed() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_millis(30))
        .media_watchdog_timeout(Duration::from_secs(15))
        .echo_probe_timeout(Duration::from_millis(50))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 3001, "peer-1"))
        .await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

    let captured = events.lock().unwrap();
    assert!(captured.iter().any(|ev| matches!(
        ev,
        CoreEvent::CallStateChanged {
            phase: CallPhase::Idle,
            end_reason: Some(r),
            ..
        } if r == "ring_timeout"
    )));
}

#[tokio::test]
async fn media_watchdog_timeout_tears_down_active_call_to_idle() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_millis(60))
        .echo_probe_timeout(Duration::from_millis(20))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 4001, "peer-1"))
        .await;
    engine.answer_call(true).await.unwrap();

    tokio::time::sleep(Duration::from_millis(320)).await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

    let captured = events.lock().unwrap();
    assert!(captured.iter().any(|ev| matches!(
        ev,
        CoreEvent::CallStateChanged {
            phase: CallPhase::Idle,
            end_reason: Some(r),
            ..
        } if r == "media_timeout"
    )));
}

#[tokio::test]
async fn call_manager_is_isolated_from_session_mutex_and_end_is_idempotent() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 5001, "peer-1"))
        .await;

    let _session_guard = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);
    drop(_session_guard);

    engine.end_call().await.unwrap();
    engine.end_call().await.unwrap();
    engine
        .handle_voip_signal(&s_snap, test_signal(409, 5001, "peer-1"))
        .await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
}

#[tokio::test]
async fn media_loop_responds_to_0x7f_p2p_bind_and_accepts_direct_audio() {
    let peer_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let peer_addr = peer_sock.local_addr().unwrap();

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_millis(500))
        .echo_probe_timeout(Duration::from_millis(20))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    let sig = CallSignalWireData::from_value(&json!({
        "cmd": 401,
        "callId": 6001,
        "sessId": "sess-6001",
        "callerId": "peer-1",
        "calleeId": "self-1",
        "isVideo": 0,
        "extendData": {
            "srtpMode": 1,
            "maxFT": 60,
            "extraInfo": { "p2pAddr": format!("{}|{}", peer_addr.ip(), peer_addr.port()) }
        }
    }));
    engine.handle_voip_signal(&s_snap, sig).await;
    engine.answer_call(true).await.unwrap();

    let mut buf = [0u8; 256];
    let (n, engine_addr) =
        tokio::time::timeout(Duration::from_secs(2), peer_sock.recv_from(&mut buf))
            .await
            .expect("timed out waiting for P2P.BIND")
            .unwrap();
    let pkt = ZRTPPacket::decode(&buf[..n]).unwrap();
    assert!(matches!(
        pkt,
        ZRTPPacket::P2p {
            call_id: 6001,
            kind: alolite_protocol::call::P2pKind::Bind,
            ..
        }
    ));

    let bind_peer = ZRTPPacket::p2p_bind_peer(
        0,
        6001,
        1,
        0,
        format!("{}|{}", engine_addr.ip(), engine_addr.port()),
    );
    peer_sock
        .send_to(&bind_peer.encode(), engine_addr)
        .await
        .unwrap();

    let (n2, _) = tokio::time::timeout(Duration::from_secs(2), peer_sock.recv_from(&mut buf))
        .await
        .expect("timed out waiting for P2P.BIND_ANSWER")
        .unwrap();
    let ans = ZRTPPacket::decode(&buf[..n2]).unwrap();
    assert!(matches!(
        ans,
        ZRTPPacket::P2p {
            call_id: 6001,
            kind: alolite_protocol::call::P2pKind::BindAnswer,
            ..
        }
    ));

    let rtp = build_minimal_rtp(1, 1, &[0xf8, 0xff, 0xfe]);
    let p2p_audio = ZRTPPacket::p2p_audio(0, 6001, rtp);
    peer_sock
        .send_to(&p2p_audio.encode(), engine_addr)
        .await
        .unwrap();

    engine.end_call().await.unwrap();
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
}

#[tokio::test]
async fn call_teardown_persists_message_kind_call_and_emits_event() {
    use alolite_protocol::messaging::{CallOutcome, MessageKind};
    use alolite_storage::MessageStore;

    let dir = std::env::temp_dir().join(format!("alolite_call_hist_{}", now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("history.db");
    let db_str = db_path.to_str().unwrap().to_string();

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(&db_str)
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_millis(60))
        .media_watchdog_timeout(Duration::from_millis(60))
        .echo_probe_timeout(Duration::from_millis(20))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 6001, "peer-hist-1"))
        .await;
    engine.answer_call(false).await.unwrap();
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 6002, "peer-hist-1"))
        .await;
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let recorded = events.lock().unwrap().iter().any(|ev| {
                matches!(
                    ev,
                    CoreEvent::CallHistoryRecorded { thread_id, msg }
                        if thread_id == "peer-hist-1" && msg.id == "call_6002"
                )
            });
            if engine.call_snapshot().phase == CallPhase::Idle && recorded {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("ring timeout should return to Idle and emit CallHistoryRecorded for call_6002");
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

    {
        let captured = events.lock().unwrap();
        assert!(captured.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallHistoryRecorded { thread_id, msg }
                if thread_id == "peer-hist-1"
                    && msg.id == "call_6001"
                    && msg.kind == MessageKind::Call
                    && msg.call_outcome == Some(CallOutcome::Rejected)
        )));
        assert!(captured.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallHistoryRecorded { thread_id, msg }
                if thread_id == "peer-hist-1"
                    && msg.id == "call_6002"
                    && msg.kind == MessageKind::Call
                    && msg.call_outcome == Some(CallOutcome::Missed)
        )));
    }

    let store = MessageStore::open_with_keyring(
        &db_str,
        &alolite_common::keyring_store::MasterKeyStore::default(),
    )
    .unwrap();
    let saved = store.messages_for("peer-hist-1", 10).unwrap();
    assert_eq!(saved.len(), 2);
    assert!(saved
        .iter()
        .any(|m| m.msg_id == "call_6001" && m.msg_type == "chat.call"));
    assert!(saved
        .iter()
        .any(|m| m.msg_id == "call_6002" && m.msg_type == "chat.call"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn set_call_muted_and_held_update_snapshot_and_emit_events() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build();

    {
        let mut g = engine.call_manager.state.lock().unwrap();
        let _ = g
            .session
            .apply(CallEvent::IncomingInvite {
                call_id: 6001,
                sess_id: "s-6001".to_string(),
                peer_id: "peer-6".to_string(),
                srtp_mode: 1,
            })
            .unwrap();
        let _ = g
            .session
            .apply(CallEvent::AcceptIncoming { call_id: 6001 })
            .unwrap();
        let _ = g
            .session
            .apply(CallEvent::MediaReady { call_id: 6001 })
            .unwrap();
    }

    engine.set_call_muted(true).await.unwrap();
    assert!(engine.call_snapshot().is_muted);

    engine.set_call_held(true).await.unwrap();
    assert!(engine.call_snapshot().is_held);

    engine.set_call_held(false).await.unwrap();
    assert!(!engine.call_snapshot().is_held);

    let evs = events.lock().unwrap();
    assert!(evs.iter().any(|ev| matches!(
        ev,
        CoreEvent::CallStateChanged {
            phase: CallPhase::Active,
            is_muted: true,
            ..
        }
    )));
    assert!(evs.iter().any(|ev| matches!(
        ev,
        CoreEvent::CallStateChanged {
            phase: CallPhase::Active,
            is_held: true,
            ..
        }
    )));
}

#[tokio::test]
async fn set_call_devices_stores_normalized_selection() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .persist_settings(false)
        .build();

    engine
        .set_call_devices(
            Some("alsa_input.usb".to_string()),
            Some("default".to_string()),
        )
        .await
        .unwrap();

    let (mic, spk) = engine.call_manager.selected_devices();
    assert_eq!(mic.as_deref(), Some("alsa_input.usb"));
    assert_eq!(spk, None);
}

#[tokio::test]
async fn outgoing_call_transitions_ringing_connecting_active_with_init_response_ok() {
    let relay_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = relay_sock.local_addr().unwrap();

    let relay_task = tokio::spawn(async move {
        let mut buf = [0u8; 512];
        for _ in 0..4 {
            if let Ok(Ok((n, from))) =
                tokio::time::timeout(Duration::from_secs(2), relay_sock.recv_from(&mut buf)).await
            {
                if let Ok(ZRTPPacket::Control { cmd, seq, uid, .. }) = ZRTPPacket::decode(&buf[..n])
                {
                    if cmd == ZrtpCmd::Echo as u16 {
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token: 0,
                            cmd,
                            sub_cmd: 0,
                            body: ControlBody::Raw(vec![0, 0, 0, 0]),
                        };
                        let _ = relay_sock.send_to(&reply.encode(), from).await;
                    } else if cmd == ZrtpCmd::InitCallCaller as u16 {
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token: 0x1234_5678,
                            cmd,
                            sub_cmd: 0,
                            body: ControlBody::Raw(vec![0, 0, 0, 0]),
                        };
                        let _ = relay_sock.send_to(&reply.encode(), from).await;
                        break;
                    }
                }
            }
        }
    });

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_secs(5))
        .echo_probe_timeout(Duration::from_millis(500))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    let start_effects = {
        let mut g = engine.call_manager.state.lock().unwrap();
        g.relay_servers = vec![RelayServerAddr {
            ip: relay_addr.ip().to_string(),
            port: relay_addr.port(),
            server_type: 0,
            rtcp_addr: None,
            rtp_ipv6: None,
            rtcp_ipv6: None,
        }];
        g.session
            .apply(CallEvent::StartOutgoing {
                call_id: 7001,
                sess_id: "sess-7001".to_string(),
                peer_id: "peer-out-1".to_string(),
                srtp_mode: 1,
            })
            .unwrap()
    };
    engine
        .call_manager
        .execute_call_effects(start_effects)
        .await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::OutgoingRinging);
    assert!(engine.call_snapshot().started_at_ms.is_none());

    let ans_sig = CallSignalWireData::from_value(&json!({
        "cmd": 402,
        "callId": 7001,
        "sessId": "sess-7001",
        "callerId": "self-1",
        "calleeId": "peer-out-1",
        "status": 0,
        "isVideo": 0
    }));
    engine.handle_voip_signal(&s_snap, ans_sig).await;

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if engine.call_snapshot().phase == CallPhase::Active {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("outgoing call should reach Active");

    let snap = engine.call_snapshot();
    assert_eq!(snap.phase, CallPhase::Active);
    assert!(snap.started_at_ms.is_some());

    engine.end_call().await.unwrap();
    let _ = relay_task.await;
}

#[tokio::test]
async fn outgoing_call_ends_when_init_response_fails() {
    let relay_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = relay_sock.local_addr().unwrap();

    let relay_task = tokio::spawn(async move {
        let mut buf = [0u8; 512];
        for _ in 0..4 {
            if let Ok(Ok((n, from))) =
                tokio::time::timeout(Duration::from_secs(2), relay_sock.recv_from(&mut buf)).await
            {
                if let Ok(ZRTPPacket::Control { cmd, seq, uid, .. }) = ZRTPPacket::decode(&buf[..n])
                {
                    if cmd == ZrtpCmd::Echo as u16 {
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token: 0,
                            cmd,
                            sub_cmd: 0,
                            body: ControlBody::Raw(vec![0, 0, 0, 0]),
                        };
                        let _ = relay_sock.send_to(&reply.encode(), from).await;
                    } else if cmd == ZrtpCmd::InitCallCaller as u16 {
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token: 0,
                            cmd,
                            sub_cmd: 0,
                            body: ControlBody::Raw(vec![1, 0, 0, 0]),
                        };
                        let _ = relay_sock.send_to(&reply.encode(), from).await;
                        break;
                    }
                }
            }
        }
    });

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_secs(5))
        .echo_probe_timeout(Duration::from_millis(200))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    let start_effects = {
        let mut g = engine.call_manager.state.lock().unwrap();
        g.relay_servers = vec![RelayServerAddr {
            ip: relay_addr.ip().to_string(),
            port: relay_addr.port(),
            server_type: 0,
            rtcp_addr: None,
            rtp_ipv6: None,
            rtcp_ipv6: None,
        }];
        g.session
            .apply(CallEvent::StartOutgoing {
                call_id: 7002,
                sess_id: "sess-7002".to_string(),
                peer_id: "peer-out-2".to_string(),
                srtp_mode: 1,
            })
            .unwrap()
    };
    engine
        .call_manager
        .execute_call_effects(start_effects)
        .await;

    let ans_sig = CallSignalWireData::from_value(&json!({
        "cmd": 402,
        "callId": 7002,
        "sessId": "sess-7002",
        "callerId": "self-1",
        "calleeId": "peer-out-2",
        "status": 0,
        "isVideo": 0
    }));
    engine.handle_voip_signal(&s_snap, ans_sig).await;

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if engine.call_snapshot().phase == CallPhase::Idle {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("call should transition to Idle when InitResponse fails");

    {
        let captured = events.lock().unwrap();
        assert!(!captured.iter().any(|ev| matches!(
            ev,
            CoreEvent::CallStateChanged {
                phase: CallPhase::Active,
                ..
            }
        )));
    }
    let _ = relay_task.await;
}

#[tokio::test]
async fn forged_srtp_increments_drop_counter_and_does_not_reset_watchdog() {
    let peer_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let peer_addr = peer_sock.local_addr().unwrap();

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_millis(120))
        .echo_probe_timeout(Duration::from_millis(50))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    let sig = CallSignalWireData::from_value(&json!({
        "cmd": 401,
        "callId": 7003,
        "sessId": "sess-7003",
        "callerId": "peer-7003",
        "calleeId": "self-1",
        "isVideo": 0,
        "srtpKey": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "extendData": {
            "srtpMode": 1,
            "maxFT": 60,
            "extraInfo": { "p2pAddr": format!("{}|{}", peer_addr.ip(), peer_addr.port()) }
        }
    }));
    engine.handle_voip_signal(&s_snap, sig).await;
    engine.answer_call(true).await.unwrap();

    let mut buf = [0u8; 256];
    let (_n, engine_addr) =
        tokio::time::timeout(Duration::from_secs(2), peer_sock.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();

    for i in 0..7u16 {
        let forged = ZRTPPacket::P2p {
            magic: 0x00,
            sender_role: 0,
            call_id: 7003,
            kind: alolite_protocol::call::P2pKind::Audio,
            body: alolite_protocol::call::zrtp::P2pBody::Media(vec![
                0x80, 111, 0, i as u8, 0, 0, 0, 0, 0, 0, 0, 1, 0xaa, 0xbb,
            ]),
        };
        let _ = peer_sock.send_to(&forged.encode(), engine_addr).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            if engine.call_snapshot().phase == CallPhase::Idle {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("watchdog must fire despite forged SRTP packets");

    assert!(engine.call_manager.srtp_drop_count() >= 1);
}

#[tokio::test]
async fn init_call_uses_32bit_media_uids_and_ignores_late_echo_replies() {
    let relay_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let relay_addr = relay_sock.local_addr().unwrap();
    let observed_uids = Arc::new(StdMutex::new(None::<(u32, u32)>));
    let observed_uids_clone = Arc::clone(&observed_uids);

    let relay_task = tokio::spawn(async move {
        let mut buf = [0u8; 512];
        for _ in 0..4 {
            if let Ok(Ok((n, from))) =
                tokio::time::timeout(Duration::from_secs(2), relay_sock.recv_from(&mut buf)).await
            {
                if let Ok(ZRTPPacket::Control {
                    cmd,
                    seq,
                    uid,
                    body,
                    ..
                }) = ZRTPPacket::decode(&buf[..n])
                {
                    if cmd == ZrtpCmd::Echo as u16 {
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token: 0,
                            cmd,
                            sub_cmd: 0,
                            body: ControlBody::Raw(vec![0xff, 0xff, 0xff, 0xff]),
                        };
                        let _ = relay_sock.send_to(&reply.encode(), from).await;
                        let _ = relay_sock.send_to(&reply.encode(), from).await;
                    } else if cmd == ZrtpCmd::InitCallCaller as u16 {
                        if let ControlBody::InitCall { peer_uid, .. } = body {
                            *observed_uids_clone.lock().unwrap() = Some((uid, peer_uid));
                        }
                        let mut resp_body = Vec::new();
                        resp_body.extend_from_slice(&0i32.to_le_bytes());
                        resp_body.extend_from_slice(&7010u32.to_le_bytes());
                        resp_body.extend_from_slice(&0xCAFE_BABEu32.to_le_bytes());
                        let pub_addr = b"203.0.113.9|49000";
                        resp_body.extend_from_slice(&(pub_addr.len() as u16).to_le_bytes());
                        resp_body.extend_from_slice(pub_addr);
                        let reply = ZRTPPacket::Control {
                            is_reply: true,
                            magic: 1,
                            field02: 0,
                            seq,
                            uid,
                            token: 0xCAFE_BABE,
                            cmd,
                            sub_cmd: 2,
                            body: ControlBody::Raw(resp_body),
                        };
                        let _ = relay_sock.send_to(&reply.encode(), from).await;
                        break;
                    }
                }
            }
        }
    });

    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_secs(5))
        .echo_probe_timeout(Duration::from_millis(500))
        .persist_settings(false)
        .build();
    let _s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    let start_effects = {
        let mut g = engine.call_manager.state.lock().unwrap();
        g.local_media_uid = Some(314_159_265);
        g.peer_media_uid = Some(271_828_182);
        g.relay_servers = vec![RelayServerAddr {
            ip: relay_addr.ip().to_string(),
            port: relay_addr.port(),
            server_type: 1,
            rtcp_addr: Some(format!("{}:{}", relay_addr.ip(), relay_addr.port())),
            rtp_ipv6: None,
            rtcp_ipv6: None,
        }];
        g.session
            .apply(CallEvent::StartOutgoing {
                call_id: 7010,
                sess_id: "0123456789abcdef0123456789ABCDxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
                    .to_string(),
                peer_id: "8491234567890123456".to_string(),
                srtp_mode: 1,
            })
            .unwrap()
    };
    engine
        .call_manager
        .execute_call_effects(start_effects)
        .await;

    let _ = relay_task.await;
    tokio::time::sleep(Duration::from_millis(40)).await;

    assert_eq!(
        *observed_uids.lock().unwrap(),
        Some((314_159_265, 271_828_182))
    );
    {
        let g = engine.call_manager.state.lock().unwrap();
        assert_eq!(g.public_p2p_addr.as_deref(), Some("203.0.113.9|49000"));
        assert!(g.selected_relay.is_some());
    }
    engine.end_call().await.unwrap();
}

#[tokio::test]
async fn incoming_401_then_402_answer_closes_silently_and_suppresses_late_401_replay() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_secs(5))
        .echo_probe_timeout(Duration::from_millis(500))
        .persist_settings(false)
        .build();
    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 8001, "peer-multi-1"))
        .await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::IncomingRinging);

    engine
        .handle_voip_signal(&s_snap, test_signal(402, 8001, "peer-multi-1"))
        .await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);

    {
        let ev_guard = events.lock().unwrap();
        assert!(!ev_guard
            .iter()
            .any(|e| matches!(e, CoreEvent::CallHistoryRecorded { .. })));
        assert!(ev_guard.iter().any(|e| matches!(
            e,
            CoreEvent::CallStateChanged {
                phase: CallPhase::Idle,
                end_reason: Some(reason),
                ..
            } if reason == "handled_elsewhere"
        )));
    }

    engine
        .handle_voip_signal(&s_snap, test_signal(401, 8001, "peer-multi-1"))
        .await;
    assert_eq!(engine.call_snapshot().phase, CallPhase::Idle);
}

#[tokio::test]
async fn conf_mute_audio_updates_peer_muted_and_settings_sync_devices() {
    let events = Arc::new(StdMutex::new(Vec::new()));
    let sink = Arc::new(CollectSink(Arc::clone(&events)));
    let session = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = CoreEngine::builder(session)
        .db_path(":memory:")
        .sink(sink)
        .call_audio_mode(CallAudioMode::Null)
        .ring_timeout(Duration::from_secs(60))
        .media_watchdog_timeout(Duration::from_secs(5))
        .echo_probe_timeout(Duration::from_millis(500))
        .persist_settings(false)
        .build();
    let settings = crate::core::settings::AppSettings {
        selected_mic_device: "mic-1".to_string(),
        selected_speaker_device: "spk-2".to_string(),
        auto_mic_agc: false,
        mic_gain_percent: 75,
        ..Default::default()
    };
    engine.apply_call_audio_settings(&settings);
    assert_eq!(
        engine.call_manager.selected_devices(),
        (Some("mic-1".to_string()), Some("spk-2".to_string()))
    );
    assert!(!engine
        .call_manager
        .levels
        .auto_mic_agc
        .load(Ordering::Relaxed));
    assert_eq!(
        engine
            .call_manager
            .levels
            .mic_volume_pct
            .load(Ordering::Relaxed),
        75
    );

    let s_snap = engine
        .session_arc()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    engine
        .handle_voip_signal(&s_snap, test_signal(401, 8100, "peer-mute-1"))
        .await;
    let conf_mute = CallSignalWireData::from_value(&serde_json::json!({
        "cmd": 604,
        "act": "mute_audio",
        "callId": 8100,
        "params": { "type": 1 }
    }));
    engine.handle_voip_signal(&s_snap, conf_mute).await;
    assert!(engine.call_snapshot().peer_muted);

    let conf_unmute = CallSignalWireData::from_value(&serde_json::json!({
        "cmd": 604,
        "act": "mute_audio",
        "callId": 8100,
        "params": { "type": 0 }
    }));
    engine.handle_voip_signal(&s_snap, conf_unmute).await;
    assert!(!engine.call_snapshot().peer_muted);
}

#[derive(Default)]
struct FakeCallSignalingTransport {
    requested: StdMutex<Vec<String>>,
    sent: StdMutex<Vec<CallSignalCode>>,
    log_end_calls: StdMutex<Vec<(u32, u64)>>,
}

impl CallSignalingTransport for FakeCallSignalingTransport {
    fn local_uid_u32(&self) -> BoxFuture<'_, u32> {
        Box::pin(async { 1001 })
    }

    fn request_call<'a>(&'a self, peer_id: &'a str) -> BoxFuture<'a, Result<CallSignalWireData>> {
        let pid = peer_id.to_string();
        self.requested.lock().unwrap().push(pid.clone());
        Box::pin(async move {
            Ok(CallSignalWireData::from_value(&serde_json::json!({
                "cmd": 401,
                "callId": 9200,
                "sessId": "sess-9200",
                "calleeId": pid,
                "extendData": { "srtpMode": 0 }
            })))
        })
    }

    fn send_signal<'a>(
        &'a self,
        sig: CallSignalCode,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
        _is_muted: bool,
        _is_camera_enabled: bool,
        _is_ending: bool,
        _ext: ExtendData,
    ) -> BoxFuture<'a, Result<()>> {
        self.sent.lock().unwrap().push(sig);
        Box::pin(async { Ok(()) })
    }

    fn reject_busy<'a>(
        &'a self,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn log_end_call<'a>(
        &'a self,
        _peer_id: &'a str,
        call_id: u32,
        _sess_id: &'a str,
        duration_secs: u64,
    ) -> BoxFuture<'a, Result<()>> {
        self.log_end_calls
            .lock()
            .unwrap()
            .push((call_id, duration_secs));
        Box::pin(async { Ok(()) })
    }

    fn ack_hold<'a>(
        &'a self,
        _hold: bool,
        _peer_id: &'a str,
        _call_id: u32,
        _sess_id: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

struct RecordingCallSink(StdMutex<Vec<CoreEvent>>);

impl CoreEventSink for RecordingCallSink {
    fn emit(&self, ev: CoreEvent) {
        self.0.lock().unwrap().push(ev);
    }
    fn is_headless(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn call_manager_outbound_lifecycle_drives_signaling_and_teardown() {
    let signaling = Arc::new(FakeCallSignalingTransport::default());
    let sink = Arc::new(RecordingCallSink(StdMutex::new(Vec::new())));
    let mgr = Arc::new(CallManager::with_wiring(
        Duration::from_secs(5),
        Duration::from_secs(5),
        Duration::from_millis(50),
        CallAudioMode::Null,
        Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
        None,
        Arc::clone(&sink) as Arc<dyn CoreEventSink>,
    ));

    mgr.start_call("peer-9200".into(), Some("Peer".into()), None)
        .await
        .unwrap();
    assert_eq!(mgr.snapshot().phase, CallPhase::OutgoingRinging);

    mgr.handle_signal_with_peer(
        CallSignalWireData::from_value(&serde_json::json!({
            "cmd": 402,
            "callId": 9200,
            "status": 0
        })),
        None,
    )
    .await;
    assert_eq!(mgr.snapshot().phase, CallPhase::Connecting);

    let ready_effs = {
        let mut g = mgr.state.lock().unwrap();
        g.session
            .apply(CallEvent::MediaReady { call_id: 9200 })
            .unwrap()
    };
    mgr.execute_call_effects(ready_effs).await;
    assert_eq!(mgr.snapshot().phase, CallPhase::Active);

    mgr.set_muted(true).await.unwrap();
    mgr.set_held(true).await.unwrap();
    mgr.end_call().await.unwrap();
    assert_eq!(mgr.snapshot().phase, CallPhase::Idle);

    assert_eq!(
        signaling.requested.lock().unwrap().as_slice(),
        ["peer-9200"]
    );
    let sent = signaling.sent.lock().unwrap().clone();
    assert!(sent.contains(&CallSignalCode::AnswerAck));
    assert!(sent.contains(&CallSignalCode::Conf));
    assert!(sent.contains(&CallSignalCode::HoldReq));
    assert!(sent.contains(&CallSignalCode::EndCall));
    assert_eq!(signaling.log_end_calls.lock().unwrap().len(), 1);
    assert!(sink
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|ev| matches!(ev, CoreEvent::CallHistoryRecorded { .. })));
}

#[tokio::test]
async fn voice_call_capability_guard_allows_null_mode_and_gates_system_mode() {
    let signaling = Arc::new(FakeCallSignalingTransport::default());
    let sink = Arc::new(RecordingCallSink(StdMutex::new(Vec::new())));

    let null_mgr = Arc::new(CallManager::with_wiring(
        Duration::from_secs(5),
        Duration::from_secs(5),
        Duration::from_millis(50),
        CallAudioMode::Null,
        Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
        None,
        Arc::clone(&sink) as Arc<dyn CoreEventSink>,
    ));
    assert!(null_mgr.ensure_voice_call_supported().is_ok());
    assert!(null_mgr.start_mic_test(None, true, 100).is_ok());

    let sys_mgr = Arc::new(CallManager::with_wiring(
        Duration::from_secs(5),
        Duration::from_secs(5),
        Duration::from_millis(50),
        CallAudioMode::System,
        Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
        None,
        Arc::clone(&sink) as Arc<dyn CoreEventSink>,
    ));
    let supported = alolite_call_media::is_voice_call_supported();
    assert_eq!(sys_mgr.ensure_voice_call_supported().is_ok(), supported);
    if !supported {
        assert!(sys_mgr
            .start_call("peer-gated".into(), None, None)
            .await
            .is_err());
        assert!(sys_mgr.start_mic_test(None, true, 100).is_err());
        // Rejecting an incoming call remains allowed even without native audio.
        assert!(sys_mgr.answer_call(false).await.is_err());
        assert!(signaling.requested.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn call_manager_accepts_incoming_video_invite_and_tracks_camera_conf() {
    let signaling = Arc::new(FakeCallSignalingTransport::default());
    let sink = Arc::new(RecordingCallSink(StdMutex::new(Vec::new())));
    let mgr = Arc::new(CallManager::with_wiring(
        Duration::from_secs(5),
        Duration::from_secs(5),
        Duration::from_millis(50),
        CallAudioMode::Null,
        Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
        None,
        Arc::clone(&sink) as Arc<dyn CoreEventSink>,
    ));

    mgr.handle_signal_with_peer(
        CallSignalWireData::from_value(&serde_json::json!({
            "cmd": 401,
            "callId": 9300,
            "sessId": "sess-9300",
            "callerId": "peer-video",
            "isVideo": 1,
            "extendData": { "srtpMode": 0 }
        })),
        Some((Some("Peer Video".into()), None)),
    )
    .await;

    let snap = mgr.snapshot();
    assert_eq!(snap.phase, CallPhase::IncomingRinging);
    assert!(snap.is_video);

    mgr.answer_call(true).await.unwrap();
    let ready_effs = {
        let mut g = mgr.state.lock().unwrap();
        g.session
            .apply(CallEvent::MediaReady { call_id: 9300 })
            .unwrap()
    };
    mgr.execute_call_effects(ready_effs).await;
    assert_eq!(mgr.snapshot().phase, CallPhase::Active);

    mgr.set_camera_enabled(true).await.unwrap();
    assert!(mgr.snapshot().is_camera_enabled);
    assert!(signaling
        .sent
        .lock()
        .unwrap()
        .contains(&CallSignalCode::Conf));

    mgr.handle_signal_with_peer(
        CallSignalWireData::from_value(&serde_json::json!({
            "cmd": 604,
            "callId": 9300,
            "act": "onoff_camera",
            "params": { "type": 1 }
        })),
        None,
    )
    .await;
    assert!(mgr.state.lock().unwrap().peer_camera_enabled);

    mgr.end_call().await.unwrap();
    assert_eq!(mgr.snapshot().phase, CallPhase::Idle);
    assert!(!mgr.state.lock().unwrap().peer_camera_enabled);
}

#[tokio::test]
async fn screen_share_updates_snapshot_and_preserves_camera_state() {
    let signaling = Arc::new(FakeCallSignalingTransport::default());
    let sink = Arc::new(RecordingCallSink(StdMutex::new(Vec::new())));
    let mgr = Arc::new(CallManager::with_wiring(
        Duration::from_secs(5),
        Duration::from_secs(5),
        Duration::from_millis(50),
        CallAudioMode::Null,
        Arc::clone(&signaling) as Arc<dyn CallSignalingTransport>,
        None,
        Arc::clone(&sink) as Arc<dyn CoreEventSink>,
    ));

    mgr.handle_signal_with_peer(
        CallSignalWireData::from_value(&serde_json::json!({
            "cmd": 401,
            "callId": 9301,
            "sessId": "sess-9301",
            "callerId": "peer-screen",
            "isVideo": 0,
            "extendData": { "srtpMode": 0 }
        })),
        Some((Some("Peer Screen".into()), None)),
    )
    .await;

    mgr.answer_call(true).await.unwrap();
    let ready_effs = {
        let mut g = mgr.state.lock().unwrap();
        g.session
            .apply(CallEvent::MediaReady { call_id: 9301 })
            .unwrap()
    };
    mgr.execute_call_effects(ready_effs).await;

    mgr.set_camera_enabled(true).await.unwrap();
    mgr.set_screen_share_enabled(true).await.unwrap();
    let snap = mgr.snapshot();
    assert!(snap.is_screen_sharing);
    assert!(snap.is_camera_enabled);
    assert!(snap.is_video);
    assert!(signaling
        .sent
        .lock()
        .unwrap()
        .contains(&CallSignalCode::Conf));
    assert!(sink.0.lock().unwrap().iter().any(|ev| matches!(
        ev,
        CoreEvent::CallStateChanged {
            is_screen_sharing: true,
            ..
        }
    )));

    mgr.set_screen_share_enabled(false).await.unwrap();
    let snap_after = mgr.snapshot();
    assert!(!snap_after.is_screen_sharing);
    assert!(snap_after.is_camera_enabled);

    mgr.end_call().await.unwrap();
    assert!(!mgr.snapshot().is_screen_sharing);
}
