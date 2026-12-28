use std::collections::HashMap;

use alolite_core::core::events::{CallPhase, CoreEvent};
use alolite_core::core::settings::AppSettings;
use alolite_protocol::messaging::model::MessageKind;
use alolite_protocol::messaging::{ChatMessage, Thread};

use super::assets::{
    encode_notification_avatar_png, prune_notification_avatars_with_limits,
    NOTIFICATION_APP_ICON_BYTES,
};
use super::tracker::is_notifiable_message;
use super::*;
use alolite_protocol::messaging::unread::MuteControlEvent;

fn sample_msg(id: &str, sender: &str, text: &str, is_outgoing: bool) -> ChatMessage {
    ChatMessage {
        id: id.to_string(),
        sender: sender.to_string(),
        text: text.to_string(),
        is_outgoing,
        kind: MessageKind::Text,
        ts: 1_700_000_000,
        ..ChatMessage::default()
    }
}

fn sample_thread(id: &str, name: &str, is_group: bool, messages: Vec<ChatMessage>) -> Thread {
    Thread {
        id: id.to_string(),
        name: name.to_string(),
        is_group,
        messages,
        ..Thread::default()
    }
}

#[test]
fn ws_message_emits_when_unfocused_or_viewing_other_thread() {
    let mut tracker = DesktopNotificationTracker::new();
    tracker.set_active_thread(Some("t1".into()));

    let unfocused = WindowFocusState {
        visible: true,
        minimized: false,
        focused: false,
    };
    let t1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("101", "An", "Chào", false)],
    );
    let notes = tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), unfocused, 1_000);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].title, "An");
    assert_eq!(notes[0].body, "Chào");
    assert_eq!(notes[0].target.thread_id, "t1");
    assert!(!notes[0].target.is_group);

    let focused = WindowFocusState {
        visible: true,
        minimized: false,
        focused: true,
    };
    let t2 = sample_thread(
        "g2",
        "Team Dev",
        true,
        vec![sample_msg("102", "Bình", "Review giúp nhé", false)],
    );
    let notes = tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t2]), focused, 1_000);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].title, "Team Dev");
    assert_eq!(notes[0].body, "Bình: Review giúp nhé");
    assert_eq!(notes[0].target.thread_id, "g2");
    assert!(notes[0].target.is_group);
}

#[test]
fn ws_message_suppressed_when_active_thread_is_actively_focused() {
    let mut tracker = DesktopNotificationTracker::new();
    tracker.set_active_thread(Some("t1".into()));
    let focused = WindowFocusState {
        visible: true,
        minimized: false,
        focused: true,
    };
    let t1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("201", "An", "Ping", false)],
    );
    let notes = tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), focused, 1_000);
    assert!(notes.is_empty());
}

#[test]
fn ws_message_not_suppressed_when_window_minimized_or_hidden() {
    let mut tracker = DesktopNotificationTracker::new();
    tracker.set_active_thread(Some("t1".into()));

    let minimized = WindowFocusState {
        visible: true,
        minimized: true,
        focused: true,
    };
    let t1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("202", "An", "Ping", false)],
    );
    assert_eq!(
        tracker
            .handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), minimized, 1_000)
            .len(),
        1
    );

    let hidden = WindowFocusState {
        visible: false,
        minimized: false,
        focused: true,
    };
    let t1b = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("203", "An", "Ping 2", false)],
    );
    assert_eq!(
        tracker
            .handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1b]), hidden, 1_000)
            .len(),
        1
    );
}

#[test]
fn ws_message_suppressed_when_disabled_or_outgoing_or_control_kind() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    let mut settings = AppSettings {
        enable_notifications: false,
        ..AppSettings::default()
    };
    tracker.apply_settings(&settings);
    let t1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("301", "An", "Hi", false)],
    );
    assert!(tracker
        .handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), unfocused, 1_000)
        .is_empty());

    settings.enable_notifications = true;
    settings.play_notification_sound = true;
    tracker.apply_settings(&settings);

    let mut recall = sample_msg("302", "An", "Thu hồi", false);
    recall.kind = MessageKind::Recall;
    let mut deleted = sample_msg("303", "An", "", false);
    deleted.kind = MessageKind::Delete;
    let mut system = sample_msg("304", "System", "Đã tham gia", false);
    system.kind = MessageKind::System;
    let outgoing = sample_msg("305", "Me", "Tôi gửi", true);

    let t2 = sample_thread("t1", "An", false, vec![recall, deleted, system, outgoing]);
    assert!(tracker
        .handle_event_at(&CoreEvent::WsMessagesReceived(vec![t2]), unfocused, 1_000)
        .is_empty());

    let t3 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("306", "An", "Ok", false)],
    );
    let notes = tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t3]), unfocused, 1_000);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].play_sound);
}

