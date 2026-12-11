use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub enum CoreErrorCode {
    NotLoggedIn,
    CallAlreadyActive,
    BusinessAccountRequired,
    InvalidInput,
    NotFound,
    RateLimited,
    Network,
    Protocol,
    Storage,
    Internal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum CoreErrorReason {
    InvalidCatalogId,
    InvalidCatalogName,
    CatalogResponseMissingData,
    InvalidProductId,
    InvalidProductIdList,
    InvalidProductName,
    ProductPhotoLimitExceeded,
    InvalidProductPhotoAccountId,
    InvalidProductPhotoPath,
    InvalidProductPhotoSize,
    InvalidProductPhotoFormat,
    InvalidProductPhotoUrl,
    InvalidProductPhotoCdnUrl,
    ProductResponseMissingData,
    ProductPhotoUploadMissingUrl,
    ProductPhotoMetadataReadFailed,
    ProductPhotoReadFailed,
    InvalidAutoReplyRuleId,
    AutoReplyContentEmpty,
    AutoReplyTimeNegative,
    AutoReplyTimeRangeInvalid,
    InvalidAutoReplyScope,
    AutoReplyRecurrenceEntryEmpty,
    AutoReplyUidEmpty,
    AutoReplyScopeRequiresUids,
    AutoReplyScopeForbidsUids,
    AutoReplyResponseMissingId,
    InvalidQuickMessageKeyword,
    InvalidQuickMessageTitle,
    InvalidQuickMessageId,
    InvalidQuickMessageIdList,
    InvalidQuickMessageMediaJson,
    InvalidQuickMessageSyncVersion,
    QuickMessageResponseMissingId,
    InvalidUserId,
    InvalidUidList,
    AttachmentFileEmpty,
    AttachmentChunkUploadFailed,
    InvalidConversationId,
    InvalidContactCardId,
    InvalidBankCardInfo,
    GifPreviewEncodeFailed,
    InvalidHistoryCursor,
    SessionMissingCredentials,
    InvalidPollGroupId,
    InvalidPollQuestion,
    PollOptionsTooFew,
    PollOptionsTooMany,
    InvalidPollExpiry,
    PollGroupInaccessible,
    InvalidPollId,
    InvalidPollNewOption,
    ForwardOaUnsupported,
    GroupAdminDeleteRequiresGroup,
    GroupAdminDeleteRecalledUnsupported,
    InvalidDeleteThreadAnchor,
    NotLoggedIn,
    InvalidOtpCode,
    InvalidPhoneNumber,
    PhoneLookupBlockedOrUnregistered,
    PhoneLookupServerError,
    PhoneLookupNotFound,
    UserProfileServerError,
    InvalidProfileDob,
    ProfileNameEmpty,
    InvalidProfileGender,
    ContactAliasEmpty,
    AliasLimitReached,
    AliasRateLimited,
    AliasStrangerForbidden,
    AliasUpdateFailed,
    AliasRemoveFailed,
    SyncKeysMissing,
    SyncContainerDecompressFailed,
    SyncChunkDecodeFailed,
    PhoneSyncConfirmationTimeout,
    AutoReplyRuleFieldsRequired,
    CallMicTestBlockedDuringCall,
    VoiceCallUnsupported,
    CallAlreadyActive,
    CallServerMissingId,
    NoIncomingCallRinging,
    BackupArchiveNotFound,
    ImportPathNotFound,
    DefaultZaloDirNotFound,
    FileDownloadNetworkError,
    FileDownloadHttpError,
    FileDownloadReadError,
    FileDownloadWriteError,
    LabelNameEmpty,
    InvalidHiddenChatPin,
    MultiProfileNameEmpty,
    ImagePathEmpty,
    InvalidImageFilePath,
    UnsupportedImageSourceScheme,
    ClipboardImageReadFailed,
    ClipboardImageDownloadFailed,
    ClipboardImageHttpError,
    ClipboardImageDecodeFailed,
    ClipboardWriteFailed,
    BlockUserFailed,
    UnblockUserFailed,
    RemoveFriendFailed,
    ReportUserFailed,
    SessionChanged,
    HiddenPinUpdateFailed,
    HiddenPinSaveFailed,
    HiddenPinResetFailed,
    IncorrectHiddenChatPin,
    InvalidBoardTopicId,
    InvalidReminderId,
    InvalidOneOnOneThreadId,
    InvalidTodoId,
    InvalidTodoStatus,
    QuickMessagesLoadFailed,
}

#[derive(Debug, Clone)]
pub struct TypedCoreError {
    pub code: CoreErrorCode,
    pub message: String,
    pub reason: Option<CoreErrorReason>,
    pub params: Option<BTreeMap<String, String>>,
}

impl TypedCoreError {
    pub fn new(code: CoreErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            reason: None,
            params: None,
        }
    }

    pub fn with_reason(
        code: CoreErrorCode,
        reason: CoreErrorReason,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            reason: Some(reason),
            params: None,
        }
    }

    pub fn with_param(mut self, key: impl Into<String>, value: impl ToString) -> Self {
        self.params
            .get_or_insert_with(BTreeMap::new)
            .insert(key.into(), value.to_string());
        self
    }

    pub fn normalized_params(&self) -> Option<BTreeMap<String, String>> {
        self.params.as_ref().filter(|m| !m.is_empty()).cloned()
    }
}

impl std::fmt::Display for TypedCoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for TypedCoreError {}

impl CoreErrorCode {
    pub fn classify(message: &str) -> Self {
        Self::classify_optional(message).unwrap_or(Self::Internal)
    }

    pub fn classify_optional(message: &str) -> Option<Self> {
        let lower = message.to_ascii_lowercase();
        if lower.contains("not logged in") || lower.contains("session expired") {
            Some(Self::NotLoggedIn)
        } else if lower.contains("rate limit") || lower.contains("too many") {
            Some(Self::RateLimited)
        } else if lower.contains("network")
            || lower.contains("timeout")
            || lower.contains("timed out")
            || lower.contains("connect")
            || lower.contains("error sending request")
            || lower.contains("dns error")
            || lower.contains("offline")
            || lower.contains("unreachable")
            || lower.contains("broken pipe")
        {
            Some(Self::Network)
        } else if lower.contains("zbusiness")
            || lower.contains("business account")
            || lower.contains("not a business")
        {
            Some(Self::BusinessAccountRequired)
        } else if lower.contains("not found") {
            Some(Self::NotFound)
        } else if lower.contains("invalid") {
            Some(Self::InvalidInput)
        } else if lower.contains("storage") || lower.contains("db") || lower.contains("sqlite") {
            Some(Self::Storage)
        } else if lower.contains("protocol") || lower.contains("parse") || lower.contains("decode")
        {
            Some(Self::Protocol)
        } else {
            None
        }
    }
}
