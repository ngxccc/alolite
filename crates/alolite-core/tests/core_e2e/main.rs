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
