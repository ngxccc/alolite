//! Platform-independent desktop notification policy, deduplication, and formatting.

use std::collections::{HashSet, VecDeque};

use alolite_core::clock;
use alolite_core::core::events::{CallPhase, CoreEvent};
use alolite_core::core::settings::AppSettings;
use alolite_core::protocol::messaging::model::MessageKind;
use alolite_core::protocol::messaging::{ChatMessage, Thread};

use crate::state::thread_policy::ThreadPolicyState;

const MAX_SEEN_KEYS: usize = 512;
const MAX_PREVIEW_CHARS: usize = 140;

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
                ..
            } => self
                .build_incoming_call_notification(
                    *call_id,
                    peer_id.as_deref().unwrap_or_default(),
                    peer_name.as_deref().unwrap_or_default(),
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
        focus: WindowFocusState,
        now_unix: i64,
    ) -> Option<DesktopNotification> {
        if self.is_thread_suppressed(peer_id, focus, now_unix) {
            return None;
        }
        let dedup_key = match call_id {
            Some(id) if id != 0 => {
                let key = format!("call:{id}");
                if !self.mark_seen(key.clone()) {
                    return None;
                }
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
            body: "Cuộc gọi thoại đến".to_string(),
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

fn is_notifiable_message(msg: &ChatMessage) -> bool {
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
        return truncate_chars(&normalized, MAX_PREVIEW_CHARS);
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
                |title| truncate_chars(title, MAX_PREVIEW_CHARS),
            ),
        MessageKind::Location => "[Vị trí]".to_string(),
        MessageKind::Contact => "[Danh thiếp]".to_string(),
        MessageKind::Call => "[Cuộc gọi]".to_string(),
        MessageKind::Poll => "[Bình chọn]".to_string(),
        _ => "Tin nhắn mới".to_string(),
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

/// Synthesizes a short, soft two-note PCM16 mono 44.1 kHz WAV chime for desktop
/// notification playback on Linux compositors whose notification daemon ignores
/// the `org.freedesktop.Notifications` `sound-name` D-Bus hint.
#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "used on Linux notification chime playback and in unit tests"
    )
)]
#[must_use]
pub fn synthesize_notification_chime_wav() -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    const DURATION_SECS: f32 = 0.28;
    const NUM_SAMPLES: usize = (SAMPLE_RATE as f32 * DURATION_SECS) as usize;
    const DATA_BYTES: u32 = (NUM_SAMPLES * 2) as u32;
    const RIFF_SIZE: u32 = 36 + DATA_BYTES;

    let mut wav = Vec::with_capacity(44 + DATA_BYTES as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&RIFF_SIZE.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&DATA_BYTES.to_le_bytes());

    let notes: [(f32, f32, f32); 2] = [(1046.50, 0.00, 0.14), (1318.51, 0.09, 0.19)];
    let two_pi = std::f32::consts::TAU;
    for i in 0..NUM_SAMPLES {
        let t = i as f32 / SAMPLE_RATE as f32;
        let mut sample = 0.0f32;
        for &(freq, start, dur) in &notes {
            if t >= start && t < start + dur {
                let local = t - start;
                let attack = (local / 0.008).min(1.0);
                let decay = (-local * 14.0).exp();
                sample += (two_pi * freq * local).sin() * attack * decay * 0.22;
            }
        }
        let clamped = sample.clamp(-0.95, 0.95);
        let pcm = (clamped * f32::from(i16::MAX)) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

/// Ensures the synthesized notification chime WAV exists in `dir` and returns its path.
#[cfg(target_os = "linux")]
pub async fn ensure_notification_chime_wav_file(
    dir: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join("alolite-notification-chime.wav");
    tokio::fs::write(&path, synthesize_notification_chime_wav()).await?;
    Ok(path)
}

const NOTIFICATION_APP_ICON_BYTES: &[u8] = include_bytes!("../../../../assets/app_icon.png");
const NOTIFICATION_AVATAR_MAX_DOWNLOAD_BYTES: usize = 2 * 1024 * 1024;
const NOTIFICATION_AVATAR_MAX_REDIRECTS: usize = 5;
const NOTIFICATION_AVATARS_MAX_BYTES: u64 = 32 * 1024 * 1024;
const NOTIFICATION_AVATARS_MAX_FILES: usize = 512;
const NOTIFICATION_AVATARS_PRUNE_INTERVAL: u64 = 32;
const NOTIFICATION_STALE_TMP_AGE: std::time::Duration = std::time::Duration::from_secs(300);

static NOTIFICATION_AVATAR_WRITE_COUNT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Escapes Pango/HTML markup metacharacters (`&`, `<`, `>`) for Freedesktop D-Bus notification
/// bodies so untrusted message text cannot inject tags or trigger daemon XML parse failures.
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub fn escape_freedesktop_notification_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn notification_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= NOTIFICATION_AVATAR_MAX_REDIRECTS {
                return attempt.stop();
            }
            if alolite_core::services::media_pipeline::validate_media_url(attempt.url().as_str())
                .is_err()
            {
                return attempt.error("blocked redirect target");
            }
            attempt.follow()
        });
        reqwest::Client::builder()
            .redirect(policy)
            .timeout(std::time::Duration::from_millis(1500))
            .build()
            .unwrap_or_else(|_err| reqwest::Client::new())
    })
}