#[test]
fn ws_message_respects_muted_hidden_and_mute_expiry() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();
    let mut settings = AppSettings::default();
    settings.muted_threads.insert("t_muted".into(), 2_000);
    settings.hidden_threads.insert("t_hidden".into());
    tracker.apply_settings(&settings);

    let muted = sample_thread(
        "t_muted",
        "Muted",
        false,
        vec![sample_msg("401", "Muted", "Shh", false)],
    );
    let hidden = sample_thread(
        "t_hidden",
        "Hidden",
        false,
        vec![sample_msg("402", "Hidden", "Secret", false)],
    );
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![muted, hidden]),
            unfocused,
            1_500
        )
        .is_empty());

    // Once mute expires at t=2_500, a new message notifies normally.
    let unmuted = sample_thread(
        "t_muted",
        "Muted",
        false,
        vec![sample_msg("403", "Muted", "Hết tắt tiếng", false)],
    );
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![unmuted]),
        unfocused,
        2_500,
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].body, "Hết tắt tiếng");

    // Dynamic WS MuteEventsReceived suppresses immediately.
    let _ = tracker.handle_event_at(
        &CoreEvent::MuteEventsReceived(vec![MuteControlEvent {
            thread_id: "t_muted".into(),
            is_group: false,
            muted: true,
            muted_until: None,
            settings_until: Some(-1),
        }]),
        unfocused,
        2_500,
    );
    let muted_again = sample_thread(
        "t_muted",
        "Muted",
        false,
        vec![sample_msg("404", "Muted", "Lại im", false)],
    );
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![muted_again]),
            unfocused,
            2_600
        )
        .is_empty());
}

#[test]
fn threads_updated_never_emits_notifications() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();
    let t1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("501", "An", "History", false)],
    );
    assert!(tracker
        .handle_event_at(&CoreEvent::ThreadsUpdated(vec![t1]), unfocused, 1_000)
        .is_empty());
}

#[test]
fn ws_message_deduplicates_and_coalesces_bursts() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    let burst = sample_thread(
        "t1",
        "An",
        false,
        vec![
            sample_msg("601", "An", "Tin 1", false),
            sample_msg("602", "An", "Tin 2", false),
        ],
    );
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![burst.clone()]),
        unfocused,
        1_000,
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].body, "(2 tin nhắn mới) Tin 2");

    // Re-delivering the exact same batch produces zero duplicates.
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![burst]),
            unfocused,
            1_001
        )
        .is_empty());
}

#[test]
fn incoming_call_emits_once_and_respects_suppression() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    let call_ev = CoreEvent::CallStateChanged {
        phase: CallPhase::IncomingRinging,
        call_id: Some(42),
        peer_id: Some("u99".into()),
        peer_name: Some("Minh".into()),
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
    };
    let notes = tracker.handle_event_at(&call_ev, unfocused, 1_000);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].kind, NotificationKind::IncomingCall);
    assert_eq!(notes[0].title, "Minh");
    assert_eq!(notes[0].target.thread_id, "u99");

    // Duplicate IncomingRinging for the same call_id is suppressed.
    assert!(tracker
        .handle_event_at(&call_ev, unfocused, 1_001)
        .is_empty());

    // Muted peer suppresses a new incoming call.
    let mut settings = AppSettings::default();
    settings.muted_threads.insert("u99".into(), -1);
    tracker.apply_settings(&settings);
    let call_ev2 = CoreEvent::CallStateChanged {
        phase: CallPhase::IncomingRinging,
        call_id: Some(43),
        peer_id: Some("u99".into()),
        peer_name: Some("Minh".into()),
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
    };
    assert!(tracker
        .handle_event_at(&call_ev2, unfocused, 1_002)
        .is_empty());
}

#[test]
fn logout_clears_dedup_and_active_thread() {
    let mut tracker = DesktopNotificationTracker::new();
    tracker.set_active_thread(Some("t1".into()));
    let unfocused = WindowFocusState::default();

    let t1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("701", "An", "Hi", false)],
    );
    assert_eq!(
        tracker
            .handle_event_at(
                &CoreEvent::WsMessagesReceived(vec![t1.clone()]),
                unfocused,
                1_000
            )
            .len(),
        1
    );

    let _ = tracker.handle_event_at(&CoreEvent::LoggedOut, unfocused, 1_001);
    assert_eq!(tracker.active_thread_id(), None);
    assert_eq!(
        tracker
            .handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), unfocused, 1_002)
            .len(),
        1
    );
}

