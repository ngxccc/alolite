use crate::protocol::{
    BoardTopic, ListGroupBoardRequest, OneOnOneReminder, PersonalTodo, PinnedTopicEntry,
    ReminderResponses, SaveGroupTopicRequest, SaveOneOnOneReminderRequest, SavePersonalTodoRequest,
    UpdateGroupPinsRequest,
};
use std::collections::HashMap;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use super::events::{CallPhase, CoreEvent};
use super::settings::AppSettings;
use crate::common::logger::{LogEntry, ScanFinding};
use crate::protocol::auth::login::CaptchaChallenge;
use crate::protocol::messaging::unread::MuteControlEvent;
use crate::protocol::messaging::{
    ChatMessage, ConversationLabelsSnapshot, CreatePollRequest, GifCategory, GifItem,
    GroupSettings, LinkMetadata, OutgoingMention, PollDetail, PollRealtimeUpdate, StickerItem,
    StickerPackInfo, Thread,
};
use crate::protocol::social::{FriendshipStatus, IncomingFriendRequest, PhoneLookupResult};
use crate::services::account_manager::AccountProfile;
use crate::services::updater::UpdateCheckResult;

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct PinnedPackMeta {
    pub cate_id: u64,
    pub name: String,
    pub items: Vec<StickerItem>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ImportSummaryDto {
    pub threads_imported: usize,
    pub messages_imported: usize,
    pub source_path: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct DevCryptoInfo {
    pub zpw_ver: &'static str,
    pub zpw_type: &'static str,
    pub cipher_algo: &'static str,
    pub sign_key_formula: &'static str,
    pub param_cipher_key_len: usize,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct DevDiagnosticsSnapshot {
    pub dev_mode: bool,
    pub logs: Vec<LogEntry>,
    pub findings: Vec<ScanFinding>,
    pub crypto: DevCryptoInfo,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CoreBootstrapSnapshot {
    pub app_version: &'static str,
    pub dev_mode: bool,
    pub logged_in: bool,
    pub uin: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub threads: Vec<Thread>,
    pub contact_aliases: HashMap<String, String>,
    pub conversation_labels: ConversationLabelsSnapshot,
    pub quick_messages: crate::protocol::business::QuickMessagesSnapshot,
    pub settings: AppSettings,
    pub saved_accounts: Vec<AccountProfile>,
    pub popular_stickers: Vec<StickerItem>,
    pub onion_stickers: Vec<StickerItem>,
    pub pinned_packs: Vec<PinnedPackMeta>,
    pub app_logo_data_url: String,
    pub active_db_path: String,
    pub sync_running: bool,
    pub phone_sync_running: bool,
    pub inline_video_supported: bool,
    pub inline_video_reason: Option<String>,
    pub voice_call_supported: bool,
    pub voice_call_reason: Option<String>,
}

fn encode_png_asset(bytes: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:image/png;base64,{b64}")
}

pub fn embedded_app_logo_data_url() -> String {
    encode_png_asset(include_bytes!("../../../../assets/app_icon.png"))
}

/// Probes host GStreamer elements so `WebKitWebProcess` never crashes on missing codecs.
pub fn detect_inline_video_support() -> (bool, Option<String>) {
    #[cfg(target_os = "linux")]
    {
        let has_element = |name: &str| -> Option<bool> {
            std::process::Command::new("gst-inspect-1.0")
                .args(["--exists", name])
                .status()
                .ok()
                .map(|st| st.success())
        };
        let has_so = |file: &str| -> bool {
            [
                "/usr/lib/gstreamer-1.0",
                "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
                "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
                "/usr/lib64/gstreamer-1.0",
            ]
            .iter()
            .any(|dir| std::path::Path::new(dir).join(file).exists())
        };
        let has_auto =
            has_element("autoaudiosink").unwrap_or_else(|| has_so("libgstautodetect.so"));
        let has_mp4 = has_element("qtdemux").unwrap_or_else(|| has_so("libgstisomp4.so"));
        if !has_auto || !has_mp4 {
            return (
                false,
                Some(
                    "Thiếu GStreamer (gst-plugins-base, gst-plugins-good, gst-libav) — hãy cài để phát video trực tiếp hoặc mở bằng trình phát ngoài."
                        .to_string(),
                ),
            );
        }
    }
    (true, None)
}
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "type", content = "payload")]
pub enum CoreEventDto {
    NotificationAuthorization {
        request_id: u64,
        ok: bool,
        status_label: Option<String>,
        error: Option<String>,
    },
    QrReady {
        qr_token: String,
        qr_url: String,
        qr_data_url: String,
    },
    QrScanned {
        name: String,
        avatar: Option<String>,
    },
    QrExpired {
        message: String,
        reason: crate::core::events::AuthFailureReason,
    },
    LoginSuccess {
        name: String,
        uin: String,
        avatar: Option<String>,
    },
    LoginFailed {
        message: String,
        reason: crate::core::events::AuthFailureReason,
    },
    CaptchaRequired(CaptchaChallenge),
    ThreadsUpdated {
        threads: Vec<Thread>,
    },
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
    StickerStoreLoaded {
        packs: Vec<StickerPackInfo>,
    },
    OwnedStickerPacksLoaded {
        packs: Vec<StickerPackInfo>,
    },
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
    LinkPreviewReady {
        meta: LinkMetadata,
    },
    PhoneLookupSuccess {
        profile: PhoneLookupResult,
    },
    PhoneLookupFailed {
        error: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<CoreErrorReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    FriendStatusChecked {
        user_id: String,
        status: FriendshipStatus,
        online: Option<(bool, String)>,
    },
    FriendRequestsLoaded(Vec<IncomingFriendRequest>),
    ContactAliasesSynced {
        aliases: HashMap<String, String>,
    },
    ConversationLabelsSynced {
        snapshot: ConversationLabelsSnapshot,
    },
    ServerAutoReplyRulesSynced {
        snapshot: crate::protocol::business::ServerAutoReplySnapshot,
    },
    Business(BusinessEvent),
    QuickMessagesSynced {
        snapshot: crate::protocol::business::QuickMessagesSnapshot,
    },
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
        code: CoreErrorCode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<CoreErrorReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    SessionExpired {
        message: String,
        code: CoreErrorCode,
    },
    SessionUnreachable {
        message: String,
        code: CoreErrorCode,
    },
    LocalDataWiped,
    StatusUpdate {
        message: String,
        code: Option<CoreErrorCode>,
    },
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
        silent: bool,
        ok: bool,
        info: Option<UpdateCheckResult>,
        error: Option<String>,
    },
    UpdateDownloadStatus {
        downloading: bool,
        message: String,
        phase: UpdateDownloadPhase,
    },
    UpdateDownloadProgress {
        downloaded: u64,
        total: u64,
    },
    UpdateAppliedAndRestarting {
        version: String,
    },
    MuteSnapshotSynced {
        muted_threads: HashMap<String, i64>,
    },
    MuteEventsReceived {
        events: Vec<MuteControlEvent>,
    },
    SettingsUpdated {
        settings: AppSettings,
    },
    PhoneSyncProgress {
        progress: f32,
        status: String,
        stage: crate::protocol::sync::PhoneSyncStage,
    },
    PhoneSyncFinished {
        threads: Vec<Thread>,
        added: usize,
        active_threads: usize,
        cancelled: bool,
        error: Option<String>,
        code: Option<CoreErrorCode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<CoreErrorReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    FileDownloaded {
        ok: bool,
        file_name: Option<String>,
        path: Option<String>,
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<CoreErrorReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<std::collections::BTreeMap<String, String>>,
    },
    LoggedOut,
    HistoryReachedStart {
        thread_id: String,
    },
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
        peer_muted: bool,
        started_at_ms: Option<i64>,
        end_reason: Option<String>,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<CoreErrorReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<CoreErrorReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<std::collections::BTreeMap<String, String>>,
    },
}

impl From<CoreEvent> for CoreEventDto {
    fn from(ev: CoreEvent) -> Self {
        match ev {
            CoreEvent::NotificationAuthorization { request_id, result } => match result {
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
            },
            CoreEvent::QrReady { qr_login, qr_image } => Self::QrReady {
                qr_token: qr_login.token_id.clone(),
                qr_url: qr_login.payload().unwrap_or_default().to_string(),
                qr_data_url: qr_image.to_png_data_url().unwrap_or_default(),
            },
            CoreEvent::QrScanned { name, avatar } => Self::QrScanned { name, avatar },
            CoreEvent::QrExpired { message, reason } => Self::QrExpired { message, reason },
            CoreEvent::LoginSuccess { name, uin, avatar } => {
                Self::LoginSuccess { name, uin, avatar }
            }
            CoreEvent::LoginFailed(message) => {
                let reason = crate::core::events::AuthFailureReason::classify(&message);
                Self::LoginFailed { message, reason }
            }
            CoreEvent::CaptchaRequired(challenge) => Self::CaptchaRequired(challenge),
            CoreEvent::TypingStatusReceived {
                thread_id,
                sender_id,
                is_group,
                is_typing,
            } => Self::TypingStatusReceived {
                thread_id,
                sender_id,
                is_group,
                is_typing,
            },
            CoreEvent::MessageDeliveryUpdated {
                thread_id,
                msg_id,
                delivery,
                seen_uids,
                delivered_uids,
            } => Self::MessageDeliveryUpdated {
                thread_id,
                msg_id,
                delivery,
                seen_uids,
                delivered_uids,
            },
            CoreEvent::ThreadsUpdated(threads) | CoreEvent::WsMessagesReceived(threads) => {
                Self::ThreadsUpdated { threads }
            }
            CoreEvent::ThreadReadStateChanged { .. } => Self::ThreadsUpdated {
                threads: Vec::new(),
            },
            CoreEvent::MessageSent {
                client_message_id,
                thread_id,
                text,
                msg_id,
            } => Self::MessageSent {
                client_message_id,
                thread_id,
                text,
                msg_id,
            },
            CoreEvent::StickerSent {
                client_message_id,
                thread_id,
                msg_id,
                sticker_id,
                cate_id,
                sticker_type,
            } => Self::StickerSent {
                client_message_id,
                thread_id,
                msg_id,
                sticker_id,
                cate_id,
                sticker_type,
            },
            CoreEvent::GifSent {
                client_message_id,
                thread_id,
                msg_id,
                gif,
            } => Self::GifSent {
                client_message_id,
                thread_id,
                msg_id,
                gif,
            },
            CoreEvent::AttachmentSent { thread_id, msg } => Self::AttachmentSent { thread_id, msg },
            CoreEvent::CallHistoryRecorded { thread_id, msg } => {
                Self::CallHistoryRecorded { thread_id, msg }
            }
            CoreEvent::StickerImageReady { key, path } => Self::StickerImageReady { key, path },
            CoreEvent::StickerStoreLoaded(packs) => Self::StickerStoreLoaded { packs },
            CoreEvent::OwnedStickerPacksLoaded(packs) => Self::OwnedStickerPacksLoaded { packs },
            CoreEvent::StickerPackItemsLoaded {
                cate_id,
                name,
                items,
            } => Self::StickerPackItemsLoaded {
                cate_id,
                name,
                items,
            },
            CoreEvent::StickerDetailLoaded { item } => Self::StickerDetailLoaded { item },
            CoreEvent::StickerDetailFailed { sticker_id } => {
                Self::StickerDetailFailed { sticker_id }
            }
            CoreEvent::StickerSearchResults { keyword, items } => {
                Self::StickerSearchResults { keyword, items }
            }
            CoreEvent::StickerSuggestKeywordsLoaded {
                keywords,
                max_words,
            } => Self::StickerSuggestKeywordsLoaded {
                keywords,
                max_words,
            },
            CoreEvent::ComposerStickerSuggestions { keyword, items } => {
                Self::ComposerStickerSuggestions { keyword, items }
            }
            CoreEvent::TrendingGifsLoaded {
                items,
                offset,
                has_more,
                error,
            } => Self::TrendingGifsLoaded {
                items,
                offset,
                has_more,
                error,
            },
            CoreEvent::GifSearchResults {
                keyword,
                items,
                offset,
                has_more,
                error,
            } => Self::GifSearchResults {
                keyword,
                items,
                offset,
                has_more,
                error,
            },
            CoreEvent::GifCategoriesLoaded { categories, error } => {
                Self::GifCategoriesLoaded { categories, error }
            }
            CoreEvent::GifCategoryItemsLoaded {
                cate_id,
                items,
                offset,
                has_more,
                error,
            } => Self::GifCategoryItemsLoaded {
                cate_id,
                items,
                offset,
                has_more,
                error,
            },
            CoreEvent::LinkPreviewReady(meta) => Self::LinkPreviewReady { meta },
            CoreEvent::PhoneLookupSuccess(profile) => Self::PhoneLookupSuccess { profile },
            CoreEvent::PhoneLookupFailed {
                error,
                reason,
                params,
            } => Self::PhoneLookupFailed {
                error,
                reason,
                params,
            },
            CoreEvent::FriendStatusChecked {
                user_id,
                status,
                online,
            } => Self::FriendStatusChecked {
                user_id,
                status,
                online,
            },
            CoreEvent::FriendRequestsLoaded(requests) => Self::FriendRequestsLoaded(requests),
            CoreEvent::ContactAliasesSynced(aliases) => Self::ContactAliasesSynced { aliases },
            CoreEvent::ConversationLabelsSynced(snapshot) => {
                Self::ConversationLabelsSynced { snapshot }
            }
            CoreEvent::ServerAutoReplyRulesSynced(snapshot) => {
                Self::ServerAutoReplyRulesSynced { snapshot }
            }
            CoreEvent::Business(event) => Self::Business(event),
            CoreEvent::QuickMessagesSynced(snapshot) => Self::QuickMessagesSynced { snapshot },
            CoreEvent::QuoteSent {
                client_message_id,
                thread_id,
                text,
                msg_id,
                quoted,
            } => Self::QuoteSent {
                client_message_id,
                thread_id,
                text,
                msg_id,
                quoted,
            },
            CoreEvent::Reacted {
                thread_id,
                msg_id,
                ts,
                reaction,
            } => Self::Reacted {
                thread_id,
                msg_id,
                ts,
                reaction,
            },
            CoreEvent::ReactFailed {
                thread_id,
                msg_id,
                ts,
                reaction,
            } => Self::ReactFailed {
                thread_id,
                msg_id,
                ts,
                reaction,
            },
            CoreEvent::ThreadDeleted { thread_id, aliases } => {
                Self::ThreadDeleted { thread_id, aliases }
            }
            CoreEvent::MessageDeleted {
                thread_id,
                msg_id,
                ts,
            } => Self::MessageDeleted {
                thread_id,
                msg_id,
                ts,
            },
            CoreEvent::MessageRecalled {
                thread_id,
                msg_id,
                ts,
            } => Self::MessageRecalled {
                thread_id,
                msg_id,
                ts,
            },
            CoreEvent::SendFailed {
                thread_id,
                text,
                error,
                reason,
                params,
            } => {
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
            CoreEvent::SessionExpired(message) => Self::SessionExpired {
                message,
                code: CoreErrorCode::NotLoggedIn,
            },
            CoreEvent::SessionUnreachable(message) => {
                let code = CoreErrorCode::classify(&message);
                Self::SessionUnreachable { message, code }
            }
            CoreEvent::LocalDataWiped => Self::LocalDataWiped,
            CoreEvent::StatusUpdate(message) => {
                let code = CoreErrorCode::classify_optional(&message);
                Self::StatusUpdate { message, code }
            }
            CoreEvent::RefreshFinished {
                threads,
                messages,
                errors,
                manual,
            } => Self::RefreshFinished {
                threads,
                messages,
                errors,
                manual,
            },
            CoreEvent::SyncFinished {
                added,
                errors,
                cancelled,
            } => Self::SyncFinished {
                added,
                errors,
                cancelled,
            },
            CoreEvent::UpdateCheckFinished { result, silent } => match result {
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
            },
            CoreEvent::UpdateDownloadStatus {
                downloading,
                message,
                phase,
            } => Self::UpdateDownloadStatus {
                downloading,
                message,
                phase,
            },
            CoreEvent::UpdateDownloadProgress { downloaded, total } => {
                Self::UpdateDownloadProgress { downloaded, total }
            }
            CoreEvent::UpdateAppliedAndRestarting(version) => {
                Self::UpdateAppliedAndRestarting { version }
            }
            CoreEvent::MuteSnapshotSynced(muted_threads) => {
                Self::MuteSnapshotSynced { muted_threads }
            }
            CoreEvent::MuteEventsReceived { 0: events } => Self::MuteEventsReceived { events },
            CoreEvent::SettingsUpdated(settings) => Self::SettingsUpdated { settings },
            CoreEvent::PhoneSyncProgress {
                progress,
                stage,
                status,
            } => Self::PhoneSyncProgress {
                progress,
                status,
                stage,
            },
            CoreEvent::PhoneSyncFinished {
                threads,
                added,
                active_threads,
                cancelled,
                error,
                reason,
                params,
            } => {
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
            CoreEvent::FileDownloaded {
                result,
                reason,
                params,
            } => match result {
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
            },
            CoreEvent::LoggedOut => Self::LoggedOut,
            CoreEvent::HistoryReachedStart(thread_id) => Self::HistoryReachedStart { thread_id },
            CoreEvent::ThreadHistoryPageLoaded {
                thread_id,
                has_more_local,
                next_before_ts,
                next_before_msg_id,
            } => Self::ThreadHistoryPageLoaded {
                thread_id,
                has_more_local,
                next_before_ts,
                next_before_msg_id,
            },
            CoreEvent::AccountSwitched {
                uin,
                name,
                avatar,
                threads,
                contact_aliases,
            } => Self::AccountSwitched {
                uin,
                name,
                avatar,
                threads,
                contact_aliases,
            },
            CoreEvent::CallStateChanged {
                phase,
                call_id,
                peer_id,
                peer_name,
                peer_avatar,
                is_incoming,
                is_muted,
                is_held,
                peer_muted,
                started_at_ms,
                end_reason,
            } => Self::CallStateChanged {
                phase,
                call_id,
                peer_id,
                peer_name,
                peer_avatar,
                is_incoming,
                is_muted,
                is_held,
                peer_muted,
                started_at_ms,
                end_reason,
            },
            CoreEvent::CallAudioLevels {
                mic_level,
                speaker_level,
                mic_gain_pct,
                speaker_gain_pct,
            } => Self::CallAudioLevels {
                mic_level,
                speaker_level,
                mic_gain_pct,
                speaker_gain_pct,
            },
            CoreEvent::PollCreated { poll } => Self::PollCreated { poll },
            CoreEvent::PollDetailLoaded { poll } => Self::PollDetailLoaded { poll },
            CoreEvent::PollUpdated { poll } => Self::PollUpdated { poll },
            CoreEvent::PollRealtimeUpdated { update } => Self::PollRealtimeUpdated { update },
            CoreEvent::PollLocked { poll_id } => Self::PollLocked { poll_id },
            CoreEvent::PollShared { poll_id } => Self::PollShared { poll_id },
            CoreEvent::PollActionFailed {
                action,
                poll_id,
                error,
                reason,
                params,
            } => Self::PollActionFailed {
                action,
                poll_id,
                error,
                reason,
                params,
            },
            CoreEvent::GroupBoardLoaded {
                thread_id,
                topics,
                pinned_topics,
                board_version,
                total_count,
            } => Self::GroupBoardLoaded {
                thread_id,
                topics,
                pinned_topics,
                board_version,
                total_count,
            },
            CoreEvent::GroupRemindersLoaded {
                thread_id,
                reminders,
            } => Self::GroupRemindersLoaded {
                thread_id,
                reminders,
            },
            CoreEvent::ReminderResponsesLoaded { responses } => {
                Self::ReminderResponsesLoaded { responses }
            }
            CoreEvent::OneOnOneRemindersLoaded {
                thread_id,
                reminders,
            } => Self::OneOnOneRemindersLoaded {
                thread_id,
                reminders,
            },
            CoreEvent::PersonalTodosLoaded {
                todos,
                scroll_id,
                feature_disabled,
            } => Self::PersonalTodosLoaded {
                todos,
                scroll_id,
                feature_disabled,
            },
            CoreEvent::BoardActionFailed {
                action,
                scope_id,
                error,
                reason,
                params,
            } => Self::BoardActionFailed {
                action,
                scope_id,
                error,
                reason,
                params,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn core_error_dto_sanitizes_raw_reqwest_url_into_vietnamese_network_error() {
        let dto = CoreErrorDto::from_error(
            "error sending request for url (https://tt-chat3-wpa.chat.zalo.me/api/message/deleteconver?zpw_ver=695&zpw_type=23)",
        );
        assert_eq!(dto.code, CoreErrorCode::Network);
        assert!(!dto.message.contains("http"));
        assert!(dto.message.contains("Không có kết nối mạng"));
    }

    use super::*;
    use crate::core::events::CoreImageData;

    #[test]
    fn core_image_data_encodes_valid_png_data_url() {
        let img = CoreImageData {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        };
        let uri = img.to_png_data_url().expect("valid PNG data url");
        assert!(uri.starts_with("data:image/png;base64,"));
        let b64 = uri.trim_start_matches("data:image/png;base64,");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap();
        assert_eq!(&decoded[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn core_event_dto_serializes_tagged_payload() {
        let dto = CoreEventDto::from(CoreEvent::StickerImageReady {
            key: "stk_1_2".into(),
            path: "/tmp/stickers_cache/stk_1_2.png".into(),
        });
        let val = serde_json::to_value(dto).unwrap();
        assert_eq!(val["type"], "StickerImageReady");
        assert_eq!(val["payload"]["key"], "stk_1_2");
        assert_eq!(val["payload"]["path"], "/tmp/stickers_cache/stk_1_2.png");
    }

    #[tokio::test]
    async fn bootstrap_snapshot_hydrates_assets_stickers_and_redacted_diagnostics() {
        let session = crate::protocol::Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let engine = crate::core::CoreEngine::builder(session)
            .db_path(":memory:")
            .call_audio_mode(crate::core::CallAudioMode::Null)
            .persist_settings(false)
            .build();
        let snap = engine.bootstrap_snapshot().await;
        assert!(!snap.logged_in);
        assert!(!snap.popular_stickers.is_empty());
        assert!(!snap.onion_stickers.is_empty());
        assert!(!snap.pinned_packs.is_empty());
        assert!(snap.app_logo_data_url.starts_with("data:image/png;base64,"));

        let diag = engine.dev_diagnostics();
        assert_eq!(diag.crypto.zpw_ver, crate::session::ZPW_VER);
        assert_eq!(diag.crypto.param_cipher_key_len, 32);
    }

    #[test]
    fn core_error_dto_with_reason_and_not_logged_in_preserve_typed_fields() {
        let dto = CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::UnsupportedImageSourceScheme,
            "unsupported image source scheme 'ftp:'",
        )
        .with_param("scheme", "ftp");
        assert_eq!(dto.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            dto.reason,
            Some(CoreErrorReason::UnsupportedImageSourceScheme)
        );
        assert_eq!(
            dto.params
                .as_ref()
                .and_then(|p| p.get("scheme"))
                .map(String::as_str),
            Some("ftp")
        );

        let not_logged_in = CoreErrorDto::not_logged_in();
        assert_eq!(not_logged_in.code, CoreErrorCode::NotLoggedIn);
        assert_eq!(not_logged_in.reason, Some(CoreErrorReason::NotLoggedIn));
    }

    #[test]
    fn core_error_dto_invalid_input_sets_invalid_input_code() {
        let err = CoreErrorDto::invalid_input("Mã PIN không đúng");
        assert_eq!(err.code, CoreErrorCode::InvalidInput);
        assert_eq!(err.message, "Mã PIN không đúng");
    }

    #[test]
    fn core_error_dto_from_error_classifies_error_codes() {
        assert_eq!(
            CoreErrorDto::from_error("not logged in").code,
            CoreErrorCode::NotLoggedIn
        );
        assert_eq!(
            CoreErrorDto::from_error("Network timeout while connecting").code,
            CoreErrorCode::Network
        );
        assert_eq!(
            CoreErrorDto::from_error("Resource not found").code,
            CoreErrorCode::NotFound
        );
        assert_eq!(
            CoreErrorDto::from_error("Invalid thread id").code,
            CoreErrorCode::InvalidInput
        );
        assert_eq!(
            CoreErrorDto::from_error("Rate limit exceeded").code,
            CoreErrorCode::RateLimited
        );
        assert_eq!(
            CoreErrorDto::from_error("sqlite storage busy").code,
            CoreErrorCode::Storage
        );
        assert_eq!(
            CoreErrorDto::from_error("Failed to decode protocol frame").code,
            CoreErrorCode::Protocol
        );
        assert_eq!(
            CoreErrorDto::from_error("unexpected failure").code,
            CoreErrorCode::Internal
        );
    }

    #[test]
    fn core_error_dto_from_anyhow_prefers_typed_and_session_errors() {
        let typed = anyhow::Error::new(
            TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::ProductPhotoLimitExceeded,
                "product photo limit exceeded",
            )
            .with_param("max", 5),
        );
        let dto = CoreErrorDto::from_anyhow(typed);
        assert_eq!(dto.code, CoreErrorCode::InvalidInput);
        assert_eq!(dto.reason, Some(CoreErrorReason::ProductPhotoLimitExceeded));
        assert_eq!(
            dto.params
                .as_ref()
                .and_then(|p| p.get("max"))
                .map(String::as_str),
            Some("5")
        );

        let not_found = anyhow::Error::new(crate::protocol::session::SessionError::new(
            212,
            "Không tìm thấy mục",
        ));
        assert_eq!(
            CoreErrorDto::from_anyhow(not_found).code,
            CoreErrorCode::NotFound
        );

        let rate_limited =
            anyhow::Error::new(crate::protocol::session::SessionError::new(429, "Too fast"));
        assert_eq!(
            CoreErrorDto::from_anyhow(rate_limited).code,
            CoreErrorCode::RateLimited
        );

        let auth_expired = anyhow::Error::new(crate::protocol::session::SessionError::new(
            600,
            "Session invalid",
        ));
        assert_eq!(
            CoreErrorDto::from_anyhow(auth_expired).code,
            CoreErrorCode::NotLoggedIn
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum UpdateDownloadPhase {
    Idle,
    Downloading,
    Completed,
    Failed,
}

pub use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

impl CoreErrorCode {
    pub fn from_anyhow(err: &anyhow::Error) -> Self {
        if let Some(typed) = err.downcast_ref::<TypedCoreError>() {
            return typed.code;
        }
        if let Some(se) = err.downcast_ref::<crate::protocol::session::SessionError>() {
            if crate::protocol::session::AUTH_ERROR_CODES.contains(&se.code) {
                return Self::NotLoggedIn;
            }
            return match se.code {
                429 => Self::RateLimited,
                212 => Self::NotFound,
                114 | 161 => Self::InvalidInput,
                _ => Self::classify_optional(&se.message).unwrap_or(Self::Protocol),
            };
        }
        if err.downcast_ref::<reqwest::Error>().is_some() {
            return Self::Network;
        }
        if err.downcast_ref::<rusqlite::Error>().is_some() {
            return Self::Storage;
        }
        Self::classify(&err.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct CoreErrorDto {
    pub code: CoreErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<CoreErrorReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<std::collections::BTreeMap<String, String>>,
}

impl std::fmt::Display for CoreErrorDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl CoreErrorDto {
    pub fn new(code: CoreErrorCode, message: impl Into<String>) -> Self {
        let raw = message.into();
        Self {
            code,
            message: sanitize_user_error_message(&raw),
            reason: None,
            params: None,
        }
    }

    pub fn with_reason(
        code: CoreErrorCode,
        reason: CoreErrorReason,
        message: impl Into<String>,
    ) -> Self {
        let raw = message.into();
        Self {
            code,
            message: sanitize_user_error_message(&raw),
            reason: Some(reason),
            params: None,
        }
    }

    pub fn with_param(mut self, key: impl Into<String>, value: impl ToString) -> Self {
        self.params
            .get_or_insert_with(std::collections::BTreeMap::new)
            .insert(key.into(), value.to_string());
        self
    }

    pub fn not_logged_in() -> Self {
        Self {
            code: CoreErrorCode::NotLoggedIn,
            message: "not logged in".to_string(),
            reason: Some(CoreErrorReason::NotLoggedIn),
            params: None,
        }
    }

    /// `INV-7` single active call guard.
    pub fn call_already_active(message: impl Into<String>) -> Self {
        Self {
            code: CoreErrorCode::CallAlreadyActive,
            message: message.into(),
            reason: None,
            params: None,
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self {
            code: CoreErrorCode::InvalidInput,
            message: message.into(),
            reason: None,
            params: None,
        }
    }

    pub fn from_anyhow(err: anyhow::Error) -> Self {
        Self::from_anyhow_ref(&err)
    }

    pub fn from_anyhow_ref(err: &anyhow::Error) -> Self {
        if let Some(typed) = err.downcast_ref::<TypedCoreError>() {
            return Self {
                code: typed.code,
                message: sanitize_user_error_message(&typed.message),
                reason: typed.reason,
                params: typed.normalized_params(),
            };
        }
        let code = CoreErrorCode::from_anyhow(err);
        let message = sanitize_user_error_message(&err.to_string());
        Self {
            code,
            message,
            reason: None,
            params: None,
        }
    }

    pub fn from_error(err: impl std::fmt::Display) -> Self {
        let raw = err.to_string();
        let code = CoreErrorCode::classify(&raw);
        let message = sanitize_user_error_message(&raw);
        Self {
            code,
            message,
            reason: None,
            params: None,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(CoreErrorCode::Internal, message)
    }
}

pub(crate) fn sanitize_user_error_message(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let is_raw_transport = lower.contains("error sending request")
        || lower.contains("dns error")
        || lower.contains("connection refused")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("timed out")
        || lower.contains("http://")
        || lower.contains("https://");
    if is_raw_transport {
        "Không có kết nối mạng. Vui lòng kiểm tra kết nối và thử lại.".to_string()
    } else {
        raw.to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", content = "payload")]
pub enum CoreCommand {
    RequestQr,
    LoginPassword {
        phone: String,
        pass: String,
        captcha_token: Option<String>,
        captcha_answer: Option<String>,
    },
    RefreshCaptcha,
    Logout,
    SwitchAccount {
        target_uin: String,
    },
    AddNewAccount,
    DeleteSavedAccount {
        uin: String,
    },
    WipeLocalData,
    RefreshThreads {
        manual: bool,
    },
    LoadGroupHistory {
        group_id: String,
        is_group: bool,
        have: usize,
        fetch_older_cloud: bool,
        #[serde(default)]
        before_ts: Option<i64>,
        #[serde(default)]
        before_msg_id: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
    },
    SyncHistory {
        threads: Vec<(String, String, bool)>,
    },
    CancelCloudSync,
    SyncPhoneMessages {
        send_phone_prompt: bool,
    },
    CancelPhoneSync,
    SendMessage {
        to_id: String,
        text: String,
        is_group: bool,
        #[serde(default)]
        mentions: Vec<OutgoingMention>,
    },
    SendQuote {
        to_id: String,
        text: String,
        quoted: ChatMessage,
        is_group: bool,
        #[serde(default)]
        mentions: Vec<OutgoingMention>,
    },
    ForwardMessage {
        target_id: String,
        target_is_group: bool,
        msg: ChatMessage,
    },
    ReactMessage {
        to_id: String,
        is_group: bool,
        msg: ChatMessage,
        reaction: String,
    },
    DeleteForMe {
        to_id: String,
        is_group: bool,
        msg: ChatMessage,
    },
    RecallMessage {
        to_id: String,
        is_group: bool,
        msg: ChatMessage,
    },
    SendSticker {
        to_id: String,
        sticker_id: u64,
        cate_id: u64,
        sticker_type: u32,
        is_group: bool,
    },
    SendGif {
        to_id: String,
        gif: GifItem,
        is_group: bool,
    },
    SendBankCard {
        thread_id: String,
        is_group: bool,
        bank_card: crate::protocol::messaging::cards::BankCardPayload,
    },
    SendContactCard {
        thread_id: String,
        is_group: bool,
        contact_card: crate::protocol::messaging::cards::ContactCardPayload,
    },
    SendAttachmentFile {
        to_id: String,
        is_group: bool,
        path: String,
        caption: String,
    },
    SendAttachmentBytes {
        to_id: String,
        is_group: bool,
        file_name: String,
        bytes: Vec<u8>,
        caption: String,
    },
    FetchStickerStore,
    FetchOwnedStickerPacks,
    FetchStickerPack {
        cate_id: u64,
        name: String,
    },
    FetchStickerDetail {
        sticker_id: u64,
    },
    SearchStickers {
        keyword: String,
    },
    SuggestComposerStickers {
        keyword: String,
    },
    FetchTrendingGifs {
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        limit: u32,
    },
    SearchGifs {
        keyword: String,
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        limit: u32,
    },
    FetchGifCategories,
    FetchGifsByCategory {
        cate_id: u64,
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        limit: u32,
    },
    ParseLinkPreview {
        url: String,
    },
    SendTyping {
        thread_id: String,
        is_group: bool,
    },
    SendSeen {
        thread_id: String,
        is_group: bool,
        last_msg_id: String,
    },
    SendReactSeen {
        thread_id: String,
        is_group: bool,
        reaction_ids: Vec<String>,
    },
    PinThread {
        thread_id: String,
        is_group: bool,
        pin: bool,
    },
    CreateGroup {
        name: String,
        member_ids: Vec<String>,
    },
    InviteGroupMembers {
        group_id: String,
        member_ids: Vec<String>,
    },
    RemoveGroupMember {
        group_id: String,
        member_id: String,
    },
    UpdateGroupName {
        group_id: String,
        name: String,
    },
    UpdateGroupSettings {
        group_id: String,
        settings: GroupSettings,
    },
    AddGroupAdmin {
        group_id: String,
        member_id: String,
    },
    RemoveGroupAdmin {
        group_id: String,
        member_id: String,
    },
    ChangeGroupOwner {
        group_id: String,
        new_owner_id: String,
    },
    LeaveGroup {
        group_id: String,
        silent: bool,
    },
    DisperseGroup {
        group_id: String,
    },
    MarkThreadUnread {
        thread_id: String,
        is_group: bool,
        unread: bool,
    },
    MuteThread {
        thread_id: String,
        is_group: bool,
        duration_sec: i64,
        mute: bool,
    },
    HideThread {
        thread_id: String,
        is_group: bool,
        hide: bool,
    },
    ArchiveThread {
        thread_id: String,
        is_group: bool,
        archived: bool,
    },
    SetHiddenChatPin {
        pin: String,
    },
    ResetHiddenChatPin,
    VerifyHiddenChatPin {
        pin: String,
    },
    DeleteThread {
        thread_id: String,
        is_group: bool,
        last_cli_msg_id: String,
    },
    LookupPhone {
        phone: String,
    },
    AddFriend {
        user_id: String,
        user_name: String,
    },
    CheckFriendStatus {
        user_id: String,
    },
    AcceptFriend {
        user_id: String,
        user_name: String,
    },
    RejectFriend {
        user_id: String,
        user_name: String,
    },
    UndoFriend {
        user_id: String,
        user_name: String,
    },
    GetFriendRequests,
    SetContactAlias {
        friend_id: String,
        alias: String,
    },
    SyncConversationLabels,
    SetThreadLabel {
        thread_id: String,
        is_group: bool,
        label_id: Option<u32>,
    },
    SaveLabelDefinition {
        id: Option<u32>,
        text: String,
        emoji: String,
        color: String,
    },
    DeleteLabelDefinition {
        id: u32,
    },
    DismissRecommendation {
        user_id: String,
    },
    DownloadFile {
        url: String,
        file_name: String,
        download_dir: String,
    },
    CheckForUpdates {
        silent: bool,
    },
    DownloadAndApplyUpdate {
        download_url: String,
        asset_name: String,
        target_version: String,
        expected_sha256: Option<String>,
    },
    SaveAutoreplyRules {
        rules: Vec<crate::core::AutoReplyRule>,
    },
    SyncServerAutoReplyRules,
    CreateServerAutoReplyRule {
        draft: crate::protocol::business::ServerAutoReplyDraft,
    },
    UpdateServerAutoReplyRule {
        id: i64,
        draft: crate::protocol::business::ServerAutoReplyDraft,
    },
    DeleteServerAutoReplyRule {
        id: i64,
    },
    Business(BusinessCommand),
    SyncQuickMessages {
        #[serde(default)]
        force_full: bool,
    },
    CreateQuickMessage {
        draft: crate::protocol::business::QuickMessageCreateDraft,
    },
    UpdateQuickMessage {
        item_id: i64,
        draft: crate::protocol::business::QuickMessageUpdateDraft,
    },
    DeleteQuickMessages {
        item_ids: Vec<i64>,
    },
    StartCall {
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
    },
    AnswerCall {
        accept: bool,
    },
    EndCall,
    SetCallMuted {
        muted: bool,
    },
    SetCallHeld {
        held: bool,
    },
    SetCallDevices {
        mic_id: Option<String>,
        speaker_id: Option<String>,
    },
    SetCallVolume {
        mic_pct: u8,
        speaker_pct: u8,
    },
    SetCallAudioConfig {
        auto_mic: bool,
        auto_speaker: bool,
        mic_pct: u8,
        speaker_pct: u8,
    },
    StartCallMicTest {
        mic_id: Option<String>,
        auto_mic: bool,
        mic_pct: u8,
    },
    StopCallMicTest,
    DeleteMessage {
        to_id: String,
        is_group: bool,
        msg: ChatMessage,
        target: crate::protocol::messaging::MessageDeleteTarget,
    },
    CreatePoll {
        request: CreatePollRequest,
    },
    GetPollDetail {
        poll_id: i64,
    },
    VotePoll {
        poll_id: i64,
        option_ids: Vec<i64>,
    },
    AddPollOption {
        poll_id: i64,
        new_options: Vec<String>,
        #[serde(default)]
        voted_option_ids: Vec<i64>,
    },
    SharePoll {
        poll_id: i64,
    },
    LockPoll {
        poll_id: i64,
    },
    ListGroupBoard {
        request: ListGroupBoardRequest,
    },
    ListGroupReminders {
        request: ListGroupBoardRequest,
    },
    SaveGroupTopic {
        request: SaveGroupTopicRequest,
    },
    RemoveGroupTopic {
        group_id: String,
        topic_id: String,
    },
    UpdateGroupPins {
        request: UpdateGroupPinsRequest,
    },
    ListReminderResponses {
        event_id: String,
    },
    RespondToReminder {
        group_id: String,
        event_id: String,
        response_type: i32,
    },
    PinMessage {
        thread_id: String,
        is_group: bool,
        msg: ChatMessage,
    },
    UnpinMessage {
        thread_id: String,
        is_group: bool,
        msg: ChatMessage,
    },
    ListOneOnOneReminders {
        thread_id: String,
    },
    SaveOneOnOneReminder {
        request: SaveOneOnOneReminderRequest,
    },
    RemoveOneOnOneReminder {
        thread_id: String,
        reminder_id: String,
    },
    ListPersonalTodos,
    SavePersonalTodo {
        request: SavePersonalTodoRequest,
    },
    UpdatePersonalTodoStatus {
        task_id: String,
        status: i32,
    },
    DeletePersonalTodo {
        task_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", content = "payload")]
pub enum BusinessCommand {
    GetBizAccount {
        request_id: String,
        friend_id: String,
    },
    RegisterCatalog {
        request_id: String,
        enable: bool,
    },
    ListCatalogs {
        request_id: String,
        query: crate::protocol::business::CatalogListQuery,
    },
    CreateCatalog {
        request_id: String,
        catalog_name: String,
        catalog_photo: Option<String>,
    },
    UpdateCatalog {
        request_id: String,
        catalog_id: String,
        catalog_name: String,
        catalog_photo: Option<String>,
    },
    DeleteCatalog {
        request_id: String,
        catalog_id: String,
    },
    ListProducts {
        request_id: String,
        query: crate::protocol::business::ProductListQuery,
    },
    ViewProduct {
        request_id: String,
        product_id: String,
    },
    CreateProduct {
        request_id: String,
        draft: crate::protocol::business::ProductDraft,
    },
    UpdateProduct {
        request_id: String,
        input: crate::protocol::business::ProductUpdateInput,
    },
    DeleteProducts {
        request_id: String,
        catalog_id: String,
        product_ids: Vec<String>,
    },
    UploadProductPhoto {
        request_id: String,
        path: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", content = "payload")]
pub enum BusinessEvent {
    BizAccountLoaded {
        request_id: String,
        profile: crate::protocol::business::BizAccountProfile,
    },
    CatalogRegistered {
        request_id: String,
        enable: bool,
    },
    CatalogsLoaded {
        request_id: String,
        page: crate::protocol::business::CatalogListPage,
    },
    CatalogMutated {
        request_id: String,
        result: crate::protocol::business::CatalogMutationResult,
    },
    CatalogDeleted {
        request_id: String,
        catalog_id: String,
    },
    ProductsLoaded {
        request_id: String,
        catalog_id: String,
        page: crate::protocol::business::ProductListPage,
    },
    ProductLoaded {
        request_id: String,
        item: crate::protocol::business::ProductCatalogItem,
    },
    ProductMutated {
        request_id: String,
        result: crate::protocol::business::ProductMutationResult,
    },
    ProductsDeleted {
        request_id: String,
        catalog_id: String,
        result: crate::protocol::business::ProductDeleteResult,
    },
    ProductPhotoUploaded {
        request_id: String,
        photo: crate::protocol::business::UploadedProductPhoto,
    },
}
