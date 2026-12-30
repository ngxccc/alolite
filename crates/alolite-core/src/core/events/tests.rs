use super::*;

#[test]
fn needs_window_focus_matches_only_ws_messages_and_incoming_ringing() {
    assert!(CoreEvent::WsMessagesReceived(Vec::new()).needs_window_focus());
    assert!(CoreEvent::CallStateChanged {
        phase: CallPhase::IncomingRinging,
        call_id: Some(1),
        peer_id: Some("u1".into()),
        peer_name: Some("An".into()),
        peer_avatar: None,
        is_incoming: true,
        is_muted: false,
        is_held: false,
        is_video: false,
        is_camera_enabled: false,
        is_screen_sharing: false,
        peer_muted: false,
        started_at_ms: None,
        end_reason: None,
    }
    .needs_window_focus());

    assert!(!CoreEvent::CallStateChanged {
        phase: CallPhase::IncomingRinging,
        call_id: Some(1),
        peer_id: Some("u1".into()),
        peer_name: None,
        peer_avatar: None,
        is_incoming: false,
        is_muted: false,
        is_held: false,
        is_video: false,
        is_camera_enabled: false,
        is_screen_sharing: false,
        peer_muted: false,
        started_at_ms: None,
        end_reason: None,
    }
    .needs_window_focus());
    assert!(!CoreEvent::CallStateChanged {
        phase: CallPhase::Active,
        call_id: Some(1),
        peer_id: Some("u1".into()),
        peer_name: None,
        peer_avatar: None,
        is_incoming: true,
        is_muted: false,
        is_held: false,
        is_video: false,
        is_camera_enabled: false,
        is_screen_sharing: false,
        peer_muted: false,
        started_at_ms: None,
        end_reason: None,
    }
    .needs_window_focus());
    assert!(!CoreEvent::CallAudioLevels {
        mic_level: 10,
        speaker_level: 20,
        mic_gain_pct: 100,
        speaker_gain_pct: 100,
    }
    .needs_window_focus());
    assert!(!CoreEvent::ThreadReadStateChanged {
        thread_id: "t1".into(),
        last_seen_id: Some("100".into()),
        marked_unread: false,
    }
    .needs_window_focus());
    assert!(!CoreEvent::ThreadsUpdated(Vec::new()).needs_window_focus());
}

#[test]
fn host_internal_events_do_not_forward_to_frontend() {
    let ws = CoreEvent::WsMessagesReceived(Vec::new());
    assert!(!ws.should_forward_to_frontend());
    assert!(ws.into_dto().is_none());

    let read = CoreEvent::ThreadReadStateChanged {
        thread_id: "t1".into(),
        last_seen_id: Some("42".into()),
        marked_unread: false,
    };
    assert!(!read.should_forward_to_frontend());
    assert!(read.into_dto().is_none());

    let settings = CoreEvent::SettingsUpdated(AppSettings::default());
    assert!(settings.should_forward_to_frontend());
    assert!(settings.into_dto().is_some());
}