#[test]
fn formats_media_previews_and_utf8_truncation() {
    let mut photo = sample_msg("801", "An", "", false);
    photo.kind = MessageKind::Photo;
    assert_eq!(format_message_preview(&photo), "[Hình ảnh]");

    let mut sticker = sample_msg("802", "An", "", false);
    sticker.kind = MessageKind::Sticker;
    assert_eq!(format_message_preview(&sticker), "[Nhãn dán]");

    let long_vi = "Tiếng Việt có dấu ".repeat(15);
    let msg = sample_msg("803", "An", &long_vi, false);
    let preview = format_message_preview(&msg);
    assert!(preview.ends_with('…'));
    assert_eq!(preview.chars().count(), MAX_PREVIEW_CHARS + 1);
}

#[test]
fn unmute_and_unhide_via_settings_updated_reconcile_cached_thread_meta() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    let mut hidden_thread = sample_thread("t_hide", "Secret", false, vec![]);
    hidden_thread.presentation.hidden = true;
    let mut muted_thread = sample_thread("t_mute", "Noisy", false, vec![]);
    muted_thread.unread.muted = true;
    muted_thread.presentation.muted = true;

    let mut settings = AppSettings::default();
    settings.hidden_threads.insert("t_hide".into());
    settings.muted_threads.insert("t_mute".into(), -1);
    tracker.seed_from_snapshot(&[hidden_thread, muted_thread], &settings);

    // Both suppressed initially.
    let m1 = sample_thread(
        "t_hide",
        "Secret",
        false,
        vec![sample_msg("901", "Secret", "Hi", false)],
    );
    let m2 = sample_thread(
        "t_mute",
        "Noisy",
        false,
        vec![sample_msg("902", "Noisy", "Yo", false)],
    );
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![m1, m2]),
            unfocused,
            1_000
        )
        .is_empty());

    // Unhide & unmute via SettingsUpdated must clear cached meta flags.
    let _ = tracker.handle_event_at(
        &CoreEvent::SettingsUpdated(AppSettings::default()),
        unfocused,
        1_001,
    );
    let m3 = sample_thread(
        "t_hide",
        "Secret",
        false,
        vec![sample_msg("903", "Secret", "Visible", false)],
    );
    let m4 = sample_thread(
        "t_mute",
        "Noisy",
        false,
        vec![sample_msg("904", "Noisy", "Loud", false)],
    );
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![m3, m4]),
        unfocused,
        1_002,
    );
    assert_eq!(notes.len(), 2);
}

#[test]
fn account_switch_clears_previous_muted_hidden_and_reseeds_new_threads() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    let mut settings = AppSettings::default();
    settings.muted_threads.insert("shared_id".into(), -1);
    settings.hidden_threads.insert("shared_id".into());
    tracker.apply_settings_at(&settings, 1_000);

    let mut b_muted = sample_thread("b_only", "Account B Muted", false, vec![]);
    b_muted.presentation.muted = true;
    let _ = tracker.handle_event_at(
        &CoreEvent::AccountSwitched {
            uin: "222".into(),
            name: "B".into(),
            contact_aliases: HashMap::new(),
            avatar: None,
            threads: vec![b_muted],
        },
        unfocused,
        1_001,
    );

    // Account A's muted/hidden entry must not suppress Account B's thread.
    let msg_shared = sample_thread(
        "shared_id",
        "Friend",
        false,
        vec![sample_msg("910", "Friend", "Hello B", false)],
    );
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![msg_shared]),
        unfocused,
        1_002,
    );
    assert_eq!(notes.len(), 1);

    // Account B's hydrated muted thread must remain suppressed.
    let msg_b_muted = sample_thread(
        "b_only",
        "Account B Muted",
        false,
        vec![sample_msg("911", "Account B Muted", "Shh", false)],
    );
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![msg_b_muted]),
            unfocused,
            1_003
        )
        .is_empty());
}

