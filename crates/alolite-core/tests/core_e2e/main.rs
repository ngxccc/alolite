#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::let_underscore_must_use,
    clippy::panic,
    reason = "Hermetic CoreEngine E2E integration test suite"
)]

mod crypto;
mod db_assert;
mod event_sink;
mod fixtures;
mod group_screen_share;
mod http_server;

use std::sync::Arc;

use alolite_core::CoreEvent;
use alolite_protocol::messaging::MessageDeleteTarget;
use serde_json::json;

use crate::crypto::{encrypt_envelope, error_envelope};
use crate::db_assert::{
    assert_message_exists, assert_message_missing, assert_message_recalled, assert_thread_count,
};
use crate::fixtures::{
    seeded_outgoing_chat_message, HermeticHarness, PEER_THREAD_ID, SEEDED_INCOMING_MSG_ID,
    SEEDED_OUTGOING_MSG_ID,
};
use crate::http_server::FakeResponse;

#[tokio::test]
async fn boot_hydrates_seeded_session_and_queries_sqlcipher() {
    let handler = Arc::new(|_: &http_server::CapturedRequest| {
        FakeResponse::ok_json(encrypt_envelope(&json!({"error_code": 0, "data": {}})))
    });
    let harness = HermeticHarness::start(handler).await;

    let status = harness.engine.status().await;
    assert!(status.logged_in, "seeded session must report logged_in");
    assert_eq!(status.threads_in_db, 1);

    let messages = harness
        .engine
        .get_messages(PEER_THREAD_ID, 20)
        .await
        .expect("query seeded messages");
    assert_eq!(messages.len(), 2);

    let hits = harness
        .engine
        .search_messages("Hermetic", 10)
        .await
        .expect("FTS5 search seeded messages");
    assert_eq!(hits.len(), 2);
    assert_thread_count(&harness.db_path, 1);
}

#[tokio::test]
async fn send_plain_text_emits_message_sent_and_verifies_encrypted_rpc() {
    let handler = Arc::new(|req: &http_server::CapturedRequest| {
        assert_eq!(req.path, "/api/message/sms");
        FakeResponse::ok_json(encrypt_envelope(&json!({
            "error_code": 0,
            "data": { "msgId": "990001" }
        })))
    });
    let harness = HermeticHarness::start(handler).await;

    harness
        .engine
        .send_message_or_link(
            PEER_THREAD_ID.into(),
            "Hello hermetic E2E".into(),
            false,
            vec![],
        )
        .await;

    let captured = harness.server.captured();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].method, "POST");
    let params = captured[0]
        .decrypted_params
        .as_ref()
        .expect("encrypted params must decrypt with zpw_enk");
    assert_eq!(params["toid"], PEER_THREAD_ID);
    assert_eq!(params["message"], "Hello hermetic E2E");

    let events = harness.sink.snapshot();
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            CoreEvent::MessageSent {
                thread_id,
                text,
                msg_id,
                ..
            } if thread_id == PEER_THREAD_ID
                && text == "Hello hermetic E2E"
                && msg_id == "990001"
        )),
        "expected CoreEvent::MessageSent, got {events:?}"
    );
}

#[tokio::test]
async fn react_recall_and_delete_round_trip_updates_events_and_sqlcipher() {
    let handler = Arc::new(
        |req: &http_server::CapturedRequest| match req.path.as_str() {
            "/api/message/reaction" | "/api/message/undo" | "/api/message/delete" => {
                FakeResponse::ok_json(encrypt_envelope(&json!({"error_code": 0, "data": {}})))
            }
            other => panic!("unexpected endpoint hit during mutation round-trip: {other}"),
        },
    );
    let harness = HermeticHarness::start(handler).await;
    let msg = seeded_outgoing_chat_message();

    harness
        .engine
        .react(PEER_THREAD_ID.into(), false, msg.clone(), "/-heart".into())
        .await;
    harness
        .engine
        .recall_message(PEER_THREAD_ID.into(), false, msg.clone())
        .await;
    assert_message_recalled(&harness.db_path, SEEDED_OUTGOING_MSG_ID);

    harness
        .engine
        .delete_message(
            PEER_THREAD_ID.into(),
            false,
            msg,
            MessageDeleteTarget::ForMe,
        )
        .await
        .expect("delete_message should succeed");
    assert_message_missing(&harness.db_path, SEEDED_OUTGOING_MSG_ID);
    assert_message_exists(&harness.db_path, SEEDED_INCOMING_MSG_ID);

    let captured = harness.server.captured();
    let paths: Vec<&str> = captured.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "/api/message/reaction",
            "/api/message/undo",
            "/api/message/delete"
        ]
    );
    assert!(captured.iter().all(|r| r.decrypted_params.is_some()));

    let events = harness.sink.snapshot();
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::Reacted { msg_id, reaction, .. }
            if msg_id == SEEDED_OUTGOING_MSG_ID && reaction == "/-heart"
    )));
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::MessageRecalled { msg_id, .. } if msg_id == SEEDED_OUTGOING_MSG_ID
    )));
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::MessageDeleted { msg_id, .. } if msg_id == SEEDED_OUTGOING_MSG_ID
    )));
}

