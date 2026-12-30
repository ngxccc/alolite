use super::*;

#[test]
fn group_call_payload_builders_produce_expected_fields() {
    let rr = build_group_ring_ring_params("g-123", 42, 0);
    assert_eq!(rr["groupId"], "g-123");
    assert_eq!(rr["callId"], 42);
    assert_eq!(rr["status"], 0);

    let join = build_group_join_params("g-123", 42, true);
    assert_eq!(join["groupId"], "g-123");
    assert_eq!(join["callId"], 42);
    assert_eq!(join["isVideo"], 1);

    let req = build_group_request_params("g-123", 42, &["u1".into(), "u2".into()], false);
    assert_eq!(req["groupId"], "g-123");
    assert_eq!(req["members"].as_array().unwrap().len(), 2);
    assert_eq!(req["isVideo"], 0);

    let req_call = build_group_request_call_params("g-123", 42, true);
    assert_eq!(req_call["typeRequest"], 3);

    let finish = build_group_finish_params("g-123", 42);
    assert_eq!(finish["callId"], 42);

    let ping = build_group_ping_params("g-123", 42);
    assert_eq!(ping["groupId"], "g-123");

    let bcast = build_group_broadcast_params("g-123", 42, Value::Bool(true));
    assert_eq!(bcast["data"], true);

    let share = build_group_sharescreen_params("g-123", 42, true);
    assert_eq!(share["isShareScreen"], 1);
}

#[test]
fn group_call_state_serde_roundtrip() {
    for state in [
        GroupCallState::Idle,
        GroupCallState::OutgoingRinging,
        GroupCallState::IncomingRinging,
        GroupCallState::Joined,
        GroupCallState::Ending,
    ] {
        let encoded = serde_json::to_string(&state).unwrap();
        let decoded: GroupCallState = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, state);
    }
}

#[test]
fn group_call_builders_cover_audio_video_and_edge_cases() {
    let audio_req_call = build_group_request_call_params("g-1", 100, false);
    assert_eq!(audio_req_call["typeRequest"], 1);

    let video_req = build_group_request_params("g-1", 100, &[], true);
    assert_eq!(video_req["members"].as_array().unwrap().len(), 0);
    assert_eq!(video_req["isVideo"], 1);

    let decline_rr = build_group_ring_ring_params("g-1", 100, 3);
    assert_eq!(decline_rr["status"], 3);

    let stop_share = build_group_sharescreen_params("g-1", 100, false);
    assert_eq!(stop_share["isShareScreen"], 0);

    let nested = serde_json::json!({"kind": "mute", "muted": true});
    let bcast = build_group_broadcast_params("g-1", 100, nested.clone());
    assert_eq!(bcast["data"], nested);
}

#[test]
fn group_call_session_incoming_join_and_leave_lifecycle() {
    let mut s = GroupCallSession::new();
    assert_eq!(s.state(), GroupCallState::Idle);

    let eff = s.apply(GroupCallEvent::IncomingInvite {
        group_id: "g-9".into(),
        call_id: 777,
        is_video: true,
    });
    assert_eq!(s.state(), GroupCallState::IncomingRinging);
    assert_eq!(
        eff,
        vec![GroupCallEffect::StateChanged(
            GroupCallState::IncomingRinging
        )]
    );

    let join_eff = s.apply(GroupCallEvent::AcceptJoin);
    assert_eq!(s.state(), GroupCallState::Joined);
    assert_eq!(
        join_eff,
        vec![GroupCallEffect::StateChanged(GroupCallState::Joined)]
    );

    let leave_eff = s.apply(GroupCallEvent::Leave { call_id: Some(777) });
    assert_eq!(s.state(), GroupCallState::Idle);
    assert_eq!(
        leave_eff,
        vec![GroupCallEffect::StateChanged(GroupCallState::Idle)]
    );
    assert_eq!(s.group_id(), None);
    assert_eq!(s.call_id(), None);
}

#[test]
fn group_call_event_parses_ws_invite_and_leave() {
    let invite = serde_json::json!({
        "act": "request",
        "data": { "groupId": "g-42", "callId": 9001, "isVideo": 1 }
    });
    assert_eq!(
        GroupCallEvent::from_ws_value(&invite),
        Some(GroupCallEvent::IncomingInvite {
            group_id: "g-42".into(),
            call_id: 9001,
            is_video: true,
        })
    );

    let end = serde_json::json!({ "act": "endcall", "data": { "callId": 9001 } });
    assert_eq!(
        GroupCallEvent::from_ws_value(&end),
        Some(GroupCallEvent::Leave {
            call_id: Some(9001)
        })
    );

    let unknown = serde_json::json!({ "act": "noop" });
    assert_eq!(GroupCallEvent::from_ws_value(&unknown), None);
}

