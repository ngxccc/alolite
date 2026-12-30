use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use alolite_core::core::engine::call::group_screen_share::{
    GroupJoinSfuRequest, GroupScreenShareError, GroupScreenShareRequest,
};
use alolite_core::CoreEvent;
use alolite_protocol::call::group::GroupCallEvent;
use serde_json::{json, Value};

use crate::crypto::{encrypt_envelope, error_envelope};
use crate::fixtures::HermeticHarness;
use crate::http_server::{self, FakeResponse};

fn share_req(
    sharer_id: &str,
    share_screen_id: Option<&str>,
    video_state: i32,
) -> GroupScreenShareRequest {
    GroupScreenShareRequest {
        group_id: "g-e2e-ss".into(),
        call_id: 7701,
        sharer_id: sharer_id.into(),
        host_call: "host-1".into(),
        share_screen_id: share_screen_id.map(str::to_string),
        audio_state: 1,
        video_state,
        data: Value::Null,
    }
}

#[tokio::test]
async fn group_sfu_screen_share_round_trip_enforces_single_sharer_and_rollback() {
    let fail_next_12044 = Arc::new(AtomicBool::new(false));
    let fail_flag = Arc::clone(&fail_next_12044);

    let handler = Arc::new(
        move |req: &http_server::CapturedRequest| match req.path.as_str() {
            "/api/voicecall/group/join" | "/api/voicecall/requestsharescreen" => {
                FakeResponse::ok_json(encrypt_envelope(&json!({ "error_code": 0, "data": {} })))
            }
            "/api/voicecall/group/sharescreen" => {
                if fail_flag.swap(false, Ordering::SeqCst) {
                    FakeResponse::ok_json(error_envelope(500, "simulated SFU rejection"))
                } else {
                    FakeResponse::ok_json(encrypt_envelope(&json!({ "error_code": 0, "data": {} })))
                }
            }
            other => panic!("unexpected voicecall endpoint in group screen-share E2E: {other}"),
        },
    );

    let harness = HermeticHarness::start(handler).await;

    // 1. Join group SFU call via 12043.
    harness
        .engine
        .join_group_call(GroupJoinSfuRequest {
            group_id: "g-e2e-ss".into(),
            call_id: 7701,
            user_id: "peer_a".into(),
            host_call: "host-1".into(),
            status: 1,
            src_join_call: 2,
            audio_state: 1,
            video_state: 0,
            data: Value::Null,
        })
        .await
        .expect("12043 group join succeeds");

    // 2. Server rejection on 12044 rolls back local state (no ghost sharer).
    fail_next_12044.store(true, Ordering::SeqCst);
    let err = harness
        .engine
        .start_group_screen_share(share_req("peer_a", Some("ss-rollback"), 1))
        .await;
    assert!(err.is_err(), "server error must fail closed");
    assert_eq!(
        harness
            .engine
            .group_screen_share_snapshot()
            .active_sharer_id,
        None
    );

    // 3. Start share succeeds via 12044 with status=1.
    harness
        .engine
        .start_group_screen_share(share_req("peer_a", Some("ss-1"), 1))
        .await
        .expect("12044 start share succeeds");
    assert_eq!(
        harness
            .engine
            .group_screen_share_snapshot()
            .active_sharer_id
            .as_deref(),
        Some("peer_a")
    );

    let count_before_conflict = harness.server.captured().len();

    // 4. Single-sharer conflict rejects peer_b locally without hitting 12044.
    let conflict = harness
        .engine
        .start_group_screen_share(share_req("peer_b", Some("ss-2"), 1))
        .await;
    assert!(conflict.is_err());
    assert_eq!(
        harness.server.captured().len(),
        count_before_conflict,
        "conflicting share request must not hit 12044"
    );

    // 5. Request peer share-screen via 12064.
    harness
        .engine
        .request_peer_screen_share("peer_b", 7701, 1)
        .await
        .expect("12064 request sharescreen succeeds");

    // 6. Incoming WS conflict preserves active sharer and emits conflict_sharer_id.
    let ws_err =
        harness
            .engine
            .handle_group_screen_share_event(GroupCallEvent::ScreenShareChanged {
                group_id: "g-e2e-ss".into(),
                call_id: 7701,
                sharer_id: "peer_c".into(),
                share_screen_id: Some("ss-3".into()),
                enabled: true,
            });
    assert!(matches!(
        ws_err,
        Err(GroupScreenShareError::AlreadySharing { .. })
    ));

    // 7. Stop share succeeds via 12044 with status=0 and clears active sharer.
    harness
        .engine
        .stop_group_screen_share(share_req("peer_a", None, 0))
        .await
        .expect("12044 stop share succeeds");
    assert_eq!(
        harness
            .engine
            .group_screen_share_snapshot()
            .active_sharer_id,
        None
    );

    let captured = harness.server.captured();
    assert_eq!(captured.len(), 5);
    assert_eq!(captured[0].path, "/api/voicecall/group/join");
    assert_eq!(captured[0].method, "GET");
    assert_eq!(
        captured[0].decrypted_params.as_ref().unwrap()["srcJoinCall"],
        2
    );
    assert_eq!(captured[1].path, "/api/voicecall/group/sharescreen");
    assert_eq!(captured[2].path, "/api/voicecall/group/sharescreen");
    assert_eq!(captured[2].decrypted_params.as_ref().unwrap()["status"], 1);
    assert_eq!(captured[3].path, "/api/voicecall/requestsharescreen");
    assert_eq!(
        captured[3].decrypted_params.as_ref().unwrap()["uidTo"],
        "peer_b"
    );
    assert_eq!(captured[4].path, "/api/voicecall/group/sharescreen");
    assert_eq!(captured[4].decrypted_params.as_ref().unwrap()["status"], 0);

    let events = harness.sink.snapshot();
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::GroupScreenShareChanged {
            active_sharer_id: Some(active),
            active_share_screen_id: Some(ss_id),
            conflict_sharer_id: None,
            ..
        } if active == "peer_a" && ss_id == "ss-1"
    )));
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::GroupScreenShareChanged {
            active_sharer_id: Some(active),
            conflict_sharer_id: Some(conflict),
            ..
        } if active == "peer_a" && conflict == "peer_c"
    )));
    assert!(events.iter().any(|ev| matches!(
        ev,
        CoreEvent::GroupScreenShareChanged {
            group_id: Some(g),
            active_sharer_id: None,
            ..
        } if g == "g-e2e-ss"
    )));
}