#[tokio::test]
async fn auth_expiry_error_code_emits_session_expired_without_corrupting_db() {
    let handler = Arc::new(|_: &http_server::CapturedRequest| {
        FakeResponse::ok_json(error_envelope(600, "session expired"))
    });
    let harness = HermeticHarness::start(handler).await;
    assert!(
        harness.engine.status().await.logged_in,
        "session must start authenticated before expiry RPC"
    );

    harness
        .engine
        .send_message_or_link(
            PEER_THREAD_ID.into(),
            "Should trigger session expiry".into(),
            false,
            vec![],
        )
        .await;

    let events = harness.sink.snapshot();
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, CoreEvent::SendFailed { .. })),
        "expected CoreEvent::SendFailed on auth expiry, got {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, CoreEvent::SessionExpired(_))),
        "expected CoreEvent::SessionExpired on error_code 600, got {events:?}"
    );

    let status = harness.engine.status().await;
    assert!(!status.logged_in, "expired session must be cleared");
    assert_message_exists(&harness.db_path, SEEDED_OUTGOING_MSG_ID);
    assert_message_exists(&harness.db_path, SEEDED_INCOMING_MSG_ID);
}

#[tokio::test]
async fn group_call_sfu_and_ws_signaling_e2e() {
    use alolite_call_media::audio_mixer::PeerAudioMixer;
    use alolite_protocol::call::group::{GroupCallEvent, GroupCallSession, GroupCallState};
    use alolite_protocol::call::srtp::SrtpContext;
    use tokio::net::UdpSocket;
    use tokio::sync::{mpsc, watch};

    let handler = Arc::new(|_: &http_server::CapturedRequest| {
        FakeResponse::ok_json(encrypt_envelope(&json!({"error_code": 0, "data": {}})))
    });
    let harness = HermeticHarness::start(handler).await;

    let invite_ws = json!({
        "act": "request",
        "data": { "groupId": "g-e2e-1", "callId": 4242, "isVideo": 1 }
    });
    let invite_ev = harness
        .engine
        .parse_group_call_ws_event(&invite_ws)
        .expect("invite WS payload must parse");
    let mut session = GroupCallSession::new();
    session.apply(invite_ev);
    assert_eq!(session.state(), GroupCallState::IncomingRinging);
    session.apply(GroupCallEvent::AcceptJoin);
    assert_eq!(session.state(), GroupCallState::Joined);

    let stale_end_ws = json!({ "act": "endcall", "data": { "callId": 9999 } });
    let stale_ev = harness
        .engine
        .parse_group_call_ws_event(&stale_end_ws)
        .expect("stale endcall must parse");
    assert!(session.apply(stale_ev).is_empty());
    assert_eq!(session.state(), GroupCallState::Joined);

    let recv_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let recv_addr = recv_sock.local_addr().unwrap();
    let sfu_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sfu_addr = sfu_sock.local_addr().unwrap();
    let srtp = SrtpContext::new([0x33u8; 16], [0x55u8; 14]);
    let (tx, mut rx) = mpsc::channel(8);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let engine = Arc::clone(&harness.engine);
    let loop_handle = tokio::spawn(async move {
        engine
            .run_group_sfu_recv_loop(recv_sock, sfu_addr, srtp, tx, shutdown_rx)
            .await
    });

    // Send non-RTP noise (STUN + RTCP) that must be filtered before decryption.
    sfu_sock
        .send_to(&[0x00, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], recv_addr)
        .await
        .unwrap();
    sfu_sock
        .send_to(&[0x80, 200, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1], recv_addr)
        .await
        .unwrap();

    // Send two encrypted srtpNoSeq RTP frames from two distinct peer SSRCs.
    let sender_srtp = SrtpContext::new([0x33u8; 16], [0x55u8; 14]);
    let make_rtp = |ssrc: u32, body: &[u8]| -> Vec<u8> {
        let mut pkt = vec![0x80, 111, 0, 1, 0, 0, 0, 10];
        pkt.extend_from_slice(&ssrc.to_be_bytes());
        pkt.extend_from_slice(body);
        sender_srtp.unprotect_rtp_no_seq(&pkt).unwrap()
    };
    sfu_sock
        .send_to(&make_rtp(1001, b"peer-a-opus"), recv_addr)
        .await
        .unwrap();
    sfu_sock
        .send_to(&make_rtp(2002, b"peer-b-opus"), recv_addr)
        .await
        .unwrap();

    let (ssrc1, payload1) = rx.recv().await.expect("first SFU frame");
    let (ssrc2, payload2) = rx.recv().await.expect("second SFU frame");
    assert_eq!(
        (ssrc1, payload1.as_slice()),
        (1001, b"peer-a-opus".as_slice())
    );
    assert_eq!(
        (ssrc2, payload2.as_slice()),
        (2002, b"peer-b-opus".as_slice())
    );

    let mut mixer = PeerAudioMixer::new();
    harness
        .engine
        .push_group_sfu_pcm_frame(&mut mixer, ssrc1, vec![1200, -400]);
    harness
        .engine
        .push_group_sfu_pcm_frame(&mut mixer, ssrc2, vec![800, 1000]);
    let mut mixed = [0_i16; 2];
    mixer.drain_mixed(&mut mixed);
    assert_eq!(mixed, [2000, 600]);

    shutdown_tx.send(true).unwrap();
    loop_handle.await.unwrap().unwrap();

    let matching_end_ws = json!({ "act": "endcall", "data": { "callId": 4242 } });
    let end_ev = harness
        .engine
        .parse_group_call_ws_event(&matching_end_ws)
        .unwrap();
    session.apply(end_ev);
    assert_eq!(session.state(), GroupCallState::Idle);
}