#[test]
fn group_call_session_enforces_single_active_call_and_ignores_invalid_transitions() {
    let mut s = GroupCallSession::new();
    // AcceptJoin and Leave while Idle are no-ops.
    assert!(s.apply(GroupCallEvent::AcceptJoin).is_empty());
    assert!(s.apply(GroupCallEvent::Leave { call_id: None }).is_empty());
    assert_eq!(s.state(), GroupCallState::Idle);

    // First invite transitions to IncomingRinging.
    let eff = s.apply(GroupCallEvent::IncomingInvite {
        group_id: "g-1".into(),
        call_id: 1,
        is_video: false,
    });
    assert_eq!(
        eff,
        vec![GroupCallEffect::StateChanged(
            GroupCallState::IncomingRinging
        )]
    );

    // Stale Leave for another call_id must not tear down active call.
    assert!(s
        .apply(GroupCallEvent::Leave { call_id: Some(999) })
        .is_empty());
    assert_eq!(s.state(), GroupCallState::IncomingRinging);

    // Duplicate/second invite while active is ignored (INV-7).
    assert!(s
        .apply(GroupCallEvent::IncomingInvite {
            group_id: "g-2".into(),
            call_id: 2,
            is_video: true,
        })
        .is_empty());
    assert_eq!(s.group_id(), Some("g-1"));
    assert_eq!(s.call_id(), Some(1));
    assert!(!s.is_video());
}

#[test]
fn group_call_session_outgoing_transitions_to_joined() {
    let mut s = GroupCallSession::new();
    let eff = s.apply(GroupCallEvent::StartOutgoing {
        group_id: "g-out".into(),
        call_id: 55,
        is_video: false,
    });
    assert_eq!(
        eff,
        vec![GroupCallEffect::StateChanged(
            GroupCallState::OutgoingRinging
        )]
    );

    let joined = s.apply(GroupCallEvent::AcceptJoin);
    assert_eq!(s.state(), GroupCallState::Joined);
    assert_eq!(
        joined,
        vec![GroupCallEffect::StateChanged(GroupCallState::Joined)]
    );
}

#[test]
fn sfu_screen_share_builders_and_ws_parser_match_wire_fields() {
    let join = build_group_join_sfu_params("u-1", 700, "h-1", 1, 2, 1, 0, Value::Null);
    assert_eq!(join["userId"], "u-1");
    assert_eq!(join["callId"], 700);
    assert_eq!(join["hostCall"], "h-1");
    assert_eq!(join["status"], 1);
    assert_eq!(join["srcJoinCall"], 2);
    assert_eq!(join["audiostate"], 1);
    assert_eq!(join["videostate"], 0);

    let share = build_group_sharescreen_sfu_params("u-1", 700, "h-1", 1, 1, 1, Value::Null);
    assert_eq!(share["userId"], "u-1");
    assert_eq!(share["callId"], 700);
    assert_eq!(share["hostCall"], "h-1");
    assert_eq!(share["status"], 1);
    assert_eq!(share["audiostate"], 1);
    assert_eq!(share["videostate"], 1);

    let req = build_request_sharescreen_params("u-2", 700, 1);
    assert_eq!(req["uidTo"], "u-2");
    assert_eq!(req["callId"], 700);
    assert_eq!(req["status"], 1);

    let ws = serde_json::json!({
        "act": "sharescreen",
        "data": {
            "groupId": "g-9",
            "callId": 700,
            "userId": "u-1",
            "shareScreenId": "ss-42",
            "status": 1
        }
    });
    assert_eq!(
        GroupCallEvent::from_ws_value(&ws),
        Some(GroupCallEvent::ScreenShareChanged {
            group_id: "g-9".into(),
            call_id: 700,
            sharer_id: "u-1".into(),
            share_screen_id: Some("ss-42".into()),
            enabled: true,
        })
    );

    let ws_stop = serde_json::json!({
        "act": "sharescreen",
        "data": {
            "groupId": "g-9",
            "callId": 700,
            "userId": 12345,
            "status": 0
        }
    });
    assert_eq!(
        GroupCallEvent::from_ws_value(&ws_stop),
        Some(GroupCallEvent::ScreenShareChanged {
            group_id: "g-9".into(),
            call_id: 700,
            sharer_id: "12345".into(),
            share_screen_id: None,
            enabled: false,
        })
    );
}
