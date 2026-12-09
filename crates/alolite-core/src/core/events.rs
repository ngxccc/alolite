use crate::protocol::{
    BoardTopic, OneOnOneReminder, PersonalTodo, PinnedTopicEntry, ReminderResponses,
};
use std::collections::HashMap;

use serde::Serialize;

use crate::core::settings::AppSettings;
use crate::protocol::auth::login::CaptchaChallenge;
use crate::protocol::auth::QrLogin;
use crate::protocol::messaging::unread::MuteControlEvent;
use crate::protocol::messaging::{
    ChatMessage, ConversationLabelsSnapshot, GifCategory, GifItem, LinkMetadata, PollDetail,
    PollRealtimeUpdate, StickerItem, StickerPackInfo, Thread,
};
use crate::protocol::social::{FriendshipStatus, IncomingFriendRequest, PhoneLookupResult};
use crate::services::native_notifications::{AuthorizationStatus, NotificationError};
use crate::services::updater::UpdateCheckResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AuthFailureReason {
    Rejected,
    Expired,
    InvalidCredentials,
    CaptchaRequired,
    Network,
    Protocol,
    Unknown,
}

impl AuthFailureReason {
    pub fn classify(msg: &str) -> Self {
        let lower = msg.to_ascii_lowercase();
        if lower.contains("reject") || lower.contains("18010") || lower.contains("-13") {
            Self::Rejected
        } else if lower.contains("expired") {
            Self::Expired
        } else if lower.contains("captcha") {
            Self::CaptchaRequired
        } else if lower.contains("password") || lower.contains("invalid credential") {
            Self::InvalidCredentials
        } else if lower.contains("network")
            || lower.contains("timeout")
            || lower.contains("timed out")
            || lower.contains("connect")
            || lower.contains("dns")
        {
            Self::Network
        } else if lower.contains("server error") || lower.contains("http ") {
            Self::Protocol
        } else {
            Self::Unknown
        }
    }
}

#[derive(Debug, Clone)]
pub struct CoreImageData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl CoreImageData {
    pub fn to_png_data_url(&self) -> Option<String> {
        use base64::Engine as _;
        use image::ImageEncoder as _;

        if self.width == 0 || self.height == 0 || self.rgba.is_empty() {
            return None;
        }
        let mut png_bytes = Vec::with_capacity((self.width * self.height) as usize);
        let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
        encoder
            .write_image(
                &self.rgba,
                self.width,
                self.height,
                image::ExtendedColorType::Rgba8,
            )
            .ok()?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
        Some(format!("data:image/png;base64,{b64}"))
    }
}
pub trait CoreEventSink: Send + Sync + 'static {
    fn emit(&self, event: CoreEvent);

    /// Returns `true` for headless hosts (`--mcp` / `--api-only`) that must never
    /// auto-answer calls or open local audio devices (`EDGE-5`).
    fn is_headless(&self) -> bool {
        false
    }
}

pub struct NoopEventSink;

impl CoreEventSink for NoopEventSink {
    fn emit(&self, _event: CoreEvent) {}

    fn is_headless(&self) -> bool {
        true
    }
}

/// Single active 1-1 ZRTC audio call lifecycle phase (`INV-7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum CallPhase {
    Idle,
    OutgoingRinging,
    IncomingRinging,
    Connecting,
    Active,
    Ending,
}