#[test]
fn partial_ws_push_with_empty_thread_name_uses_cached_title() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    let seeded = sample_thread("g_team", "AloLite Core", true, vec![]);
    tracker.seed_from_snapshot(&[seeded], &AppSettings::default());

    let partial = sample_thread(
        "g_team",
        "",
        true,
        vec![sample_msg("920", "Nam", "Ping", false)],
    );
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![partial]),
        unfocused,
        1_000,
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].title, "AloLite Core");
    assert_eq!(notes[0].body, "Nam: Ping");
}

#[test]
fn incoming_call_without_call_id_dedups_while_ringing_and_notifies_next_call_after_idle() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    let ringing = CoreEvent::CallStateChanged {
        phase: CallPhase::IncomingRinging,
        call_id: None,
        peer_id: Some("u88".into()),
        peer_name: Some("Lan".into()),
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
    };
    assert_eq!(tracker.handle_event_at(&ringing, unfocused, 1_000).len(), 1);
    assert!(tracker
        .handle_event_at(&ringing, unfocused, 1_001)
        .is_empty());

    let idle = CoreEvent::CallStateChanged {
        phase: CallPhase::Idle,
        call_id: None,
        peer_id: None,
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
    };
    let _ = tracker.handle_event_at(&idle, unfocused, 1_002);
    assert_eq!(tracker.handle_event_at(&ringing, unfocused, 1_003).len(), 1);
}

#[test]
fn synthesize_notification_chime_wav_produces_valid_pcm16_wave() {
    let wav = synthesize_notification_chime_wav();
    assert!(wav.len() > 44);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[12..16], b"fmt ");
    assert_eq!(&wav[36..40], b"data");
    let data_len = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize;
    assert_eq!(wav.len(), 44 + data_len);
    let peak = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c).unsigned_abs())
        .max()
        .unwrap_or(0);
    assert!(peak > 1_000, "chime should have audible non-zero amplitude");
}

#[tokio::test]
async fn ensure_linux_hicolor_app_icon_writes_valid_png_and_rejects_invalid_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = ensure_linux_hicolor_app_icon(dir.path(), "alolite")
        .await
        .unwrap();
    assert!(path.ends_with("icons/hicolor/256x256/apps/alolite.png"));
    assert_eq!(std::fs::read(&path).unwrap(), NOTIFICATION_APP_ICON_BYTES);

    let second = ensure_linux_hicolor_app_icon(dir.path(), "alolite")
        .await
        .unwrap();
    assert_eq!(second, path);
    std::fs::write(&path, b"truncated").unwrap();
    ensure_linux_hicolor_app_icon(dir.path(), "alolite")
        .await
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), NOTIFICATION_APP_ICON_BYTES);

    for invalid in ["", "   ", "../evil", "a/b", "a\\b"] {
        assert!(
            ensure_linux_hicolor_app_icon(dir.path(), invalid)
                .await
                .is_err(),
            "expected invalid icon name {invalid:?} to be rejected"
        );
    }
}

#[test]
fn resolve_linux_xdg_data_home_enforces_absolute_paths_and_home_fallback() {
    let home = std::ffi::OsStr::new("/home/tester");
    assert_eq!(
        resolve_linux_xdg_data_home(Some("/custom/data"), Some(home)),
        Some(std::path::PathBuf::from("/custom/data"))
    );
    assert_eq!(
        resolve_linux_xdg_data_home(Some("relative/data"), Some(home)),
        Some(std::path::PathBuf::from("/home/tester/.local/share"))
    );
    assert_eq!(
        resolve_linux_xdg_data_home(Some("   "), Some(home)),
        Some(std::path::PathBuf::from("/home/tester/.local/share"))
    );
    assert_eq!(resolve_linux_xdg_data_home(None, None), None);
}