#[cfg(any(target_os = "linux", test))]
pub const LINUX_REVERSE_DNS_APP_ID: &str = "io.github.ngxccc.alolite";

async fn write_app_icon_if_stale(path: &std::path::Path) -> std::io::Result<()> {
    let up_to_date = tokio::fs::metadata(path)
        .await
        .is_ok_and(|meta| meta.is_file() && meta.len() == NOTIFICATION_APP_ICON_BYTES.len() as u64);
    if !up_to_date {
        let write_path = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            alolite_core::common::data_dir::ensure_parent_dir(&write_path)
                .map_err(|err| std::io::Error::other(err.to_string()))?;
            alolite_core::common::data_dir::write_private_atomic(
                &write_path,
                NOTIFICATION_APP_ICON_BYTES,
            )
            .map_err(|err| std::io::Error::other(err.to_string()))
        })
        .await
        .map_err(|err| std::io::Error::other(err.to_string()))??;
    }
    Ok(())
}

/// Ensures the AloLite notification app icon PNG exists in `dir` with private permissions and
/// atomic writes, and returns its path.
pub async fn ensure_notification_app_icon_file(
    dir: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    let path = dir.join("alolite-notification-icon.png");
    write_app_icon_if_stale(&path).await?;
    Ok(path)
}

/// Resolves the Linux XDG data home directory, ignoring empty or relative `XDG_DATA_HOME` values
/// per the XDG Base Directory Specification.
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub fn resolve_linux_xdg_data_home(
    xdg_data_home: Option<&str>,
    home: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    if let Some(trimmed) = xdg_data_home.map(str::trim).filter(|s| !s.is_empty()) {
        if trimmed.starts_with('/') {
            return Some(std::path::PathBuf::from(trimmed));
        }
    }
    home.filter(|h| !h.is_empty())
        .map(|h| std::path::PathBuf::from(h).join(".local/share"))
}

/// Returns the deduplicated Linux hicolor icon names to install for `desktop_entry`.
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub fn linux_hicolor_icon_names(desktop_entry: &str) -> Vec<&str> {
    let mut names = vec![desktop_entry];
    if desktop_entry != LINUX_REVERSE_DNS_APP_ID {
        names.push(LINUX_REVERSE_DNS_APP_ID);
    }
    names
}