#[derive(Debug, Clone)]
pub enum CoreEvent {
    NotificationAuthorization {
        request_id: u64,
        result: Result<AuthorizationStatus, NotificationError>,
    },
    QrReady {
        qr_login: QrLogin,
        qr_image: CoreImageData,
    },
    QrScanned {
        name: String,
        avatar: Option<String>,
    },
    QrExpired {
        message: String,
        reason: AuthFailureReason,
    },
    LoginSuccess {
        name: String,
        uin: String,
        avatar: Option<String>,
    },
    LoginFailed(String),
    CaptchaRequired(CaptchaChallenge),
    ThreadsUpdated(Vec<Thread>),
    /// Live incoming messages received over WebSocket (desktop notification trigger only).
    WsMessagesReceived(Vec<Thread>),
    TypingStatusReceived {
        thread_id: String,
        sender_id: String,
        is_group: bool,
        is_typing: bool,
    },
    MessageDeliveryUpdated {
        thread_id: String,
        msg_id: String,
        delivery: crate::protocol::messaging::DeliveryState,
        seen_uids: Vec<String>,
        delivered_uids: Vec<String>,
    },
    /// Host-internal read/unread state change emitted on `send_seen`, `mark_thread_unread`,
    /// or `mark_thread_read_local` so desktop tray and notification trackers stay in sync.
    ThreadReadStateChanged {
        thread_id: String,
        last_seen_id: Option<String>,
        marked_unread: bool,
    },
    MessageSent {
        client_message_id: String,
        thread_id: String,
        text: String,
        msg_id: String,
    },
    StickerSent {
        client_message_id: String,
        thread_id: String,
        msg_id: String,
        sticker_id: u64,
        cate_id: u64,
        sticker_type: u32,
    },
    GifSent {
        client_message_id: String,
        thread_id: String,
        msg_id: String,
        gif: GifItem,
    },
    AttachmentSent {
        thread_id: String,
        msg: ChatMessage,
    },
    CallHistoryRecorded {
        thread_id: String,
        msg: ChatMessage,
    },
    StickerImageReady {
        key: String,
        path: String,
    },
    StickerStoreLoaded(Vec<StickerPackInfo>),
    OwnedStickerPacksLoaded(Vec<StickerPackInfo>),
    StickerPackItemsLoaded {
        cate_id: u64,
        name: String,
        items: Vec<StickerItem>,
    },
    StickerDetailLoaded {
        item: StickerItem,
    },
    StickerDetailFailed {
        sticker_id: u64,
    },
    StickerSearchResults {
        keyword: String,
        items: Vec<StickerItem>,
    },
    StickerSuggestKeywordsLoaded {
        keywords: Vec<String>,
        max_words: u32,
    },
    ComposerStickerSuggestions {
        keyword: String,
        items: Vec<StickerItem>,
    },
    TrendingGifsLoaded {
        items: Vec<GifItem>,
        offset: u32,
        has_more: bool,
        error: Option<String>,
    },
    GifSearchResults {
        keyword: String,
        items: Vec<GifItem>,
        offset: u32,
        has_more: bool,
        error: Option<String>,
    },
    GifCategoriesLoaded {
        categories: Vec<GifCategory>,
        error: Option<String>,
    },
    GifCategoryItemsLoaded {
        cate_id: u64,
        items: Vec<GifItem>,
        offset: u32,
        has_more: bool,
        error: Option<String>,
    },
    LinkPreviewReady(LinkMetadata),
    PhoneLookupSuccess(PhoneLookupResult),
    PhoneLookupFailed {
        error: String,
        reason: Option<crate::common::error::CoreErrorReason>,
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    FriendStatusChecked {
        user_id: String,
        status: FriendshipStatus,
        online: Option<(bool, String)>,
    },
    FriendRequestsLoaded(Vec<IncomingFriendRequest>),
    ContactAliasesSynced(HashMap<String, String>),
    ConversationLabelsSynced(ConversationLabelsSnapshot),
    ServerAutoReplyRulesSynced(crate::protocol::business::ServerAutoReplySnapshot),
    Business(crate::core::ipc::BusinessEvent),
    QuickMessagesSynced(crate::protocol::business::QuickMessagesSnapshot),
    QuoteSent {
        client_message_id: String,
        thread_id: String,
        text: String,
        msg_id: String,
        quoted: ChatMessage,
    },
    Reacted {
        thread_id: String,
        msg_id: String,
        ts: i64,
        reaction: String,
    },
    ReactFailed {
        thread_id: String,
        msg_id: String,
        ts: i64,
        reaction: String,
    },
    ThreadDeleted {
        thread_id: String,
        aliases: Vec<String>,
    },
    MessageDeleted {
        thread_id: String,
        msg_id: String,
        ts: i64,
    },
    MessageRecalled {
        thread_id: String,
        msg_id: String,
        ts: i64,
    },
    SendFailed {
        thread_id: String,
        text: String,
        error: String,
        reason: Option<crate::common::error::CoreErrorReason>,
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    SessionExpired(String),
    SessionUnreachable(String),
    LocalDataWiped,
    AppDataReset,
    StatusUpdate(String),
    RefreshFinished {
        threads: usize,
        messages: usize,
        errors: Vec<String>,
        manual: bool,
    },
    SyncFinished {
        added: usize,
        errors: Vec<String>,
        cancelled: bool,
    },
    UpdateCheckFinished {
        result: Result<UpdateCheckResult, String>,
        silent: bool,
    },
    UpdateDownloadStatus {
        downloading: bool,
        message: String,
        phase: crate::core::ipc::UpdateDownloadPhase,
    },
    UpdateDownloadProgress {
        downloaded: u64,
        total: u64,
    },
    UpdateAppliedAndRestarting(String),
    MuteSnapshotSynced(HashMap<String, i64>),
    MuteEventsReceived(Vec<MuteControlEvent>),
    SettingsUpdated(AppSettings),
    PhoneSyncProgress {
        progress: f32,
        stage: crate::protocol::sync::PhoneSyncStage,
        status: String,
    },
    PhoneSyncFinished {
        threads: Vec<Thread>,
        added: usize,
        active_threads: usize,
        cancelled: bool,
        error: Option<String>,
        reason: Option<crate::common::error::CoreErrorReason>,
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    FileDownloaded {
        result: Result<(String, String), String>,
        reason: Option<crate::common::error::CoreErrorReason>,
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    LoggedOut,
    HistoryReachedStart(String),
    ThreadHistoryPageLoaded {
        thread_id: String,
        has_more_local: bool,
        next_before_ts: Option<i64>,
        next_before_msg_id: Option<String>,
    },
    AccountSwitched {
        uin: String,
        name: String,
        avatar: Option<String>,
        threads: Vec<Thread>,
        contact_aliases: HashMap<String, String>,
    },
    CallStateChanged {
        phase: CallPhase,
        call_id: Option<u32>,
        peer_id: Option<String>,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
        is_incoming: bool,
        is_muted: bool,
        is_held: bool,
        is_video: bool,
        is_camera_enabled: bool,
        peer_muted: bool,
        started_at_ms: Option<i64>,
        end_reason: Option<String>,
    },
    CallVideoFrame {
        is_local: bool,
        width: u32,
        height: u32,
        rgba_b64: String,
    },
    CallAudioLevels {
        mic_level: u8,
        speaker_level: u8,
        mic_gain_pct: u8,
        speaker_gain_pct: u8,
    },
    PollCreated {
        poll: PollDetail,
    },
    PollDetailLoaded {
        poll: PollDetail,
    },
    PollUpdated {
        poll: PollDetail,
    },
    PollRealtimeUpdated {
        update: PollRealtimeUpdate,
    },
    PollLocked {
        poll_id: i64,
    },
    PollShared {
        poll_id: i64,
    },
    PollActionFailed {
        action: String,
        poll_id: Option<i64>,
        error: String,
        reason: Option<crate::common::error::CoreErrorReason>,
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    GroupBoardLoaded {
        thread_id: String,
        topics: Vec<BoardTopic>,
        pinned_topics: Vec<PinnedTopicEntry>,
        board_version: i64,
        total_count: u32,
    },
    GroupRemindersLoaded {
        thread_id: String,
        reminders: Vec<BoardTopic>,
    },
    ReminderResponsesLoaded {
        responses: ReminderResponses,
    },
    OneOnOneRemindersLoaded {
        thread_id: String,
        reminders: Vec<OneOnOneReminder>,
    },
    PersonalTodosLoaded {
        todos: Vec<PersonalTodo>,
        scroll_id: String,
        feature_disabled: bool,
    },
    BoardActionFailed {
        action: String,
        scope_id: Option<String>,
        error: String,
        reason: Option<crate::common::error::CoreErrorReason>,
        params: Option<std::collections::BTreeMap<String, String>>,
    },
}

impl CoreEvent {
    /// Returns `false` for desktop-internal events that should not be re-emitted to the webview.
    pub fn should_forward_to_frontend(&self) -> bool {
        !matches!(
            self,
            Self::WsMessagesReceived(_) | Self::ThreadReadStateChanged { .. }
        )
    }

    /// Returns `true` only for events whose desktop handling requires querying OS window focus.
    pub fn needs_window_focus(&self) -> bool {
        matches!(
            self,
            Self::WsMessagesReceived(_)
                | Self::CallStateChanged {
                    phase: CallPhase::IncomingRinging,
                    is_incoming: true,
                    ..
                }
        )
    }

    /// Converts this event into a frontend DTO, returning `None` for host-internal events.
    pub fn into_dto(self) -> Option<crate::core::ipc::CoreEventDto> {
        self.should_forward_to_frontend()
            .then(|| crate::core::ipc::CoreEventDto::from(self))
    }
}

#[cfg(test)]
mod tests {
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
}