#[test]
fn linux_hicolor_icon_names_deduplicates_reverse_dns_id() {
    assert_eq!(
        linux_hicolor_icon_names("alolite"),
        vec!["alolite", LINUX_REVERSE_DNS_APP_ID]
    );
    assert_eq!(
        linux_hicolor_icon_names(LINUX_REVERSE_DNS_APP_ID),
        vec![LINUX_REVERSE_DNS_APP_ID]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn load_dbus_image_data_blocking_decodes_valid_png_and_reports_corrupt_files() {
    let dir = tempfile::tempdir().unwrap();
    let valid_path = dir.path().join("icon.png");
    std::fs::write(&valid_path, NOTIFICATION_APP_ICON_BYTES).unwrap();
    let img = load_dbus_image_data_blocking(&valid_path);
    assert!(img.is_ok(), "expected valid PNG to decode: {img:?}");

    let corrupt_path = dir.path().join("corrupt.png");
    std::fs::write(&corrupt_path, b"not-a-png").unwrap();
    assert!(load_dbus_image_data_blocking(&corrupt_path).is_err());
    assert!(load_dbus_image_data_blocking(&dir.path().join("missing.png")).is_err());
}

#[tokio::test]
async fn ensure_notification_app_icon_file_writes_valid_png_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let first = ensure_notification_app_icon_file(dir.path()).await.unwrap();
    assert!(first.is_file());
    let bytes = std::fs::read(&first).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    let second = ensure_notification_app_icon_file(dir.path()).await.unwrap();
    assert_eq!(first, second);
}

#[test]
fn notification_tracker_populates_avatar_url_only_when_setting_enabled() {
    let mut tracker = DesktopNotificationTracker::new();
    let mut settings = AppSettings {
        enable_notifications: true,
        notification_show_avatar: true,
        ..Default::default()
    };
    tracker.apply_settings(&settings);

    let thread = Thread {
        id: "u_ava".into(),
        name: "Alice".into(),
        avatar: Some("https://s120-ava-talk.zdn.vn/a.jpg".into()),
        messages: vec![sample_msg("m1", "Alice", "hello", false)],
        ..Default::default()
    };
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![thread]),
        WindowFocusState::default(),
        100,
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(
        notes[0].avatar_url.as_deref(),
        Some("https://s120-ava-talk.zdn.vn/a.jpg")
    );

    settings.notification_show_avatar = false;
    tracker.apply_settings(&settings);
    let thread2 = Thread {
        id: "u_ava".into(),
        name: "Alice".into(),
        avatar: Some("https://s120-ava-talk.zdn.vn/a.jpg".into()),
        messages: vec![sample_msg("m2", "Alice", "hello 2", false)],
        ..Default::default()
    };
    let notes2 = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![thread2]),
        WindowFocusState::default(),
        101,
    );
    assert_eq!(notes2.len(), 1);
    assert!(notes2[0].avatar_url.is_none());
}

#[tokio::test]
async fn prepare_notification_icon_file_prefers_cached_avatar_and_falls_back_to_app_icon() {
    let dir = tempfile::tempdir().unwrap();
    let stickers_dir = dir.path().join("stickers");
    std::fs::create_dir_all(&stickers_dir).unwrap();
    let cached_ava = stickers_dir.join("ava_t_123.png");
    std::fs::write(&cached_ava, NOTIFICATION_APP_ICON_BYTES).unwrap();

    let with_ava =
        prepare_notification_icon_file(dir.path(), Some(&stickers_dir), "t_123", None, true)
            .await
            .unwrap();
    assert_eq!(with_ava, cached_ava);

    let disabled_ava =
        prepare_notification_icon_file(dir.path(), Some(&stickers_dir), "t_123", None, false)
            .await
            .unwrap();
    assert_eq!(
        disabled_ava,
        dir.path().join("alolite-notification-icon.png")
    );
    assert!(disabled_ava.is_file());
}

#[test]
fn app_settings_defaults_notification_show_avatar_true_when_omitted() {
    let parsed: AppSettings = serde_json::from_str("{}").unwrap();
    assert!(parsed.notification_show_avatar);
}

#[test]
fn escape_freedesktop_notification_markup_escapes_xml_metacharacters() {
    assert_eq!(
        escape_freedesktop_notification_markup("<b>Hi</b> & <3 > ok"),
        "&lt;b&gt;Hi&lt;/b&gt; &amp; &lt;3 &gt; ok"
    );
}

#[test]
fn incoming_call_propagates_avatar_from_event_or_thread_meta_when_enabled() {
    let mut tracker = DesktopNotificationTracker::new();
    let settings = AppSettings {
        enable_notifications: true,
        notification_show_avatar: true,
        ..Default::default()
    };
    tracker.seed_from_snapshot(
        &[Thread {
            id: "peer_1".into(),
            name: "Bob".into(),
            avatar: Some("https://s120-ava-talk.zdn.vn/bob.jpg".into()),
            ..Default::default()
        }],
        &settings,
    );

    let call_event = CoreEvent::CallStateChanged {
        phase: alolite_core::core::events::CallPhase::IncomingRinging,
        call_id: Some(77),
        peer_id: Some("peer_1".into()),
        peer_name: Some("Bob".into()),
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
    };
    let notes = tracker.handle_event_at(&call_event, WindowFocusState::default(), 200);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].show_avatar);
    assert_eq!(
        notes[0].avatar_url.as_deref(),
        Some("https://s120-ava-talk.zdn.vn/bob.jpg")
    );
}

