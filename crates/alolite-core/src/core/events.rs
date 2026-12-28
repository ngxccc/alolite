use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::core::ipc::{BusinessEvent, UpdateDownloadPhase};
use crate::core::settings::AppSettings;
use alolite_common::error::{CoreErrorCode, CoreErrorReason};
use alolite_protocol::auth::login::CaptchaChallenge;
use alolite_protocol::auth::QrLogin;
use alolite_protocol::business::{QuickMessagesSnapshot, ServerAutoReplySnapshot};
use alolite_protocol::messaging::unread::MuteControlEvent;
use alolite_protocol::messaging::{
    ChatMessage, ConversationLabelsSnapshot, DeliveryState, GifCategory, GifItem, LinkMetadata,
    PollDetail, PollRealtimeUpdate, StickerItem, StickerPackInfo, Thread,
};
use alolite_protocol::social::{FriendshipStatus, IncomingFriendRequest, PhoneLookupResult};
use alolite_protocol::sync::PhoneSyncStage;
use alolite_protocol::{
    BoardTopic, OneOnOneReminder, PersonalTodo, PinnedTopicEntry, ReminderResponses,
};
use alolite_services::native_notifications::{AuthorizationStatus, NotificationError};
use alolite_services::updater::UpdateCheckResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum CallPhase {
    Idle,
    OutgoingRinging,
    IncomingRinging,
    Connecting,
    Active,
    Ending,
}