/// Ensures `xdg_data_home/icons/hicolor/256x256/apps/<icon_name>.png` exists with atomic writes
/// for Linux D-Bus notification daemons, such as Quickshell/Qt, that resolve `app_icon` via the
/// XDG icon theme.
#[cfg(any(target_os = "linux", test))]
pub async fn ensure_linux_hicolor_app_icon(
    xdg_data_home: &std::path::Path,
    icon_name: &str,
) -> std::io::Result<std::path::PathBuf> {
    let trimmed = icon_name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid linux hicolor icon name",
        ));
    }
    let path = xdg_data_home
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join(format!("{trimmed}.png"));
    write_app_icon_if_stale(&path).await?;
    Ok(path)
}

/// Decodes a local notification icon or avatar file into a D-Bus `notify_rust::Image` with bounded
/// decode dimensions and allocation limits. Intended to run on a blocking worker thread.
#[cfg(target_os = "linux")]
pub fn load_dbus_image_data_blocking(path: &std::path::Path) -> Result<notify_rust::Image, String> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|err| format!("open image failed: {err}"))?
        .with_guessed_format()
        .map_err(|err| format!("guess image format failed: {err}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|err| format!("decode image failed: {err}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let width = i32::try_from(w).map_err(|err| format!("image width overflow: {err}"))?;
    let height = i32::try_from(h).map_err(|err| format!("image height overflow: {err}"))?;
    notify_rust::Image::from_rgba(width, height, img.into_raw())
        .map_err(|err| format!("build D-Bus image data failed: {err}"))
}

#[must_use]
pub fn cached_notification_avatar_path(
    dir: &std::path::Path,
    avatar_url: &str,
) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    let hash = alolite_core::common::hex_lower(&Sha256::digest(avatar_url.as_bytes()));
    let short = hash.get(..16).unwrap_or("0000000000000000");
    dir.join("notification-avatars")
        .join(format!("ava_{short}.png"))
}

fn safe_rendered_avatar_cache_path(
    rendered_media_dir: &std::path::Path,
    thread_id: &str,
) -> std::path::PathBuf {
    let stem = alolite_core::common::data_dir::safe_media_cache_stem(&format!("ava_{thread_id}"));
    rendered_media_dir.join(format!("{stem}.png"))
}

async fn prune_notification_avatars_with_limits(
    cache_dir: &std::path::Path,
    max_bytes: u64,
    max_files: usize,
    stale_tmp_age: std::time::Duration,
) {
    let Ok(mut entries) = tokio::fs::read_dir(cache_dir).await else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut png_files: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total_bytes: u64 = 0;

    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let Ok(meta) = entry.metadata().await else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if name_str.starts_with(".session-tmp") || name_str.ends_with(".tmp") {
            if now
                .duration_since(modified)
                .is_ok_and(|age| age >= stale_tmp_age)
            {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort stale notification avatar temp cleanup"
                )]
                let _ = tokio::fs::remove_file(&path).await;
            }
            continue;
        }
        if name_str.ends_with(".png") {
            let size = meta.len();
            total_bytes = total_bytes.saturating_add(size);
            png_files.push((path, size, modified));
        }
    }

    if total_bytes <= max_bytes && png_files.len() <= max_files {
        return;
    }

    png_files.sort_by_key(|(_, _, modified)| *modified);
    let mut remaining_files = png_files.len();
    for (path, size, _) in png_files {
        if total_bytes <= max_bytes && remaining_files <= max_files {
            break;
        }
        if tokio::fs::remove_file(&path).await.is_ok() {
            total_bytes = total_bytes.saturating_sub(size);
            remaining_files = remaining_files.saturating_sub(1);
        }
    }
}

async fn maybe_prune_notification_avatars(cache_dir: &std::path::Path) {
    let count = NOTIFICATION_AVATAR_WRITE_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if count.is_multiple_of(NOTIFICATION_AVATARS_PRUNE_INTERVAL) {
        prune_notification_avatars_with_limits(
            cache_dir,
            NOTIFICATION_AVATARS_MAX_BYTES,
            NOTIFICATION_AVATARS_MAX_FILES,
            NOTIFICATION_STALE_TMP_AGE,
        )
        .await;
    }
}