#[tokio::test]
async fn prepare_notification_avatar_rejects_traversal_local_paths_and_ssrf() {
    let dir = tempfile::tempdir().unwrap();
    let rendered_dir = dir.path().join("stickers_cache").join("v2");
    std::fs::create_dir_all(&rendered_dir).unwrap();

    // Create a decoy PNG outside rendered_dir that traversal would try to reach.
    let escaped = dir.path().join("stickers_cache").join("secret.png");
    std::fs::write(&escaped, NOTIFICATION_APP_ICON_BYTES).unwrap();

    let traversal =
        prepare_notification_avatar_file(dir.path(), Some(&rendered_dir), "/../secret", None, true)
            .await;
    assert!(traversal.is_none());

    // Local file path passed as avatar_url must never be returned.
    let local_attempt = prepare_notification_avatar_file(
        dir.path(),
        Some(&rendered_dir),
        "t_local",
        Some(escaped.to_string_lossy().as_ref()),
        true,
    )
    .await;
    assert!(local_attempt.is_none());

    // Private/loopback SSRF URLs must be rejected before network access.
    for blocked in [
        "http://127.0.0.1/avatar.png",
        "http://169.254.169.254/latest/meta-data",
        "http://localhost/avatar.png",
        "file:///etc/passwd",
    ] {
        let res = prepare_notification_avatar_file(
            dir.path(),
            Some(&rendered_dir),
            "t_ssrf",
            Some(blocked),
            true,
        )
        .await;
        assert!(res.is_none(), "expected {blocked} to be rejected");
    }
}

#[test]
fn encode_notification_avatar_png_rejects_corrupt_bytes_and_writes_valid_png() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("notification-avatars").join("ava_test.png");
    assert!(!encode_notification_avatar_png(b"not an image", &dest));
    assert!(!dest.exists());

    assert!(encode_notification_avatar_png(
        NOTIFICATION_APP_ICON_BYTES,
        &dest
    ));
    assert!(dest.is_file());
    let bytes = std::fs::read(&dest).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[tokio::test]
async fn prune_notification_avatars_evicts_oldest_and_stale_temps() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..4 {
        let p = dir.path().join(format!("ava_{i}.png"));
        std::fs::write(&p, NOTIFICATION_APP_ICON_BYTES).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let stale_tmp = dir.path().join(".session-tmp-123-0");
    std::fs::write(&stale_tmp, b"partial").unwrap();

    prune_notification_avatars_with_limits(
        dir.path(),
        u64::MAX,
        2,
        std::time::Duration::from_secs(0),
    )
    .await;

    assert!(!stale_tmp.exists());
    assert!(!dir.path().join("ava_0.png").exists());
    assert!(!dir.path().join("ava_1.png").exists());
    assert!(dir.path().join("ava_2.png").exists());
    assert!(dir.path().join("ava_3.png").exists());
}

#[test]
fn thread_read_state_changed_marks_last_seen_message_deduped() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();

    // Reading message 101 via canonical ThreadReadStateChanged prevents stale replay notifications.
    assert!(tracker
        .handle_event_at(
            &CoreEvent::ThreadReadStateChanged {
                thread_id: "t1".into(),
                last_seen_id: Some("101".into()),
                marked_unread: false,
            },
            unfocused,
            1_000
        )
        .is_empty());

    let replay = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("101", "An", "Already seen", false)],
    );
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![replay]),
            unfocused,
            1_001
        )
        .is_empty());

    // Newer message 102 still notifies normally.
    let newer = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("102", "An", "New message", false)],
    );
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![newer]),
        unfocused,
        1_002,
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].body, "New message");

    // Marking unread does not suppress subsequent notifications.
    assert!(tracker
        .handle_event_at(
            &CoreEvent::ThreadReadStateChanged {
                thread_id: "t1".into(),
                last_seen_id: Some("103".into()),
                marked_unread: true,
            },
            unfocused,
            1_003
        )
        .is_empty());
    let after_mark_unread = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("103", "An", "Still notifies", false)],
    );
    assert_eq!(
        tracker
            .handle_event_at(
                &CoreEvent::WsMessagesReceived(vec![after_mark_unread]),
                unfocused,
                1_004
            )
            .len(),
        1
    );
}

#[test]
fn is_notifiable_message_rejects_preserved_recalled_text_message() {
    let mut preserved = sample_msg("m-recalled", "Alice", "Original text", false);
    preserved.kind = MessageKind::Text;
    preserved.is_recalled = true;
    assert!(!is_notifiable_message(&preserved));
}

