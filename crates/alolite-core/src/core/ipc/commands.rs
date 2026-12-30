use serde::{Deserialize, Serialize};

use alolite_protocol::messaging::{
    ChatMessage, CreatePollRequest, GifItem, GroupSettings, OutgoingMention,
};
use alolite_protocol::{
    ListGroupBoardRequest, SaveGroupTopicRequest, SaveOneOnOneReminderRequest,
    SavePersonalTodoRequest, UpdateGroupPinsRequest,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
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
    ResetAppData,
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
        bank_card: alolite_protocol::messaging::cards::BankCardPayload,
    },
    SendContactCard {
        thread_id: String,
        is_group: bool,
        contact_card: alolite_protocol::messaging::cards::ContactCardPayload,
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
        draft: alolite_protocol::business::ServerAutoReplyDraft,
    },
    UpdateServerAutoReplyRule {
        id: i64,
        draft: alolite_protocol::business::ServerAutoReplyDraft,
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
        draft: alolite_protocol::business::QuickMessageCreateDraft,
    },
    UpdateQuickMessage {
        item_id: i64,
        draft: alolite_protocol::business::QuickMessageUpdateDraft,
    },
    DeleteQuickMessages {
        item_ids: Vec<i64>,
    },
    StartCall {
        peer_id: String,
        peer_name: Option<String>,
        peer_avatar: Option<String>,
    },
    StartVideoCall {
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
    SetCallCameraEnabled {
        enabled: bool,
    },
    SetCallScreenShareEnabled {
        enabled: bool,
    },
    SetCallVideoPassthrough {
        enabled: bool,
    },
    SetCallCameraDevice {
        camera_id: Option<String>,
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
    StartGroupCall {
        group_id: String,
        call_id: u32,
        member_ids: Vec<String>,
        is_video: bool,
    },
    LeaveGroupCall {
        group_id: String,
        call_id: u32,
    },
    DeleteMessage {
        to_id: String,
        is_group: bool,
        msg: ChatMessage,
        target: alolite_protocol::messaging::MessageDeleteTarget,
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
    OpenDiagnosticsDir,
    OpenLogsDir,
    OpenPathInOs {
        path: String,
    },
    UpdateMyProfile {
        name: String,
        gender: i64,
        dob: String,
        status: Option<String>,
    },
    BlockUser {
        user_id: String,
    },
    UnblockUser {
        user_id: String,
    },
    RemoveFriend {
        user_id: String,
    },
    ReportUser {
        user_id: String,
        reason: i64,
        content: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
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
        query: alolite_protocol::business::CatalogListQuery,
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
        query: alolite_protocol::business::ProductListQuery,
    },
    ViewProduct {
        request_id: String,
        product_id: String,
    },
    CreateProduct {
        request_id: String,
        draft: alolite_protocol::business::ProductDraft,
    },
    UpdateProduct {
        request_id: String,
        input: alolite_protocol::business::ProductUpdateInput,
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