fn encode_notification_avatar_png(bytes: &[u8], dest: &std::path::Path) -> bool {
    let dyn_img = match alolite_core::services::thumbnail::decode_bounded_image(bytes) {
        Ok(img) => img,
        Err(err) => {
            alolite_core::logger::log_tag(
                "notifications",
                alolite_core::logger::LogLevel::Debug,
                &format!("rejected notification avatar image: {err:?}"),
            );
            return false;
        }
    };
    let rgba = dyn_img.to_rgba8();
    let side = rgba.width().min(rgba.height()).max(1);
    let x0 = (rgba.width() - side) / 2;
    let y0 = (rgba.height() - side) / 2;
    let cropped = image::imageops::crop_imm(&rgba, x0, y0, side, side).to_image();
    let resized = if side != 128 {
        image::imageops::resize(&cropped, 128, 128, image::imageops::FilterType::Triangle)
    } else {
        cropped
    };

    let mut png_bytes = Vec::new();
    if let Err(err) = image::DynamicImage::ImageRgba8(resized).write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    ) {
        alolite_core::logger::log_tag(
            "notifications",
            alolite_core::logger::LogLevel::Warn,
            &format!("failed to encode notification avatar png: {err}"),
        );
        return false;
    }

    if let Err(err) = alolite_core::common::data_dir::ensure_parent_dir(dest) {
        alolite_core::logger::log_tag(
            "notifications",
            alolite_core::logger::LogLevel::Warn,
            &format!("failed to prepare notification avatar dir: {err}"),
        );
        return false;
    }
    if let Err(err) = alolite_core::common::data_dir::write_private_atomic(dest, &png_bytes) {
        alolite_core::logger::log_tag(
            "notifications",
            alolite_core::logger::LogLevel::Warn,
            &format!(
                "failed to write notification avatar {}: {err}",
                dest.display()
            ),
        );
        return false;
    }
    true
}

async fn is_existing_file(path: &std::path::Path) -> bool {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || owned.is_file())
        .await
        .unwrap_or(false)
}