#[test]
fn window_hidden_suspends_active_thread_and_emits_despite_stale_focused_state() {
    let mut tracker = DesktopNotificationTracker::new();
    tracker.set_active_thread(Some("t1".into()));

    assert!(!tracker.is_window_hidden());
    tracker.on_window_hidden();
    assert!(tracker.is_window_hidden());
    assert_eq!(tracker.active_thread_id(), None);

    let stale_focused = WindowFocusState {
        visible: true,
        minimized: false,
        focused: true,
    };
    let t1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("1001", "An", "Chào lúc ẩn tray", false)],
    );
    let notes = tracker.handle_event_at(
        &CoreEvent::WsMessagesReceived(vec![t1]),
        stale_focused,
        1_000,
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].target.thread_id, "t1");
    assert_eq!(notes[0].body, "Chào lúc ẩn tray");
}

#[test]
fn window_shown_restores_suspended_active_thread_and_resumes_suppression() {
    let mut tracker = DesktopNotificationTracker::new();
    tracker.set_active_thread(Some("t1".into()));
    let focused = WindowFocusState {
        visible: true,
        minimized: false,
        focused: true,
    };

    tracker.on_window_hidden();
    let m1 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("1010", "An", "Tin khi ẩn", false)],
    );
    assert_eq!(
        tracker
            .handle_event_at(&CoreEvent::WsMessagesReceived(vec![m1]), focused, 1_000)
            .len(),
        1
    );

    tracker.on_window_shown();
    assert_eq!(tracker.active_thread_id(), Some("t1"));

    let m2 = sample_thread(
        "t1",
        "An",
        false,
        vec![sample_msg("1011", "An", "Tin sau khi mở lại", false)],
    );
    assert!(tracker
        .handle_event_at(&CoreEvent::WsMessagesReceived(vec![m2]), focused, 1_001)
        .is_empty());
}

#[test]
fn set_active_thread_while_hidden_updates_suspended_target_for_restore() {
    let mut tracker = DesktopNotificationTracker::new();
    tracker.set_active_thread(Some("t1".into()));
    tracker.on_window_hidden();

    tracker.set_active_thread(Some("  t2  ".into()));
    assert_eq!(tracker.active_thread_id(), None);

    tracker.on_window_shown();
    assert_eq!(tracker.active_thread_id(), Some("t2"));

    tracker.on_window_hidden();
    tracker.set_active_thread(None);
    assert_eq!(tracker.active_thread_id(), None);

    tracker.on_window_shown();
    assert_eq!(tracker.active_thread_id(), None);
}

#[test]
fn session_reset_while_hidden_clears_active_and_suspended_thread_ids() {
    let stale_focused = WindowFocusState {
        visible: true,
        minimized: false,
        focused: true,
    };
    let reset_events = [
        CoreEvent::LoggedOut,
        CoreEvent::AccountSwitched {
            uin: "222".into(),
            name: "B".into(),
            contact_aliases: HashMap::new(),
            avatar: None,
            threads: Vec::new(),
        },
        CoreEvent::LocalDataWiped,
        CoreEvent::SessionExpired("expired".into()),
    ];

    for (idx, reset_ev) in reset_events.iter().enumerate() {
        let mut tracker = DesktopNotificationTracker::new();
        tracker.set_active_thread(Some("t1".into()));
        tracker.on_window_hidden();

        let _ = tracker.handle_event_at(reset_ev, stale_focused, 1_000 + idx as i64);
        assert_eq!(tracker.active_thread_id(), None);

        tracker.set_active_thread(Some("t_new".into()));
        assert_eq!(tracker.active_thread_id(), None);

        let msg = sample_thread(
            "t_new",
            "An",
            false,
            vec![sample_msg(
                &format!("102{idx}"),
                "An",
                "Still hidden",
                false,
            )],
        );
        assert_eq!(
            tracker
                .handle_event_at(
                    &CoreEvent::WsMessagesReceived(vec![msg]),
                    stale_focused,
                    2_000 + idx as i64
                )
                .len(),
            1
        );

        tracker.on_window_shown();
        assert_eq!(tracker.active_thread_id(), Some("t_new"));
    }

    for (idx, reset_ev) in reset_events.iter().enumerate() {
        let mut tracker = DesktopNotificationTracker::new();
        tracker.set_active_thread(Some("t1".into()));
        tracker.on_window_hidden();

        let _ = tracker.handle_event_at(reset_ev, stale_focused, 3_000 + idx as i64);
        tracker.on_window_shown();
        assert_eq!(tracker.active_thread_id(), None);
    }
}

