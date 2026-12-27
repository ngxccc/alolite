use std::collections::{HashSet, VecDeque};

use alolite_common::clock;
use alolite_core::core::events::{CallPhase, CoreEvent};
use alolite_core::core::settings::AppSettings;
use alolite_protocol::messaging::model::MessageKind;
use alolite_protocol::messaging::{ChatMessage, Thread};

use super::{
    DesktopNotification, DesktopNotificationTracker, NotificationActionTarget, NotificationKind,
    WindowFocusState, MAX_PREVIEW_CHARS, MAX_SEEN_KEYS,
};
use crate::state::thread_policy::ThreadPolicyState;

impl Default for DesktopNotificationTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopNotificationTracker {
    pub fn new() -> Self {
        Self {
            enable_notifications: true,
            play_notification_sound: false,
            notification_show_avatar: true,
            policy: ThreadPolicyState::new(),
            active_thread_id: None,
            window_hidden: false,
            suspended_active_thread_id: None,
            seen_keys: HashSet::new(),
            seen_order: VecDeque::new(),
            active_incoming_call_peer: None,
        }
    }

    pub fn apply_settings(&mut self, settings: &AppSettings) {
        self.apply_settings_at(settings, clock::unix_now());
    }

    pub fn apply_settings_at(&mut self, settings: &AppSettings, now_unix: i64) {
        self.enable_notifications = settings.enable_notifications;
        self.play_notification_sound = settings.play_notification_sound;
        self.notification_show_avatar = settings.notification_show_avatar;
        self.policy.apply_settings_at(settings, now_unix);
    }

    pub fn seed_from_snapshot(&mut self, threads: &[Thread], settings: &AppSettings) {
        self.enable_notifications = settings.enable_notifications;
        self.play_notification_sound = settings.play_notification_sound;
        self.notification_show_avatar = settings.notification_show_avatar;
        self.policy.seed_from_snapshot(threads, settings);
    }

    pub fn set_active_thread(&mut self, thread_id: Option<String>) {
        let next = thread_id
            .map(|id| id.trim().to_string())
            .filter(|id| !id.is_empty());
        if self.window_hidden {
            self.suspended_active_thread_id = next;
            self.active_thread_id = None;
        } else {
            self.active_thread_id = next;
            self.suspended_active_thread_id = None;
        }
    }

    pub fn on_window_hidden(&mut self) {
        self.window_hidden = true;
        if let Some(id) = self.active_thread_id.take() {
            self.suspended_active_thread_id = Some(id);
        }
    }

    pub fn is_window_hidden(&self) -> bool {
        self.window_hidden
    }

    pub fn on_window_shown(&mut self) {
        self.window_hidden = false;
        if self.active_thread_id.is_none() {
            self.active_thread_id = self.suspended_active_thread_id.take();
        } else {
            self.suspended_active_thread_id = None;
        }
    }

    #[allow(dead_code, reason = "used by unit tests")]
    pub fn active_thread_id(&self) -> Option<&str> {
        self.active_thread_id.as_deref()
    }

    #[allow(dead_code, reason = "used by unit tests")]
    pub fn notifications_enabled(&self) -> bool {
        self.enable_notifications
    }

    #[allow(dead_code, reason = "used by unit tests")]
    pub fn play_sound_enabled(&self) -> bool {
        self.play_notification_sound
    }

    #[allow(dead_code, reason = "used by unit tests")]
    pub fn show_avatar_enabled(&self) -> bool {
        self.notification_show_avatar
    }

    pub fn handle_event(
        &mut self,
        event: &CoreEvent,
        focus: WindowFocusState,
    ) -> Vec<DesktopNotification> {
        self.handle_event_at(event, focus, clock::unix_now())
    }

    /// Returns `true` only for `CoreEvent` variants that affect `ThreadPolicy`,
    /// notification suppression/dedup, dismissal, or desktop toast emission.
    #[must_use]
    pub fn is_relevant_event(event: &CoreEvent) -> bool {
        matches!(
            event,
            CoreEvent::SettingsUpdated(_)
                | CoreEvent::LoggedOut
                | CoreEvent::LocalDataWiped
                | CoreEvent::SessionExpired(_)
                | CoreEvent::AccountSwitched { .. }
                | CoreEvent::WsMessagesReceived(_)
                | CoreEvent::CallStateChanged { .. }
                | CoreEvent::ThreadReadStateChanged { .. }
                | CoreEvent::ThreadsUpdated(_)
                | CoreEvent::PhoneSyncFinished { .. }
                | CoreEvent::ThreadDeleted { .. }
                | CoreEvent::MuteSnapshotSynced(_)
                | CoreEvent::MuteEventsReceived(_)
        )
    }