/// Single-source-of-truth schema generating `CoreEvent`, `CoreEventDto`,
/// `From<CoreEvent> for CoreEventDto`, and `CoreEvent::should_forward_to_frontend`.
/// Supports `struct`, `tuple`, `unit`, `wrap`, `host` (CoreEvent-only), and `adapt` variants.
macro_rules! define_core_events {
    // Base case: emit both enums, `From<CoreEvent> for CoreEventDto`, and `should_forward_to_frontend`.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:pat),* $(,)?]
        rest: []
    ) => {
        #[derive(Debug, Clone)]
        pub enum CoreEvent {
            $($core)*
        }

        #[derive(Debug, Clone, Serialize)]
        #[cfg_attr(feature = "typegen", derive(specta::Type))]
        #[serde(tag = "type", content = "payload")]
        pub enum CoreEventDto {
            $($dto)*
        }

        impl From<CoreEvent> for CoreEventDto {
            fn from(ev: CoreEvent) -> Self {
                match ev {
                    $($from)*
                }
            }
        }

        impl CoreEvent {
            /// Returns `false` for desktop-internal events that should not be re-emitted to the webview.
            pub fn should_forward_to_frontend(&self) -> bool {
                !matches!(self, $($host)|*)
            }
        }
    };

    // 1:1 struct variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            struct $name:ident {
                $( $(#[dto($dto_meta:meta)])* $field:ident : $ty:ty ),* $(,)?
            } $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name { $($field: $ty,)* },
            ]
            dto: [
                $($dto)*
                $name {
                    $(
                        $(#[$dto_meta])*
                        $field: $ty,
                    )*
                },
            ]
            from: [
                $($from)*
                CoreEvent::$name { $($field),* } => Self::$name { $($field),* },
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // 1:1 tuple variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            tuple $name:ident($ty:ty) $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($ty),
            ]
            dto: [
                $($dto)*
                $name($ty),
            ]
            from: [
                $($from)*
                CoreEvent::$name(value) => Self::$name(value),
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // 1:1 unit variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            unit $name:ident $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name,
            ]
            dto: [
                $($dto)*
                $name,
            ]
            from: [
                $($from)*
                CoreEvent::$name => Self::$name,
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // Tuple on CoreEvent -> single-field struct on CoreEventDto.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            wrap $name:ident($ty:ty) => $field:ident $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($ty),
            ]
            dto: [
                $($dto)*
                $name { $field: $ty },
            ]
            from: [
                $($from)*
                CoreEvent::$name($field) => Self::$name { $field },
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // Host-internal tuple variant (CoreEvent only).
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            host $name:ident($ty:ty) => |$bind:ident| $fallback:expr $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($ty),
            ]
            dto: [$($dto)*]
            from: [
                $($from)*
                CoreEvent::$name($bind) => $fallback,
            ]
            host: [$($host)* Self::$name(_),]
            rest: [$($($rest)*)?]
        );
    };

    // Host-internal struct variant (CoreEvent only).
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            host $name:ident {
                $($field:ident : $ty:ty),* $(,)?
            } => $fallback:expr $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name { $($field: $ty,)* },
            ]
            dto: [$($dto)*]
            from: [
                $($from)*
                CoreEvent::$name { .. } => $fallback,
            ]
            host: [$($host)* Self::$name { .. },]
            rest: [$($($rest)*)?]
        );
    };

    // Adapting struct variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            adapt $name:ident {
                core { $($cf:ident : $cty:ty),* $(,)? }
                dto { $( $(#[$dmeta:meta])* $df:ident : $dty:ty ),* $(,)? }
                from |$($bind:ident),*| => $body:expr
            } $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name { $($cf: $cty,)* },
            ]
            dto: [
                $($dto)*
                $name {
                    $(
                        $(#[$dmeta])*
                        $df: $dty,
                    )*
                },
            ]
            from: [
                $($from)*
                CoreEvent::$name { $($bind),* } => $body,
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    // Adapting tuple variant.
    (@munch
        core: [$($core:tt)*]
        dto: [$($dto:tt)*]
        from: [$($from:tt)*]
        host: [$($host:tt)*]
        rest: [
            $(#[doc = $doc:expr])*
            adapt $name:ident($cty:ty) {
                dto { $( $(#[$dmeta:meta])* $df:ident : $dty:ty ),* $(,)? }
                from |$bind:ident| => $body:expr
            } $(, $($rest:tt)*)?
        ]
    ) => {
        define_core_events!(@munch
            core: [
                $($core)*
                $(#[doc = $doc])*
                $name($cty),
            ]
            dto: [
                $($dto)*
                $name {
                    $(
                        $(#[$dmeta])*
                        $df: $dty,
                    )*
                },
            ]
            from: [
                $($from)*
                CoreEvent::$name($bind) => $body,
            ]
            host: [$($host)*]
            rest: [$($($rest)*)?]
        );
    };

    ($($tokens:tt)*) => {
        define_core_events!(@munch
            core: []
            dto: []
            from: []
            host: []
            rest: [$($tokens)*]
        );
    };
}

define_core_events! {
    adapt NotificationAuthorization {
        core {
            request_id: u64,
            result: Result<AuthorizationStatus, NotificationError>,
        }
        dto {
            request_id: u64,
            ok: bool,
            status_label: Option<String>,
            error: Option<String>,
        }
        from |request_id, result| => match result {
            Ok(status) => Self::NotificationAuthorization {
                request_id,
                ok: true,
                status_label: Some(status.label().to_string()),
                error: None,
            },
            Err(e) => Self::NotificationAuthorization {
                request_id,
                ok: false,
                status_label: None,
                error: Some(e.to_string()),
            },
        }
    },
    adapt QrReady {
        core {
            qr_login: QrLogin,
            qr_image: CoreImageData,
        }
        dto {
            qr_token: String,
            qr_url: String,
            qr_data_url: String,
        }
        from |qr_login, qr_image| => Self::QrReady {
            qr_token: qr_login.token_id.clone(),
            qr_url: qr_login.payload().unwrap_or_default().to_string(),
            qr_data_url: qr_image.to_png_data_url().unwrap_or_default(),
        }
    },
    struct QrScanned {
        name: String,
        avatar: Option<String>,
    },
    struct QrExpired {
        message: String,
        reason: AuthFailureReason,
    },
    struct LoginSuccess {
        name: String,
        uin: String,
        avatar: Option<String>,
    },
    adapt LoginFailed(String) {
        dto {
            message: String,
            reason: AuthFailureReason,
        }
        from |message| => {
            let reason = AuthFailureReason::classify(&message);
            Self::LoginFailed { message, reason }
        }
    },
    tuple CaptchaRequired(CaptchaChallenge),
    wrap ThreadsUpdated(Vec<Thread>) => threads,
    /// Live incoming messages received over WebSocket (desktop notification trigger only).
    host WsMessagesReceived(Vec<Thread>) => |threads| Self::ThreadsUpdated { threads },
    struct TypingStatusReceived {
        thread_id: String,
        sender_id: String,
        is_group: bool,
        is_typing: bool,
    },
    struct MessageDeliveryUpdated {
        thread_id: String,
        msg_id: String,
        delivery: DeliveryState,
        seen_uids: Vec<String>,
        delivered_uids: Vec<String>,
    },
    /// Host-internal read/unread state change emitted on `send_seen`, `mark_thread_unread`,
    /// or `mark_thread_read_local` so desktop tray and notification trackers stay in sync.
    host ThreadReadStateChanged {
        thread_id: String,
        last_seen_id: Option<String>,
        marked_unread: bool,
    } => Self::ThreadsUpdated {
        threads: Vec::new(),
    },
    struct MessageSent {
        client_message_id: String,
        thread_id: String,
        text: String,
        msg_id: String,
    },
    struct StickerSent {
        client_message_id: String,
        thread_id: String,
        msg_id: String,
        sticker_id: u64,
        cate_id: u64,
        sticker_type: u32,
    },
    struct GifSent {
        client_message_id: String,
        thread_id: String,
        msg_id: String,
        gif: GifItem,
    },
    struct AttachmentSent {
        thread_id: String,
        msg: ChatMessage,
    },
    struct CallHistoryRecorded {
        thread_id: String,
        msg: ChatMessage,
    },
    struct StickerImageReady {
        key: String,
        path: String,
    },
    wrap StickerStoreLoaded(Vec<StickerPackInfo>) => packs,
    wrap OwnedStickerPacksLoaded(Vec<StickerPackInfo>) => packs,
    struct StickerPackItemsLoaded {
        cate_id: u64,
        name: String,
        items: Vec<StickerItem>,
    },
    struct StickerDetailLoaded {
        item: StickerItem,
    },
    struct StickerDetailFailed {
        sticker_id: u64,
    },
    struct StickerSearchResults {
        keyword: String,
        items: Vec<StickerItem>,
    },
    struct StickerSuggestKeywordsLoaded {
        keywords: Vec<String>,
        max_words: u32,
    },
    struct ComposerStickerSuggestions {
        keyword: String,
        items: Vec<StickerItem>,
    },
    struct TrendingGifsLoaded {
        items: Vec<GifItem>,
        offset: u32,
        has_more: bool,
        error: Option<String>,
    },
    struct GifSearchResults {
        keyword: String,
        items: Vec<GifItem>,
        offset: u32,
        has_more: bool,
        error: Option<String>,
    },
    struct GifCategoriesLoaded {
        categories: Vec<GifCategory>,
        error: Option<String>,
    },
    struct GifCategoryItemsLoaded {
        cate_id: u64,
        items: Vec<GifItem>,
        offset: u32,
        has_more: bool,
        error: Option<String>,
    },
    wrap LinkPreviewReady(LinkMetadata) => meta,
    wrap PhoneLookupSuccess(PhoneLookupResult) => profile,
    struct PhoneLookupFailed {
        error: String,
        #[dto(serde(default, skip_serializing_if = "Option::is_none"))]
        reason: Option<CoreErrorReason>,
        #[dto(serde(default, skip_serializing_if = "Option::is_none"))]
        params: Option<BTreeMap<String, String>>,
    },
    struct FriendStatusChecked {
        user_id: String,
        status: FriendshipStatus,
        online: Option<(bool, String)>,
    },
    tuple FriendRequestsLoaded(Vec<IncomingFriendRequest>),
    wrap ContactAliasesSynced(HashMap<String, String>) => aliases,
    wrap ConversationLabelsSynced(ConversationLabelsSnapshot) => snapshot,
    wrap ServerAutoReplyRulesSynced(ServerAutoReplySnapshot) => snapshot,
    tuple Business(BusinessEvent),
    wrap QuickMessagesSynced(QuickMessagesSnapshot) => snapshot,
    struct QuoteSent {
        client_message_id: String,
        thread_id: String,
        text: String,
        msg_id: String,
        quoted: ChatMessage,
    },
    struct Reacted {
        thread_id: String,
        msg_id: String,
        ts: i64,
        reaction: String,
    },
    struct ReactFailed {
        thread_id: String,
        msg_id: String,
        ts: i64,
        reaction: String,
    },
    struct ThreadDeleted {
        thread_id: String,
        aliases: Vec<String>,
    },
    struct MessageDeleted {
        thread_id: String,
        msg_id: String,
        ts: i64,
    },
    struct MessageRecalled {
        thread_id: String,
        msg_id: String,
        ts: i64,
    },
    adapt SendFailed {
        core {
            thread_id: String,
            text: String,
            error: String,
            reason: Option<CoreErrorReason>,
            params: Option<BTreeMap<String, String>>,
        }
        dto {
            thread_id: String,
            text: String,
            error: String,
            code: CoreErrorCode,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            reason: Option<CoreErrorReason>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            params: Option<BTreeMap<String, String>>,
        }
        from |thread_id, text, error, reason, params| => {
            let code = CoreErrorCode::classify(&error);
            Self::SendFailed {
                thread_id,
                text,
                error,
                code,
                reason,
                params,
            }
        }
    },
    adapt SessionExpired(String) {
        dto {
            message: String,
            code: CoreErrorCode,
        }
        from |message| => Self::SessionExpired {
            message,
            code: CoreErrorCode::NotLoggedIn,
        }
    },
    adapt SessionUnreachable(String) {
        dto {
            message: String,
            code: CoreErrorCode,
        }
        from |message| => {
            let code = CoreErrorCode::classify(&message);
            Self::SessionUnreachable { message, code }
        }
    },
    unit LocalDataWiped,
    unit AppDataReset,
    adapt StatusUpdate(String) {
        dto {
            message: String,
            code: Option<CoreErrorCode>,
        }
        from |message| => {
            let code = CoreErrorCode::classify_optional(&message);
            Self::StatusUpdate { message, code }
        }
    },
    struct RefreshFinished {
        threads: usize,
        messages: usize,
        errors: Vec<String>,
        manual: bool,
    },
    struct SyncFinished {
        added: usize,
        errors: Vec<String>,
        cancelled: bool,
    },
    adapt UpdateCheckFinished {
        core {
            result: Result<UpdateCheckResult, String>,
            silent: bool,
        }
        dto {
            silent: bool,
            ok: bool,
            info: Option<UpdateCheckResult>,
            error: Option<String>,
        }
        from |result, silent| => match result {
            Ok(info) => Self::UpdateCheckFinished {
                silent,
                ok: true,
                info: Some(info),
                error: None,
            },
            Err(error) => Self::UpdateCheckFinished {
                silent,
                ok: false,
                info: None,
                error: Some(error),
            },
        }
    },
    struct UpdateDownloadStatus {
        downloading: bool,
        message: String,
        phase: UpdateDownloadPhase,
    },
    struct UpdateDownloadProgress {
        downloaded: u64,
        total: u64,
    },
    wrap UpdateAppliedAndRestarting(String) => version,
    wrap MuteSnapshotSynced(HashMap<String, i64>) => muted_threads,
    wrap MuteEventsReceived(Vec<MuteControlEvent>) => events,
    wrap SettingsUpdated(AppSettings) => settings,
    struct PhoneSyncProgress {
        progress: f32,
        status: String,
        stage: PhoneSyncStage,
    },
    adapt PhoneSyncFinished {
        core {
            threads: Vec<Thread>,
            added: usize,
            active_threads: usize,
            cancelled: bool,
            error: Option<String>,
            reason: Option<CoreErrorReason>,
            params: Option<BTreeMap<String, String>>,
        }
        dto {
            threads: Vec<Thread>,
            added: usize,
            active_threads: usize,
            cancelled: bool,
            error: Option<String>,
            code: Option<CoreErrorCode>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            reason: Option<CoreErrorReason>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            params: Option<BTreeMap<String, String>>,
        }
        from |threads, added, active_threads, cancelled, error, reason, params| => {
            let code = error.as_deref().map(CoreErrorCode::classify);
            Self::PhoneSyncFinished {
                threads,
                added,
                active_threads,
                cancelled,
                error,
                code,
                reason,
                params,
            }
        }
    },
    adapt FileDownloaded {
        core {
            result: Result<(String, String), String>,
            reason: Option<CoreErrorReason>,
            params: Option<BTreeMap<String, String>>,
        }
        dto {
            ok: bool,
            file_name: Option<String>,
            path: Option<String>,
            error: Option<String>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            reason: Option<CoreErrorReason>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            params: Option<BTreeMap<String, String>>,
        }
        from |result, reason, params| => match result {
            Ok((file_name, path)) => Self::FileDownloaded {
                ok: true,
                file_name: Some(file_name),
                path: Some(path),
                error: None,
                reason: None,
                params: None,
            },
            Err(error) => Self::FileDownloaded {
                ok: false,
                file_name: None,
                path: None,
                error: Some(error),
                reason,
                params,
            },
        }
    },
    unit LoggedOut,
    wrap HistoryReachedStart(String) => thread_id,
    struct ThreadHistoryPageLoaded {
        thread_id: String,
        has_more_local: bool,
        next_before_ts: Option<i64>,
        next_before_msg_id: Option<String>,
    },
    struct AccountSwitched {
        uin: String,
        name: String,
        avatar: Option<String>,
        threads: Vec<Thread>,
        contact_aliases: HashMap<String, String>,
    },
    struct CallStateChanged {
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
        is_screen_sharing: bool,
        peer_muted: bool,
        started_at_ms: Option<i64>,
        end_reason: Option<String>,
    },
    struct CallAudioLevels {
        mic_level: u8,
        speaker_level: u8,
        mic_gain_pct: u8,
        speaker_gain_pct: u8,
    },
    struct PollCreated {
        poll: PollDetail,
    },
    struct PollDetailLoaded {
        poll: PollDetail,
    },
    struct PollUpdated {
        poll: PollDetail,
    },
    struct PollRealtimeUpdated {
        update: PollRealtimeUpdate,
    },
    struct PollLocked {
        poll_id: i64,
    },
    struct PollShared {
        poll_id: i64,
    },
    struct PollActionFailed {
        action: String,
        poll_id: Option<i64>,
        error: String,
        #[dto(serde(default, skip_serializing_if = "Option::is_none"))]
        reason: Option<CoreErrorReason>,
        #[dto(serde(default, skip_serializing_if = "Option::is_none"))]
        params: Option<BTreeMap<String, String>>,
    },
    struct GroupBoardLoaded {
        thread_id: String,
        topics: Vec<BoardTopic>,
        pinned_topics: Vec<PinnedTopicEntry>,
        board_version: i64,
        total_count: u32,
    },
    struct GroupRemindersLoaded {
        thread_id: String,
        reminders: Vec<BoardTopic>,
    },
    struct ReminderResponsesLoaded {
        responses: ReminderResponses,
    },
    struct OneOnOneRemindersLoaded {
        thread_id: String,
        reminders: Vec<OneOnOneReminder>,
    },
    struct PersonalTodosLoaded {
        todos: Vec<PersonalTodo>,
        scroll_id: String,
        feature_disabled: bool,
    },
    struct BoardActionFailed {
        action: String,
        scope_id: Option<String>,
        error: String,
        #[dto(serde(default, skip_serializing_if = "Option::is_none"))]
        reason: Option<CoreErrorReason>,
        #[dto(serde(default, skip_serializing_if = "Option::is_none"))]
        params: Option<BTreeMap<String, String>>,
    },
}

impl CoreEvent {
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
    pub fn into_dto(self) -> Option<CoreEventDto> {
        self.should_forward_to_frontend()
            .then(|| CoreEventDto::from(self))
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
}