#[test]
fn settings_updated_event_toggles_notification_show_avatar() {
    let mut tracker = DesktopNotificationTracker::new();
    let unfocused = WindowFocusState::default();
    assert!(tracker.show_avatar_enabled());

    let disabled = AppSettings {
        enable_notifications: true,
        notification_show_avatar: false,
        ..AppSettings::default()
    };
    let _ = tracker.handle_event_at(&CoreEvent::SettingsUpdated(disabled), unfocused, 1_000);
    assert!(!tracker.show_avatar_enabled());

    let t1 = Thread {
        id: "u_ava_live".into(),
        name: "Alice".into(),
        avatar: Some("https://s120-ava-talk.zdn.vn/live.jpg".into()),
        messages: vec![sample_msg("1030", "Alice", "No avatar", false)],
        ..Default::default()
    };
    let notes = tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), unfocused, 1_001);
    assert_eq!(notes.len(), 1);
    assert!(!notes[0].show_avatar);
    assert!(notes[0].avatar_url.is_none());

    let enabled = AppSettings {
        enable_notifications: true,
        notification_show_avatar: true,
        ..AppSettings::default()
    };
    let _ = tracker.handle_event_at(&CoreEvent::SettingsUpdated(enabled), unfocused, 1_002);
    assert!(tracker.show_avatar_enabled());
}

#[test]
fn window_hidden_still_suppresses_muted_hidden_and_disabled_notifications() {
    let mut tracker = DesktopNotificationTracker::new();
    let mut settings = AppSettings {
        enable_notifications: true,
        ..AppSettings::default()
    };
    settings.muted_threads.insert("t_muted".into(), 2_000);
    settings.hidden_threads.insert("t_hidden".into());
    tracker.apply_settings_at(&settings, 1_000);

    tracker.set_active_thread(Some("t_active".into()));
    tracker.on_window_hidden();

    let stale_focused = WindowFocusState {
        visible: true,
        minimized: false,
        focused: true,
    };

    let muted = sample_thread(
        "t_muted",
        "Muted",
        false,
        vec![sample_msg("2001", "Muted", "Should stay muted", false)],
    );
    let hidden = sample_thread(
        "t_hidden",
        "Hidden",
        false,
        vec![sample_msg("2002", "Hidden", "Should stay hidden", false)],
    );
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![muted, hidden]),
            stale_focused,
            1_500,
        )
        .is_empty());

    let disabled = AppSettings {
        enable_notifications: false,
        ..settings
    };
    let _ = tracker.handle_event_at(&CoreEvent::SettingsUpdated(disabled), stale_focused, 1_501);
    let active_msg = sample_thread(
        "t_active",
        "An",
        false,
        vec![sample_msg(
            "2003",
            "An",
            "Notifications disabled globally",
            false,
        )],
    );
    assert!(tracker
        .handle_event_at(
            &CoreEvent::WsMessagesReceived(vec![active_msg]),
            stale_focused,
            1_502,
        )
        .is_empty());
}

#[test]
fn is_relevant_event_filters_irrelevant_bulk_and_telemetry_events() {
    assert!(DesktopNotificationTracker::is_relevant_event(
        &CoreEvent::LoggedOut
    ));
    assert!(DesktopNotificationTracker::is_relevant_event(
        &CoreEvent::WsMessagesReceived(Vec::new())
    ));
    assert!(DesktopNotificationTracker::is_relevant_event(
        &CoreEvent::ThreadsUpdated(Vec::new())
    ));
    assert!(DesktopNotificationTracker::is_relevant_event(
        &CoreEvent::SettingsUpdated(AppSettings::default())
    ));
    assert!(!DesktopNotificationTracker::is_relevant_event(
        &CoreEvent::TypingStatusReceived {
            thread_id: "u1".to_string(),
            sender_id: "u1".to_string(),
            is_group: false,
            is_typing: true,
        }
    ));
    assert!(!DesktopNotificationTracker::is_relevant_event(
        &CoreEvent::StickerImageReady {
            key: "stk_1".to_string(),
            path: "/tmp/s.webp".to_string(),
        }
    ));
    assert!(!DesktopNotificationTracker::is_relevant_event(
        &CoreEvent::StickerStoreLoaded(Vec::new())
    ));
}