    pub fn handle_event_at(
        &mut self,
        event: &CoreEvent,
        focus: WindowFocusState,
        now_unix: i64,
    ) -> Vec<DesktopNotification> {
        self.policy.apply_event_at(event, now_unix);
        match event {
            CoreEvent::SettingsUpdated(settings) => {
                self.enable_notifications = settings.enable_notifications;
                self.play_notification_sound = settings.play_notification_sound;
                self.notification_show_avatar = settings.notification_show_avatar;
                Vec::new()
            }
            CoreEvent::LoggedOut
            | CoreEvent::LocalDataWiped
            | CoreEvent::SessionExpired(_)
            | CoreEvent::AccountSwitched { .. } => {
                self.clear_session_state();
                Vec::new()
            }
            CoreEvent::WsMessagesReceived(threads) => {
                self.collect_ws_message_notifications(threads, focus, now_unix)
            }
            CoreEvent::CallStateChanged {
                phase: CallPhase::IncomingRinging,
                call_id,
                peer_id,
                peer_name,
                is_incoming: true,
                is_video,
                ..
            } => self
                .build_incoming_call_notification(
                    *call_id,
                    peer_id.as_deref().unwrap_or_default(),
                    peer_name.as_deref().unwrap_or_default(),
                    *is_video,
                    focus,
                    now_unix,
                )
                .into_iter()
                .collect(),
            CoreEvent::CallStateChanged { .. } => {
                self.active_incoming_call_peer = None;
                Vec::new()
            }
            CoreEvent::ThreadReadStateChanged {
                thread_id,
                last_seen_id,
                marked_unread: false,
            } => {
                if let Some(id) = last_seen_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let _ = self.mark_seen(format!("msg:{thread_id}:{id}"));
                }
                Vec::new()
            }
            CoreEvent::ThreadReadStateChanged {
                marked_unread: true,
                ..
            } => Vec::new(),
            _ => Vec::new(),
        }
    }

    fn clear_session_state(&mut self) {
        self.active_thread_id = None;
        self.suspended_active_thread_id = None;
        self.seen_keys.clear();
        self.seen_order.clear();
        self.active_incoming_call_peer = None;
    }

    fn is_thread_suppressed(
        &self,
        thread_id: &str,
        focus: WindowFocusState,
        now_unix: i64,
    ) -> bool {
        if !self.enable_notifications {
            return true;
        }
        if self.policy.is_hidden(thread_id) || self.policy.is_muted_at(thread_id, now_unix) {
            return true;
        }
        if self.window_hidden {
            return false;
        }
        focus.is_actively_focused()
            && !thread_id.is_empty()
            && self.active_thread_id.as_deref() == Some(thread_id)
    }

    fn mark_seen(&mut self, key: String) -> bool {
        if !self.seen_keys.insert(key.clone()) {
            return false;
        }
        self.seen_order.push_back(key);
        while self.seen_order.len() > MAX_SEEN_KEYS {
            if let Some(oldest) = self.seen_order.pop_front() {
                self.seen_keys.remove(&oldest);
            }
        }
        true
    }

    fn collect_ws_message_notifications(
        &mut self,
        threads: &[Thread],
        focus: WindowFocusState,
        now_unix: i64,
    ) -> Vec<DesktopNotification> {
        let mut out = Vec::new();
        for thread in threads {
            if thread.messages.is_empty() {
                continue;
            }
            if self.is_thread_suppressed(&thread.id, focus, now_unix) {
                for msg in &thread.messages {
                    if is_notifiable_message(msg) {
                        let _ = self.mark_seen(message_dedup_key(&thread.id, msg));
                    }
                }
                continue;
            }

            let mut eligible: Vec<(&ChatMessage, String)> = Vec::new();
            for msg in &thread.messages {
                if !is_notifiable_message(msg) {
                    continue;
                }
                let key = message_dedup_key(&thread.id, msg);
                if self.mark_seen(key.clone()) {
                    eligible.push((msg, key));
                }
            }
            let Some((latest_msg, dedup_key)) = eligible.last() else {
                continue;
            };
            let cached_name = self.policy.thread_name(&thread.id);
            let title = format_message_title(thread, cached_name, latest_msg);
            let base_body = format_message_body(thread.is_group, latest_msg);
            let body = if eligible.len() > 1 {
                format!("({} tin nhắn mới) {base_body}", eligible.len())
            } else {
                base_body
            };
            let avatar_url = if self.notification_show_avatar {
                thread
                    .avatar
                    .as_deref()
                    .or_else(|| self.policy.thread_avatar(&thread.id))
                    .map(str::trim)
                    .filter(|url| !url.is_empty())
                    .map(str::to_string)
            } else {
                None
            };
            out.push(DesktopNotification {
                dedup_key: dedup_key.clone(),
                kind: NotificationKind::Message,
                title,
                body,
                play_sound: self.play_notification_sound,
                show_avatar: self.notification_show_avatar,
                avatar_url,
                target: NotificationActionTarget {
                    thread_id: thread.id.clone(),
                    is_group: thread.is_group,
                },
            });
        }
        out
    }

    fn build_incoming_call_notification(
        &mut self,
        call_id: Option<u32>,
        peer_id: &str,
        peer_name: &str,
        is_video: bool,
        focus: WindowFocusState,
        now_unix: i64,
    ) -> Option<DesktopNotification> {
        if self.is_thread_suppressed(peer_id, focus, now_unix) {
            return None;
        }
        let dedup_key = match call_id {
            Some(id) if id != 0 => {
                let key = format!("call:{id}");
                if !self.mark_seen(key.clone())
                    || self.active_incoming_call_peer.as_deref() == Some(peer_id)
                {
                    return None;
                }
                self.active_incoming_call_peer = Some(peer_id.to_string());
                key
            }
            _ => {
                if self.active_incoming_call_peer.as_deref() == Some(peer_id) {
                    return None;
                }
                self.active_incoming_call_peer = Some(peer_id.to_string());
                format!("call:ringing:{peer_id}")
            }
        };
        let cached_name = self
            .policy
            .thread_name(peer_id)
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let title = if !peer_name.trim().is_empty() {
            peer_name.trim().to_string()
        } else if let Some(name) = cached_name {
            name.to_string()
        } else {
            "Cuộc gọi đến".to_string()
        };
        let avatar_url = if self.notification_show_avatar {
            self.policy
                .thread_avatar(peer_id)
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        Some(DesktopNotification {
            dedup_key,
            kind: NotificationKind::IncomingCall,
            title,
            body: if is_video {
                "Cuộc gọi video đến".to_string()
            } else {
                "Cuộc gọi thoại đến".to_string()
            },
            play_sound: self.play_notification_sound,
            show_avatar: self.notification_show_avatar,
            avatar_url,
            target: NotificationActionTarget {
                thread_id: peer_id.to_string(),
                is_group: false,
            },
        })
    }
}

