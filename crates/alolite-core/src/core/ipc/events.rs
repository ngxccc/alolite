use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::common::error::{CoreErrorCode, CoreErrorReason};
use crate::core::events::{CallPhase, CoreEvent};
use crate::core::settings::AppSettings;
use crate::protocol::auth::login::CaptchaChallenge;
use crate::protocol::messaging::unread::MuteControlEvent;
use crate::protocol::messaging::{
    ChatMessage, ConversationLabelsSnapshot, GifCategory, GifItem, LinkMetadata, PollDetail,
    PollRealtimeUpdate, StickerItem, StickerPackInfo, Thread,
};
use crate::protocol::social::{FriendshipStatus, IncomingFriendRequest, PhoneLookupResult};
use crate::protocol::{
    BoardTopic, OneOnOneReminder, PersonalTodo, PinnedTopicEntry, ReminderResponses,
};
use crate::services::updater::UpdateCheckResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum UpdateDownloadPhase {
    Idle,
    Downloading,
    Completed,
    Failed,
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
    AppDataReset,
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
            CoreEvent::AppDataReset => Self::AppDataReset,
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
                is_video,
                is_camera_enabled,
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
                is_video,
                is_camera_enabled,
                peer_muted,
                started_at_ms,
                end_reason,
            },
            CoreEvent::CallVideoFrame {
                is_local,
                width,
                height,
                rgba_b64,
            } => Self::CallVideoFrame {
                is_local,
                width,
                height,
                rgba_b64,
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