/// Resolves a local sender/thread avatar PNG path when `show_avatar` is enabled.
/// Returns `None` if disabled or no cached/fetched avatar is available.
pub async fn prepare_notification_avatar_file(
    icon_cache_dir: &std::path::Path,
    rendered_media_cache_dir: Option<&std::path::Path>,
    thread_id: &str,
    avatar_url: Option<&str>,
    show_avatar: bool,
) -> Option<std::path::PathBuf> {
    if !show_avatar {
        return None;
    }

    let trimmed_url = avatar_url
        .map(str::trim)
        .filter(|u| !u.is_empty() && !u.ends_with("/default"));

    // 1. Prefer URL-keyed notification avatar cache when an HTTP(S) avatar URL is provided so
    //    updated contact avatars are reflected immediately without serving stale thread PNGs.
    if let Some(raw_url) = trimmed_url {
        if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
            let cached = cached_notification_avatar_path(icon_cache_dir, raw_url);
            if is_existing_file(&cached).await {
                return Some(cached);
            }
        }
    }

    // 2. Reuse the UI's sanitized rendered avatar cache (`stickers_cache/v2/ava_<safe>.png`).
    if let Some(rendered_dir) = rendered_media_cache_dir {
        let rendered_ava = safe_rendered_avatar_cache_path(rendered_dir, thread_id);
        if is_existing_file(&rendered_ava).await {
            return Some(rendered_ava);
        }
    }

    // 3. Fetch remote HTTP(S) avatars through SSRF validation, bounded streaming, and pixel-bomb
    //    limits. Local filesystem paths in `avatar_url` are intentionally rejected.
    if let Some(raw_url) = trimmed_url {
        if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
            let fetch_url = alolite_core::protocol::messaging::attachments::jxl_to_jpg_url(raw_url);
            if let Err(err) = alolite_core::services::media_pipeline::validate_media_url(&fetch_url)
            {
                alolite_core::logger::log_tag(
                    "notifications",
                    alolite_core::logger::LogLevel::Warn,
                    &format!("blocked unsafe notification avatar url: {err:?}"),
                );
                return None;
            }
            let cached = cached_notification_avatar_path(icon_cache_dir, raw_url);
            let resp = match notification_http_client().get(&fetch_url).send().await {
                Ok(resp) => resp,
                Err(err) => {
                    alolite_core::logger::log_tag(
                        "notifications",
                        alolite_core::logger::LogLevel::Debug,
                        &format!("notification avatar fetch failed: {err}"),
                    );
                    return None;
                }
            };
            let raw_vec = match alolite_core::services::media_resources::read_bounded_response(
                resp,
                NOTIFICATION_AVATAR_MAX_DOWNLOAD_BYTES,
            )
            .await
            {
                Ok(bytes) => bytes,
                Err(err) => {
                    alolite_core::logger::log_tag(
                        "notifications",
                        alolite_core::logger::LogLevel::Debug,
                        &format!("notification avatar download rejected: {err:?}"),
                    );
                    return None;
                }
            };
            let dest = cached.clone();
            match tokio::task::spawn_blocking(move || {
                encode_notification_avatar_png(&raw_vec, &dest)
            })
            .await
            {
                Ok(true) => {
                    if let Some(parent) = cached.parent() {
                        maybe_prune_notification_avatars(parent).await;
                    }
                    return Some(cached);
                }
                Ok(false) => {}
                Err(err) => {
                    alolite_core::logger::log_tag(
                        "notifications",
                        alolite_core::logger::LogLevel::Warn,
                        &format!("notification avatar encode task failed: {err}"),
                    );
                }
            }
        }
    }
    None
}

/// Resolves the best local icon PNG path for an OS notification:
/// 1. Cached or fetched sender/thread avatar when `show_avatar` is enabled.
/// 2. Embedded AloLite app icon (`alolite-notification-icon.png`) as fallback.
#[cfg(any(not(target_os = "linux"), test))]
pub async fn prepare_notification_icon_file(
    icon_cache_dir: &std::path::Path,
    rendered_media_cache_dir: Option<&std::path::Path>,
    thread_id: &str,
    avatar_url: Option<&str>,
    show_avatar: bool,
) -> Option<std::path::PathBuf> {
    if let Some(avatar) = prepare_notification_avatar_file(
        icon_cache_dir,
        rendered_media_cache_dir,
        thread_id,
        avatar_url,
        show_avatar,
    )
    .await
    {
        return Some(avatar);
    }

    match ensure_notification_app_icon_file(icon_cache_dir).await {
        Ok(path) => Some(path),
        Err(err) => {
            alolite_core::logger::log_tag(
                "notifications",
                alolite_core::logger::LogLevel::Debug,
                &format!("prepare notification app icon failed: {err}"),
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use alolite_core::protocol::messaging::unread::MuteControlEvent;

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
        let notes =
            tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), unfocused, 1_000);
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
        let notes =
            tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t2]), focused, 1_000);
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
        let notes =
            tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), focused, 1_000);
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
        let notes =
            tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t3]), unfocused, 1_000);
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

        let traversal = prepare_notification_avatar_file(
            dir.path(),
            Some(&rendered_dir),
            "/../secret",
            None,
            true,
        )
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
        let notes =
            tracker.handle_event_at(&CoreEvent::WsMessagesReceived(vec![t1]), unfocused, 1_001);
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
        let _ =
            tracker.handle_event_at(&CoreEvent::SettingsUpdated(disabled), stale_focused, 1_501);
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
}