pub(super) fn is_notifiable_message(msg: &ChatMessage) -> bool {
    !msg.is_outgoing
        && !msg.is_recalled_message()
        && !matches!(
            msg.kind,
            MessageKind::Delete | MessageKind::Recall | MessageKind::System
        )
}

fn message_dedup_key(thread_id: &str, msg: &ChatMessage) -> String {
    let trimmed_id = msg.id.trim();
    if !trimmed_id.is_empty() {
        format!("msg:{thread_id}:{trimmed_id}")
    } else {
        format!("msg:{thread_id}:{}:{}", msg.ts, msg.text.len())
    }
}

fn format_message_title(thread: &Thread, cached_name: Option<&str>, msg: &ChatMessage) -> String {
    if !thread.name.trim().is_empty() {
        return thread.name.trim().to_string();
    }
    if let Some(name) = cached_name.map(str::trim).filter(|n| !n.is_empty()) {
        return name.to_string();
    }
    if !msg.sender.trim().is_empty() {
        return msg.sender.trim().to_string();
    }
    if thread.is_group {
        "Nhóm".to_string()
    } else {
        "Tin nhắn mới".to_string()
    }
}

fn format_message_body(is_group: bool, msg: &ChatMessage) -> String {
    let preview = format_message_preview(msg);
    if is_group && !msg.sender.trim().is_empty() {
        format!("{}: {preview}", msg.sender.trim())
    } else {
        preview
    }
}

pub fn format_message_preview(msg: &ChatMessage) -> String {
    let normalized: String = msg.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !normalized.is_empty() {
        return alolite_common::truncate_chars(&normalized, MAX_PREVIEW_CHARS);
    }
    match msg.kind {
        MessageKind::Photo => "[Hình ảnh]".to_string(),
        MessageKind::Video => "[Video]".to_string(),
        MessageKind::Voice => "[Tin nhắn thoại]".to_string(),
        MessageKind::Sticker => "[Nhãn dán]".to_string(),
        MessageKind::Gif => "[GIF]".to_string(),
        MessageKind::File => "[Tệp đính kèm]".to_string(),
        MessageKind::Link => msg
            .link_title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(
                || "[Liên kết]".to_string(),
                |title| alolite_common::truncate_chars(title, MAX_PREVIEW_CHARS),
            ),
        MessageKind::Location => "[Vị trí]".to_string(),
        MessageKind::Contact => "[Danh thiếp]".to_string(),
        MessageKind::Call => "[Cuộc gọi]".to_string(),
        MessageKind::Poll => "[Bình chọn]".to_string(),
        _ => "Tin nhắn mới".to_string(),
    }
}
