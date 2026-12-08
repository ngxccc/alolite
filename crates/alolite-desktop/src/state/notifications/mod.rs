//! Platform-independent desktop notification policy, deduplication, and formatting.

mod assets;
#[cfg(test)]
mod tests;
mod tracker;

#[cfg(any(not(target_os = "linux"), test))]
pub use assets::prepare_notification_icon_file;
pub use assets::{
    cached_notification_avatar_path, ensure_notification_app_icon_file,
    prepare_notification_avatar_file, synthesize_notification_chime_wav,
};
#[cfg(any(target_os = "linux", test))]
pub use assets::{
    ensure_linux_hicolor_app_icon, escape_freedesktop_notification_markup,
    linux_hicolor_icon_names, resolve_linux_xdg_data_home, LINUX_REVERSE_DNS_APP_ID,
};
#[cfg(target_os = "linux")]
pub use assets::{ensure_notification_chime_wav_file, load_dbus_image_data_blocking};

pub(super) const MAX_SEEN_KEYS: usize = 512;
pub(super) const MAX_PREVIEW_CHARS: usize = 140;
pub use tracker::format_message_preview;

use std::collections::{HashSet, VecDeque};

use crate::state::thread_policy::ThreadPolicyState;

/// Snapshot of the desktop main window's visibility and focus state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowFocusState {
    pub visible: bool,
    pub minimized: bool,
    pub focused: bool,
}

impl WindowFocusState {
    /// Returns `true` only when the window is visible, not minimized, and currently focused.
    pub fn is_actively_focused(self) -> bool {
        self.visible && !self.minimized && self.focused
    }
}

/// Classification of a desktop OS notification.
#[allow(
    dead_code,
    reason = "inspected in unit tests and reserved for notification styling"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Message,
    IncomingCall,
}

/// Conversation target opened when the user clicks a desktop notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationActionTarget {
    pub thread_id: String,
    pub is_group: bool,
}

/// Ready-to-dispatch native OS notification payload produced by [`DesktopNotificationTracker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopNotification {
    #[allow(dead_code, reason = "inspected in unit tests and diagnostics")]
    pub dedup_key: String,
    #[allow(
        dead_code,
        reason = "inspected in unit tests and reserved for notification styling"
    )]
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub play_sound: bool,
    pub show_avatar: bool,
    pub avatar_url: Option<String>,
    pub target: NotificationActionTarget,
}

/// Stateful policy engine that converts live WebSocket message events and incoming call
/// events into OS notifications while enforcing suppression and deduplication rules.
#[derive(Debug, Clone)]
pub struct DesktopNotificationTracker {
    enable_notifications: bool,
    play_notification_sound: bool,
    notification_show_avatar: bool,
    policy: ThreadPolicyState,
    active_thread_id: Option<String>,
    window_hidden: bool,
    suspended_active_thread_id: Option<String>,
    seen_keys: HashSet<String>,
    seen_order: VecDeque<String>,
    active_incoming_call_peer: Option<String>,
}
