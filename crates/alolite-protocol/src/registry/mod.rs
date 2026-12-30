use anyhow::Result;
use serde_json::Value;

use crate::session::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApiDomain {
    AExtra,
    AiFeatures,
    Alias,
    Auth,
    AutoReply,
    BackupPcMobile,
    Banner,
    Board,
    Catalog,
    Chat,
    ChatE2ee,
    ChatE2eeGroup,
    CloudApi,
    CloudFamilyApi,
    Consent,
    Conversation,
    EmojiStatus,
    FallbackLp,
    File,
    Friend,
    FriendBoard,
    FriendLan,
    Group,
    GroupBoard,
    GroupCloud,
    GroupPoll,
    Label,
    Maintenance,
    MediaStore,
    MediaStoreSend2Me,
    Photo,
    PhotoOriginal,
    Profile,
    PushAction,
    QrCode,
    QuickMessage,
    Reaction,
    RecentSearch,
    Sticker,
    SyncAction,
    VoiceCall,
    ZInstantMsg,
    Zwid,
}

impl ApiDomain {
    pub const fn service_key(self) -> &'static str {
        match self {
            Self::AExtra => "aext",
            Self::AiFeatures => "ai_features",
            Self::Alias => "alias",
            Self::Auth => "auth",
            Self::AutoReply => "auto_reply",
            Self::BackupPcMobile => "backuppcmobile",
            Self::Banner => "banner",
            Self::Board => "boards",
            Self::Catalog => "catalog",
            Self::Chat => "chat",
            Self::ChatE2ee => "chat_e2e",
            Self::ChatE2eeGroup => "group_e2e",
            Self::CloudApi => "zcloud",
            Self::CloudFamilyApi => "zfamily",
            Self::Consent => "consent",
            Self::Conversation => "conversation",
            Self::EmojiStatus => "emoji_stt",
            Self::FallbackLp => "fallback_LP",
            Self::File => "file",
            Self::Friend => "friend",
            Self::FriendBoard => "friend_board",
            Self::FriendLan => "friendLan",
            Self::Group => "group",
            Self::GroupBoard => "group_board",
            Self::GroupCloud => "group_cloud_message",
            Self::GroupPoll => "group_poll",
            Self::Label => "label",
            Self::Maintenance => "maintenance",
            Self::MediaStore => "media_store",
            Self::MediaStoreSend2Me => "media_store_send2me",
            Self::Photo => "up_file",
            Self::PhotoOriginal => "zcloud_up_file",
            Self::Profile => "profile",
            Self::PushAction => "push_act",
            Self::QrCode => "qr_code",
            Self::QuickMessage => "quick_message",
            Self::Reaction => "reaction",
            Self::RecentSearch => "recent_search",
            Self::Sticker => "sticker",
            Self::SyncAction => "sync_action",
            Self::VoiceCall => "voice_call",
            Self::ZInstantMsg => "zimsg",
            Self::Zwid => "zwid",
        }
    }

    pub fn from_service_key(key: &str) -> Option<Self> {
        Some(match key {
            "aext" => Self::AExtra,
            "ai_features" => Self::AiFeatures,
            "alias" => Self::Alias,
            "auth" | "wpa_chat" => Self::Auth,
            "auto_reply" => Self::AutoReply,
            "backuppcmobile" => Self::BackupPcMobile,
            "banner" => Self::Banner,
            "boards" => Self::Board,
            "catalog" => Self::Catalog,
            "chat" => Self::Chat,
            "chat_e2e" => Self::ChatE2ee,
            "group_e2e" => Self::ChatE2eeGroup,
            "zcloud" => Self::CloudApi,
            "zfamily" => Self::CloudFamilyApi,
            "consent" => Self::Consent,
            "conversation" | "convers_api" => Self::Conversation,
            "emoji_stt" | "emoji_status" => Self::EmojiStatus,
            "fallback_LP" => Self::FallbackLp,
            "file" => Self::File,
            "friend" => Self::Friend,
            "friend_board" => Self::FriendBoard,
            "friendLan" => Self::FriendLan,
            "group" => Self::Group,
            "group_board" => Self::GroupBoard,
            "group_cloud_message" | "cloud_msg" => Self::GroupCloud,
            "group_poll" => Self::GroupPoll,
            "label" => Self::Label,
            "maintenance" => Self::Maintenance,
            "media_store" => Self::MediaStore,
            "media_store_send2me" => Self::MediaStoreSend2Me,
            "up_file" => Self::Photo,
            "zcloud_up_file" => Self::PhotoOriginal,
            "profile" => Self::Profile,
            "push_act" => Self::PushAction,
            "qr_code" => Self::QrCode,
            "quick_message" => Self::QuickMessage,
            "reaction" => Self::Reaction,
            "recent_search" => Self::RecentSearch,
            "sticker" => Self::Sticker,
            "sync_action" => Self::SyncAction,
            "voice_call" => Self::VoiceCall,
            "zimsg" => Self::ZInstantMsg,
            "zwid" => Self::Zwid,
            _ => return None,
        })
    }

    pub fn fallback_host(self) -> Option<&'static str> {
        crate::endpoints::fallback_host(self.service_key())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommandSpec {
    pub id: u32,
    pub domain: ApiDomain,
    pub path: &'static str,
}

impl CommandSpec {
    pub const fn new(id: u32, domain: ApiDomain, path: &'static str) -> Self {
        Self { id, domain, path }
    }

    pub fn query_path(self, s: &Session, params: Option<&Value>) -> Result<String> {
        match params {
            Some(v) => {
                let enc = s.encoded_params(v)?;
                Ok(format!("{}?{}&params={enc}", self.path, s.common_params()))
            }
            None => Ok(format!("{}?{}", self.path, s.common_params())),
        }
    }

    pub fn post_parts(self, s: &Session, params: Option<&Value>) -> Result<(String, String)> {
        let pq = format!("{}?{}", self.path, s.common_params());
        let form = match params {
            Some(v) => format!("params={}", s.encoded_params(v)?),
            None => String::new(),
        };
        Ok((pq, form))
    }
}

mod http_table;
pub use http_table::{COMMAND_COLLISIONS, COMMAND_REGISTRY};

pub fn lookup_command(id: u32) -> Option<CommandSpec> {
    COMMAND_REGISTRY
        .binary_search_by_key(&id, |spec| spec.id)
        .ok()
        .map(|idx| COMMAND_REGISTRY[idx])
}

/// Returns the primary command plus any colliding cross-namespace entries sharing `id`.
pub fn lookup_commands(id: u32) -> Vec<CommandSpec> {
    let mut out: Vec<CommandSpec> = lookup_command(id).into_iter().collect();
    out.extend(
        COMMAND_COLLISIONS
            .iter()
            .copied()
            .filter(|spec| spec.id == id),
    );
    out
}

pub fn lookup_command_by_path(path: &str) -> Option<CommandSpec> {
    COMMAND_REGISTRY
        .iter()
        .chain(COMMAND_COLLISIONS.iter())
        .copied()
        .find(|spec| spec.path == path)
}

pub mod auth {
    use super::{ApiDomain, CommandSpec};

    pub const REQ_QR: CommandSpec = CommandSpec::new(11133, ApiDomain::Auth, "/api/login/reqqr");
    pub const GET_LOGIN_INFO: CommandSpec =
        CommandSpec::new(11134, ApiDomain::Auth, "/api/login/getLoginInfo");
    pub const LOG_OUT: CommandSpec = CommandSpec::new(11135, ApiDomain::Auth, "/api/login/logOut");
    pub const CHK_UPDATE: CommandSpec =
        CommandSpec::new(11160, ApiDomain::Auth, "/api/login/chkUpdate");
    pub const LOGIN_BY_PASSW_V2: CommandSpec =
        CommandSpec::new(11176, ApiDomain::Auth, "/api/login/loginByPasswv2");
    pub const GET_SERVER_INFO: CommandSpec =
        CommandSpec::new(11323, ApiDomain::Auth, "/api/login/getServerInfo");
    pub const GET_CAPTCHA: CommandSpec =
        CommandSpec::new(11325, ApiDomain::Auth, "/api/login/getCaptcha");
    pub const ACT_LIST_V2: CommandSpec =
        CommandSpec::new(11346, ApiDomain::Auth, "/api/login/actlistv2");
    pub const SETTING_UPDATE: CommandSpec =
        CommandSpec::new(12033, ApiDomain::Auth, "/api/setting/update");
    pub const SETTING_ME: CommandSpec = CommandSpec::new(12113, ApiDomain::Auth, "/api/setting/me");
    pub const UPDATE_2FA: CommandSpec =
        CommandSpec::new(12066, ApiDomain::Auth, "/api/update/setting/2FA");
    pub const MIGRATE_SS: CommandSpec =
        CommandSpec::new(12602, ApiDomain::Auth, "/api/login/migrateSS");
    pub const LOG_OUT_V2: CommandSpec =
        CommandSpec::new(12743, ApiDomain::Auth, "/api/v2/login/logOut");
    pub const SESSION_KICKOUT_INFO: CommandSpec =
        CommandSpec::new(15300, ApiDomain::AExtra, "/api/session/kickout-info");
    pub const RENEW_SESSION: CommandSpec =
        CommandSpec::new(15301, ApiDomain::AExtra, "/api/exta/rnw");
    pub const DEVICES_LINKED: CommandSpec =
        CommandSpec::new(15302, ApiDomain::AExtra, "/api/devices/linked");
    pub const SURVEY_IAP_NPS: CommandSpec =
        CommandSpec::new(1201, ApiDomain::Consent, "/api/survey/iap/nps");
}

pub mod sync {
    use super::{ApiDomain, CommandSpec};

    pub const PULL_MOBILE_MSG: CommandSpec =
        CommandSpec::new(12000, ApiDomain::File, "/api/message/pull_mobile_msg");
    pub const DELETE_SNAPSHOT_MOBILE_MSG: CommandSpec = CommandSpec::new(
        12003,
        ApiDomain::File,
        "/api/message/delete_snapshot_mobile_msg",
    );
    pub const GET_BACKUP_MSG_INFO: CommandSpec =
        CommandSpec::new(12096, ApiDomain::File, "/api/message/get_backupmsginfo");
    pub const GET_CROSS_DB: CommandSpec =
        CommandSpec::new(12412, ApiDomain::File, "/api/message/get_crossdb");
    pub const CANCEL_PULL_MOBILE_MSG: CommandSpec = CommandSpec::new(
        12700,
        ApiDomain::File,
        "/api/message/cancel_pull_mobile_msg",
    );
    pub const REQUEST_SYNC_V2: CommandSpec =
        CommandSpec::new(12888, ApiDomain::File, "/api/transfer-sync-v2/request-sync");
    pub const BACKUP_PC2MB_UPLOAD: CommandSpec =
        CommandSpec::new(13538, ApiDomain::BackupPcMobile, "/api/backuppc2mb/upload");
    pub const ZNOISE: CommandSpec = CommandSpec::new(12390, ApiDomain::Zwid, "/api/znoise");
    pub const ZNOISE_PROFILE_FALLBACK: CommandSpec =
        CommandSpec::new(12390, ApiDomain::Profile, "/api/znoise");
}

pub mod message {
    use super::{ApiDomain, CommandSpec};

    pub const TYPING: CommandSpec = CommandSpec::new(11144, ApiDomain::Chat, "/api/message/typing");
    pub const SHARE_FILE: CommandSpec =
        CommandSpec::new(11145, ApiDomain::File, "/api/message/sharefile");
    pub const SHARE_FILE_FULL: CommandSpec =
        CommandSpec::new(11146, ApiDomain::File, "/api/message/sharefile_full");
    pub const VOICE_MP3: CommandSpec =
        CommandSpec::new(11148, ApiDomain::File, "/api/message/voicemp3");
    pub const SEEN: CommandSpec = CommandSpec::new(11150, ApiDomain::Chat, "/api/message/seen");
    pub const SMS: CommandSpec = CommandSpec::new(11151, ApiDomain::Chat, "/api/message/sms");
    pub const PHOTO: CommandSpec = CommandSpec::new(11152, ApiDomain::File, "/api/message/photo");
    pub const DELIVERED: CommandSpec =
        CommandSpec::new(11153, ApiDomain::Chat, "/api/message/delivered");
    pub const STICKER: CommandSpec =
        CommandSpec::new(11154, ApiDomain::Chat, "/api/message/sticker");
    pub const FORWARD: CommandSpec =
        CommandSpec::new(11199, ApiDomain::File, "/api/message/forward");
    pub const UNDO: CommandSpec = CommandSpec::new(11281, ApiDomain::Chat, "/api/message/undo");
    pub const PARSE_LINK: CommandSpec =
        CommandSpec::new(11285, ApiDomain::File, "/api/message/parselink");
    pub const LINK: CommandSpec = CommandSpec::new(11286, ApiDomain::Chat, "/api/message/link");
    pub const GIF: CommandSpec = CommandSpec::new(11292, ApiDomain::File, "/api/message/gif");
    pub const UP_THUMB: CommandSpec =
        CommandSpec::new(11293, ApiDomain::File, "/api/message/upthumb");
    pub const QUOTE: CommandSpec = CommandSpec::new(11771, ApiDomain::Chat, "/api/message/quote");
    pub const CONTACT: CommandSpec =
        CommandSpec::new(11774, ApiDomain::Chat, "/api/message/contact");
    pub const ASYNC_FILE_UPLOAD: CommandSpec =
        CommandSpec::new(11776, ApiDomain::File, "/api/message/asyncfile/upload");
    pub const ASYNC_FILE_MSG: CommandSpec =
        CommandSpec::new(11777, ApiDomain::File, "/api/message/asyncfile/msg");
    pub const DELETE_CONVER: CommandSpec =
        CommandSpec::new(11778, ApiDomain::Chat, "/api/message/deleteconver");
    pub const DELETE: CommandSpec = CommandSpec::new(11779, ApiDomain::Chat, "/api/message/delete");
    pub const PHOTO_ORIGINAL_SEND: CommandSpec =
        CommandSpec::new(11773, ApiDomain::File, "/api/message/photo_original/send");
    pub const MULTI_UNDO: CommandSpec =
        CommandSpec::new(12115, ApiDomain::Chat, "/api/message/multi_undo");
    pub const DELIVERED_V2: CommandSpec =
        CommandSpec::new(12117, ApiDomain::Chat, "/api/message/deliveredv2");
    pub const SEEN_V2: CommandSpec =
        CommandSpec::new(12118, ApiDomain::Chat, "/api/message/seenv2");
    pub const SCAN_URL: CommandSpec =
        CommandSpec::new(12400, ApiDomain::File, "/api/message/scanurl");
    pub const UPLOAD_PHOTO: CommandSpec =
        CommandSpec::new(12651, ApiDomain::Photo, "/api/message/upload/photo");
    pub const SUBTAB_SEEN: CommandSpec =
        CommandSpec::new(16214, ApiDomain::Chat, "/api/subtab/seen");
}

pub mod group {
    use super::{ApiDomain, CommandSpec};

    pub const GET_LIST_V3: CommandSpec =
        CommandSpec::new(11161, ApiDomain::Group, "/api/group/getlg/v3");
    pub const GET_LIST_V4: CommandSpec =
        CommandSpec::new(12027, ApiDomain::Group, "/api/group/getlg/v4");
    pub const GET_INFO_V2: CommandSpec =
        CommandSpec::new(11162, ApiDomain::Group, "/api/group/getgi/v2");
    pub const SEND_MSG: CommandSpec =
        CommandSpec::new(11163, ApiDomain::Group, "/api/group/sendmsg");
    pub const SEND_PHOTO: CommandSpec =
        CommandSpec::new(11164, ApiDomain::File, "/api/group/sendpt");
    pub const STICKER: CommandSpec =
        CommandSpec::new(11165, ApiDomain::Group, "/api/group/sticker");
    pub const DELIVERED: CommandSpec =
        CommandSpec::new(11166, ApiDomain::Group, "/api/group/delivered");
    pub const SEEN: CommandSpec = CommandSpec::new(11167, ApiDomain::Group, "/api/group/seen");
    pub const CREATE: CommandSpec = CommandSpec::new(11185, ApiDomain::Group, "/api/group/create");
    pub const CREATE_V2: CommandSpec =
        CommandSpec::new(12443, ApiDomain::Group, "/api/group/create/v2");
    pub const INVITE: CommandSpec = CommandSpec::new(11186, ApiDomain::Group, "/api/group/invite");
    pub const INVITE_V2: CommandSpec =
        CommandSpec::new(12444, ApiDomain::Group, "/api/group/invite/v2");
    pub const KICKOUT: CommandSpec =
        CommandSpec::new(11187, ApiDomain::Group, "/api/group/kickout");
    pub const UPDATE_INFO: CommandSpec =
        CommandSpec::new(11188, ApiDomain::Group, "/api/group/updateinfo");
    pub const LEAVE: CommandSpec = CommandSpec::new(11189, ApiDomain::Group, "/api/group/leave");
    pub const ADMINS_ADD: CommandSpec =
        CommandSpec::new(11814, ApiDomain::Group, "/api/group/admins/add");
    pub const ADMINS_REMOVE: CommandSpec =
        CommandSpec::new(11815, ApiDomain::Group, "/api/group/admins/remove");
    pub const SETTING_UPDATE: CommandSpec =
        CommandSpec::new(11816, ApiDomain::Group, "/api/group/setting/update");
    pub const DISPERSE: CommandSpec =
        CommandSpec::new(11832, ApiDomain::Group, "/api/group/disperse");
    pub const CHANGE_OWNER: CommandSpec =
        CommandSpec::new(10063, ApiDomain::Group, "/api/group/change-owner");
    pub const PENDING_LIST: CommandSpec =
        CommandSpec::new(10064, ApiDomain::Group, "/api/group/pending-mems/list");
    pub const PENDING_REVIEW: CommandSpec =
        CommandSpec::new(10065, ApiDomain::Group, "/api/group/pending-mems/review");
    pub const LINK_DETAIL: CommandSpec =
        CommandSpec::new(11821, ApiDomain::Group, "/api/group/link/detail");
    pub const LINK_NEW: CommandSpec =
        CommandSpec::new(11822, ApiDomain::Group, "/api/group/link/new");
    pub const LINK_DISABLE: CommandSpec =
        CommandSpec::new(11823, ApiDomain::Group, "/api/group/link/disable");
    pub const FORWARD: CommandSpec = CommandSpec::new(11818, ApiDomain::File, "/api/group/forward");
    pub const SHARE_FILE: CommandSpec =
        CommandSpec::new(11190, ApiDomain::File, "/api/group/sharefile");
    pub const UNDO_MSG: CommandSpec =
        CommandSpec::new(11192, ApiDomain::Group, "/api/group/undomsg");
    pub const SEND_LINK: CommandSpec =
        CommandSpec::new(11193, ApiDomain::Group, "/api/group/sendlink");
    pub const GIF: CommandSpec = CommandSpec::new(11194, ApiDomain::File, "/api/group/gif");
    pub const TYPING: CommandSpec = CommandSpec::new(11196, ApiDomain::Group, "/api/group/typing");
    pub const QUOTE: CommandSpec = CommandSpec::new(11197, ApiDomain::Group, "/api/group/quote");
    pub const MENTION: CommandSpec =
        CommandSpec::new(11198, ApiDomain::Group, "/api/group/mention");
    pub const HISTORY: CommandSpec =
        CommandSpec::new(11240, ApiDomain::Group, "/api/group/history");
    pub const PHOTO_ORIGINAL_SEND: CommandSpec =
        CommandSpec::new(11826, ApiDomain::File, "/api/group/photo_original/send");
    pub const CONTACT: CommandSpec =
        CommandSpec::new(11827, ApiDomain::Group, "/api/group/contact");
    pub const DELETE_MSG: CommandSpec =
        CommandSpec::new(11834, ApiDomain::Group, "/api/group/deletemsg");
    pub const DELETE_CONVER: CommandSpec =
        CommandSpec::new(11835, ApiDomain::Group, "/api/group/deleteconver");
    pub const GET_MG_V2: CommandSpec =
        CommandSpec::new(12028, ApiDomain::Group, "/api/group/getmg-v2");
    pub const DELIVERED_V2: CommandSpec =
        CommandSpec::new(12119, ApiDomain::Group, "/api/group/deliveredv2");
    pub const SEEN_V2: CommandSpec = CommandSpec::new(12124, ApiDomain::Group, "/api/group/seenv2");
    pub const UPLOAD_PHOTO: CommandSpec =
        CommandSpec::new(12652, ApiDomain::Photo, "/api/group/upload/photo");
    pub const ASYNC_FILE_MSG: CommandSpec =
        CommandSpec::new(13001, ApiDomain::File, "/api/group/asyncfile/msg");
}

pub mod cloud {
    use super::{ApiDomain, CommandSpec};

    pub const MGET: CommandSpec = CommandSpec::new(12503, ApiDomain::GroupCloud, "/api/cm/mget");
    pub const GET_PATH: CommandSpec =
        CommandSpec::new(12504, ApiDomain::GroupCloud, "/api/cm/getpath");
    pub const GET_RECENT_V2: CommandSpec =
        CommandSpec::new(12506, ApiDomain::GroupCloud, "/api/cm/getrecentv2");
    pub const GET_OLD_V2: CommandSpec =
        CommandSpec::new(12507, ApiDomain::GroupCloud, "/api/cm/getoldv2");
    pub const RGET_V2: CommandSpec =
        CommandSpec::new(12508, ApiDomain::GroupCloud, "/api/cm/rgetv2");
    pub const PC_DL: CommandSpec = CommandSpec::new(12509, ApiDomain::GroupCloud, "/api/cm/pc/dl");
}

pub mod cloud_media;

pub mod conv {
    use super::{ApiDomain, CommandSpec};

    pub const HIDDEN_GET_ALL: CommandSpec =
        CommandSpec::new(10048, ApiDomain::Conversation, "/api/hiddenconvers/get-all");
    pub const HIDDEN_ADD_REMOVE: CommandSpec = CommandSpec::new(
        10049,
        ApiDomain::Conversation,
        "/api/hiddenconvers/add-remove",
    );
    pub const HIDDEN_UPDATE_PIN: CommandSpec = CommandSpec::new(
        10050,
        ApiDomain::Conversation,
        "/api/hiddenconvers/update-pin",
    );
    pub const HIDDEN_RESET_PIN: CommandSpec =
        CommandSpec::new(10051, ApiDomain::Conversation, "/api/hiddenconvers/reset");
    pub const PRELOAD_GET_LAST_MSGS: CommandSpec = CommandSpec::new(
        10053,
        ApiDomain::Conversation,
        "/api/preloadconvers/get-last-msgs",
    );
    pub const PRELOAD_GET_LAST_SEEN: CommandSpec =
        CommandSpec::new(12009, ApiDomain::Chat, "/api/preloadconvers/get-last-seen");
    pub const GET_UNREAD_MARK: CommandSpec =
        CommandSpec::new(12011, ApiDomain::Conversation, "/api/conv/getUnreadMark");
    pub const ADD_UNREAD_MARK: CommandSpec =
        CommandSpec::new(12013, ApiDomain::Conversation, "/api/conv/addUnreadMark");
    pub const REMOVE_UNREAD_MARK: CommandSpec =
        CommandSpec::new(12014, ApiDomain::Conversation, "/api/conv/removeUnreadMark");
    pub const PIN_LIST: CommandSpec =
        CommandSpec::new(12120, ApiDomain::Conversation, "/api/pinconvers/list");
    pub const PIN_UPDATE_V2: CommandSpec =
        CommandSpec::new(12122, ApiDomain::Conversation, "/api/pinconvers/updatev2");
    pub const LABEL_UPDATE: CommandSpec =
        CommandSpec::new(12160, ApiDomain::Label, "/api/convlabel/update");
    pub const LABEL_GET: CommandSpec =
        CommandSpec::new(12161, ApiDomain::Label, "/api/convlabel/get");
    pub const ARCHIVED_LIST: CommandSpec =
        CommandSpec::new(12076, ApiDomain::Label, "/api/archivedchat/list");
    pub const ARCHIVED_UPDATE: CommandSpec =
        CommandSpec::new(12077, ApiDomain::Label, "/api/archivedchat/update");
    pub const BLOCK_SHARING_GET: CommandSpec = CommandSpec::new(
        12178,
        ApiDomain::Conversation,
        "/api/conv/blocksharing/getConvers",
    );
    pub const BLOCK_SHARING_UPDATE: CommandSpec = CommandSpec::new(
        12179,
        ApiDomain::Conversation,
        "/api/conv/blocksharing/updateConvers",
    );
}

pub mod e2ee {
    use super::{ApiDomain, CommandSpec};

    pub const MSG_SMS: CommandSpec =
        CommandSpec::new(16000, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/sms");
    pub const MSG_STICKER: CommandSpec =
        CommandSpec::new(16001, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/sticker");
    pub const MSG_LINK: CommandSpec =
        CommandSpec::new(16002, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/link");
    pub const MSG_QUOTE: CommandSpec =
        CommandSpec::new(16003, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/quote");
    pub const MSG_PHOTO: CommandSpec =
        CommandSpec::new(16004, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/photo");
    pub const MSG_FILE: CommandSpec =
        CommandSpec::new(16005, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/file");
    pub const MSG_CONTACT: CommandSpec =
        CommandSpec::new(16006, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/contact");
    pub const MSG_UNDO: CommandSpec =
        CommandSpec::new(16007, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/undo");
    pub const MSG_MULTI_UNDO: CommandSpec = CommandSpec::new(
        16008,
        ApiDomain::ChatE2ee,
        "/api/e2ee/pc/message/multi_undo",
    );
    pub const MSG_DELETE: CommandSpec =
        CommandSpec::new(16009, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/delete");
    pub const MSG_DELETE_CONVER: CommandSpec = CommandSpec::new(
        16010,
        ApiDomain::ChatE2ee,
        "/api/e2ee/pc/message/deleteconver",
    );
    pub const MSG_GIF: CommandSpec =
        CommandSpec::new(16011, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/gif");
    pub const MSG_FORWARD: CommandSpec =
        CommandSpec::new(16012, ApiDomain::ChatE2ee, "/api/e2ee/pc/message/forward");
    pub const MSG_DELIVERED: CommandSpec = CommandSpec::new(
        16200,
        ApiDomain::ChatE2ee,
        "/api/e2ee/pc/t/message/delivered",
    );
    pub const MSG_SEEN: CommandSpec =
        CommandSpec::new(16201, ApiDomain::ChatE2ee, "/api/e2ee/pc/t/message/seen");

    pub const GROUP_SMS: CommandSpec =
        CommandSpec::new(16100, ApiDomain::ChatE2eeGroup, "/api/e2ee/pc/group/sms");
    pub const GROUP_STICKER: CommandSpec = CommandSpec::new(
        16101,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/sticker",
    );
    pub const GROUP_LINK: CommandSpec =
        CommandSpec::new(16102, ApiDomain::ChatE2eeGroup, "/api/e2ee/pc/group/link");
    pub const GROUP_QUOTE: CommandSpec =
        CommandSpec::new(16103, ApiDomain::ChatE2eeGroup, "/api/e2ee/pc/group/quote");
    pub const GROUP_PHOTO: CommandSpec =
        CommandSpec::new(16104, ApiDomain::ChatE2eeGroup, "/api/e2ee/pc/group/photo");
    pub const GROUP_FILE: CommandSpec =
        CommandSpec::new(16105, ApiDomain::ChatE2eeGroup, "/api/e2ee/pc/group/file");
    pub const GROUP_CONTACT: CommandSpec = CommandSpec::new(
        16106,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/contact",
    );
    pub const GROUP_UNDO_MSG: CommandSpec = CommandSpec::new(
        16107,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/undoMsg",
    );
    pub const GROUP_MULTI_UNDO_MSG: CommandSpec = CommandSpec::new(
        16108,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/multiUndoMsg",
    );
    pub const GROUP_DELETE_MSG: CommandSpec = CommandSpec::new(
        16109,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/deleteMsg",
    );
    pub const GROUP_DELETE_CONV: CommandSpec = CommandSpec::new(
        16110,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/deleteConv",
    );
    pub const GROUP_MENTION: CommandSpec = CommandSpec::new(
        16111,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/mention",
    );
    pub const GROUP_FORWARD: CommandSpec = CommandSpec::new(
        16112,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/group/forward",
    );
    pub const GROUP_GIF: CommandSpec =
        CommandSpec::new(16113, ApiDomain::ChatE2eeGroup, "/api/e2ee/pc/group/gif");
    pub const GROUP_DELIVERED: CommandSpec = CommandSpec::new(
        16203,
        ApiDomain::ChatE2eeGroup,
        "/api/e2ee/pc/t/group/delivered",
    );
    pub const GROUP_SEEN: CommandSpec =
        CommandSpec::new(16204, ApiDomain::ChatE2eeGroup, "/api/e2ee/pc/t/group/seen");
}

pub mod social {
    use super::{ApiDomain, CommandSpec};

    pub const GET_FRIENDS: CommandSpec =
        CommandSpec::new(11137, ApiDomain::Profile, "/api/social/friend/getfriends");
    pub const PROFILE_ME_V2: CommandSpec =
        CommandSpec::new(11139, ApiDomain::Profile, "/api/social/profile/me-v2");
    pub const GET_PROFILES_V2: CommandSpec = CommandSpec::new(
        11140,
        ApiDomain::Profile,
        "/api/social/friend/getprofiles/v2",
    );
    pub const GET_MUTE: CommandSpec =
        CommandSpec::new(11280, ApiDomain::Profile, "/api/social/profile/getmute");
    pub const SET_MUTE: CommandSpec =
        CommandSpec::new(11288, ApiDomain::Profile, "/api/social/profile/setmute");
    pub const SEARCH_FRIEND_BY_USERNAME: CommandSpec =
        CommandSpec::new(10004, ApiDomain::Friend, "/api/friend/search/by-user-name");
    pub const FRIEND_PROFILE_GET: CommandSpec =
        CommandSpec::new(11420, ApiDomain::Friend, "/api/friend/profile/get");
    pub const FRIEND_MGET_QR: CommandSpec =
        CommandSpec::new(12128, ApiDomain::Friend, "/api/friend/mget-qr");
    pub const FRIEND_SEND_REQ: CommandSpec =
        CommandSpec::new(11424, ApiDomain::Friend, "/api/friend/sendreq");
    pub const FRIEND_BLOCK: CommandSpec =
        CommandSpec::new(11422, ApiDomain::Friend, "/api/friend/block");
    pub const FRIEND_REMOVE: CommandSpec =
        CommandSpec::new(11423, ApiDomain::Friend, "/api/friend/remove");
    pub const FRIEND_UNBLOCK: CommandSpec =
        CommandSpec::new(11433, ApiDomain::Friend, "/api/friend/unblock");
    pub const REPORT_USER_ABUSE: CommandSpec =
        CommandSpec::new(15295, ApiDomain::Profile, "/api/report/abuse-v2");
    pub const FRIEND_ACCEPT: CommandSpec =
        CommandSpec::new(11427, ApiDomain::Friend, "/api/friend/accept");
    pub const FRIEND_REJECT: CommandSpec =
        CommandSpec::new(11428, ApiDomain::Friend, "/api/friend/reject");
    pub const FRIEND_REQ_STATUS: CommandSpec =
        CommandSpec::new(11430, ApiDomain::Friend, "/api/friend/reqstatus");
    pub const FRIEND_UNDO: CommandSpec =
        CommandSpec::new(11441, ApiDomain::Friend, "/api/friend/undo");
    pub const FRIEND_REQUESTED_LIST: CommandSpec =
        CommandSpec::new(12203, ApiDomain::Friend, "/api/friend/requested/list");
    pub const FRIEND_RECOMMENDS_V2_LIST: CommandSpec =
        CommandSpec::new(11437, ApiDomain::Friend, "/api/friend/recommendsv2/list");
    pub const FRIEND_RECOMMENDS_V2_REMOVE: CommandSpec =
        CommandSpec::new(11438, ApiDomain::Friend, "/api/friend/recommendsv2/remove");
    pub const GROUP_MEMBERS: CommandSpec =
        CommandSpec::new(12030, ApiDomain::Profile, "/api/social/group/members");
    pub const PROFILE_LAST_ONLINE: CommandSpec =
        CommandSpec::new(12090, ApiDomain::Profile, "/api/social/profile/lastOnline");
    pub const PROFILE_FULL_AVATAR: CommandSpec =
        CommandSpec::new(11860, ApiDomain::Profile, "/api/social/profile/avatar");
    pub const PROFILE_EXTRA: CommandSpec =
        CommandSpec::new(11864, ApiDomain::Profile, "/api/social/profile/extra");
    pub const PROFILE_UPDATE: CommandSpec =
        CommandSpec::new(12075, ApiDomain::Profile, "/api/social/profile/update");
    pub const PROFILE_STATUS: CommandSpec =
        CommandSpec::new(11291, ApiDomain::Profile, "/api/social/profile/status");
    pub const ALIAS_LIST: CommandSpec =
        CommandSpec::new(12200, ApiDomain::Alias, "/api/alias/list");
    pub const ALIAS_UPDATE: CommandSpec =
        CommandSpec::new(12201, ApiDomain::Alias, "/api/alias/update");
    pub const ALIAS_REMOVE: CommandSpec =
        CommandSpec::new(12202, ApiDomain::Alias, "/api/alias/remove");
    pub const ALIAS_LIST_V2: CommandSpec =
        CommandSpec::new(12205, ApiDomain::Alias, "/api/alias/list/v2");
    pub const MSG_REACTION: CommandSpec =
        CommandSpec::new(12410, ApiDomain::Reaction, "/api/message/reaction");
    pub const GROUP_REACTION: CommandSpec =
        CommandSpec::new(12411, ApiDomain::Reaction, "/api/group/reaction");
    pub const MSG_REACT_SEEN: CommandSpec =
        CommandSpec::new(12448, ApiDomain::Reaction, "/api/message/react_seen");
    pub const GROUP_REACT_SEEN: CommandSpec =
        CommandSpec::new(12449, ApiDomain::Reaction, "/api/group/react_seen");
}

pub mod sticker {
    use super::{ApiDomain, CommandSpec};

    pub const CATEGORY_INFO: CommandSpec = CommandSpec::new(
        11156,
        ApiDomain::Sticker,
        "/api/message/sticker/category/detail",
    );
    pub const STICKER_DETAIL: CommandSpec = CommandSpec::new(
        11279,
        ApiDomain::Sticker,
        "/api/message/sticker/sticker_detail",
    );
    pub const CATEGORY_DETAIL: CommandSpec = CommandSpec::new(
        11284,
        ApiDomain::Sticker,
        "/api/message/sticker/category/sticker_detail",
    );
    pub const GIPHY_CATES: CommandSpec =
        CommandSpec::new(11294, ApiDomain::Sticker, "/api/message/giphy/cates");
    pub const GIPHY_GIFS: CommandSpec =
        CommandSpec::new(11295, ApiDomain::Sticker, "/api/message/giphy/gifs");
    pub const GIPHY_TRENDING: CommandSpec =
        CommandSpec::new(11296, ApiDomain::Sticker, "/api/message/giphy/trending");
    pub const GIPHY_SEARCH: CommandSpec =
        CommandSpec::new(11297, ApiDomain::Sticker, "/api/message/giphy/search");
    pub const PERSONALIZED_LIST: CommandSpec = CommandSpec::new(
        11745,
        ApiDomain::Sticker,
        "/api/message/sticker/personalized/list",
    );
    pub const SUGGEST_KEYWORDS: CommandSpec = CommandSpec::new(
        11740,
        ApiDomain::Sticker,
        "/api/message/sticker/suggest/keywords",
    );
    pub const SUGGEST_STICKERS: CommandSpec = CommandSpec::new(
        11741,
        ApiDomain::Sticker,
        "/api/message/sticker/suggest/stickers",
    );
    pub const SEARCH: CommandSpec =
        CommandSpec::new(11747, ApiDomain::Sticker, "/api/message/sticker/search");
    pub const CATEGORY_LIST_V2: CommandSpec = CommandSpec::new(
        12020,
        ApiDomain::Sticker,
        "/api/message/sticker/category/list/v2",
    );
}

pub mod group_poll {
    use super::{ApiDomain, CommandSpec};

    pub const CREATE: CommandSpec =
        CommandSpec::new(12080, ApiDomain::GroupPoll, "/api/poll/create");
    pub const DETAIL: CommandSpec =
        CommandSpec::new(12081, ApiDomain::GroupPoll, "/api/poll/detail");
    pub const OPTION_ADD: CommandSpec =
        CommandSpec::new(12083, ApiDomain::GroupPoll, "/api/poll/option/add");
    pub const VOTE: CommandSpec = CommandSpec::new(12084, ApiDomain::GroupPoll, "/api/poll/vote");
    pub const SHARE: CommandSpec = CommandSpec::new(12085, ApiDomain::GroupPoll, "/api/poll/share");
    pub const END: CommandSpec = CommandSpec::new(12089, ApiDomain::GroupPoll, "/api/poll/end");
}

pub mod voice_call {
    use super::{ApiDomain, CommandSpec};

    pub const REQUEST_CALL: CommandSpec =
        CommandSpec::new(11300, ApiDomain::VoiceCall, "/api/voicecall/requestcall");
    pub const REQUEST: CommandSpec =
        CommandSpec::new(11301, ApiDomain::VoiceCall, "/api/voicecall/request");
    pub const RING_RING: CommandSpec =
        CommandSpec::new(11302, ApiDomain::VoiceCall, "/api/voicecall/ringring");
    pub const ANSWER: CommandSpec =
        CommandSpec::new(11303, ApiDomain::VoiceCall, "/api/voicecall/answer");
    pub const ANSWER_ACK: CommandSpec =
        CommandSpec::new(11304, ApiDomain::VoiceCall, "/api/voicecall/answerack");
    pub const CANCEL: CommandSpec =
        CommandSpec::new(11305, ApiDomain::VoiceCall, "/api/voicecall/cancel");
    pub const END_CALL: CommandSpec =
        CommandSpec::new(11306, ApiDomain::VoiceCall, "/api/voicecall/endcall");
    pub const HOLD_REQ: CommandSpec =
        CommandSpec::new(11307, ApiDomain::VoiceCall, "/api/voicecall/holdreq");
    pub const HOLD_RESP: CommandSpec =
        CommandSpec::new(11308, ApiDomain::VoiceCall, "/api/voicecall/holdresp");
    pub const UNHOLD_REQ: CommandSpec =
        CommandSpec::new(11309, ApiDomain::VoiceCall, "/api/voicecall/unholdreq");
    pub const UNHOLD_RESP: CommandSpec =
        CommandSpec::new(11310, ApiDomain::VoiceCall, "/api/voicecall/unholdresp");
    pub const LOG_END_CALL: CommandSpec =
        CommandSpec::new(11311, ApiDomain::VoiceCall, "/api/voicecall/logendcall");
    pub const CONF: CommandSpec =
        CommandSpec::new(12006, ApiDomain::VoiceCall, "/api/voicecall/conf");
    pub const GROUP_JOIN: CommandSpec =
        CommandSpec::new(12043, ApiDomain::VoiceCall, "/api/voicecall/group/join");
    pub const GROUP_SHARE_SCREEN: CommandSpec = CommandSpec::new(
        12044,
        ApiDomain::VoiceCall,
        "/api/voicecall/group/sharescreen",
    );
    pub const REQUEST_SHARE_SCREEN: CommandSpec = CommandSpec::new(
        12064,
        ApiDomain::VoiceCall,
        "/api/voicecall/requestsharescreen",
    );
}

pub mod auto_reply {
    use super::{ApiDomain, CommandSpec};

    pub const LIST: CommandSpec =
        CommandSpec::new(12048, ApiDomain::AutoReply, "/api/autoreply/list");
    pub const CREATE: CommandSpec =
        CommandSpec::new(12049, ApiDomain::AutoReply, "/api/autoreply/create");
    pub const UPDATE: CommandSpec =
        CommandSpec::new(12050, ApiDomain::AutoReply, "/api/autoreply/update");
    pub const DELETE: CommandSpec =
        CommandSpec::new(12051, ApiDomain::AutoReply, "/api/autoreply/delete");
}

pub mod business_profile {
    use super::{ApiDomain, CommandSpec};

    pub const GET_BIZACC: CommandSpec =
        CommandSpec::new(12074, ApiDomain::Profile, "/api/social/friend/get-bizacc");
    pub const ENTERPRISE_PROFILES: CommandSpec =
        CommandSpec::new(12193, ApiDomain::Profile, "/api/enterprise/profiles");
}

pub mod catalog {
    use super::{ApiDomain, CommandSpec};

    pub const REGISTER: CommandSpec = CommandSpec::new(
        12031,
        ApiDomain::Catalog,
        "/api/prodcatalog/catalog/register",
    );
    pub const UPLOAD_PHOTO: CommandSpec =
        CommandSpec::new(12036, ApiDomain::File, "/api/product/upload/photo");
    pub const LIST: CommandSpec =
        CommandSpec::new(12038, ApiDomain::Catalog, "/api/prodcatalog/catalog/list");
    pub const PRODUCT_LIST: CommandSpec =
        CommandSpec::new(12039, ApiDomain::Catalog, "/api/prodcatalog/product/list");
    pub const PRODUCT_CREATE: CommandSpec =
        CommandSpec::new(12040, ApiDomain::Catalog, "/api/prodcatalog/product/create");
    pub const PRODUCT_UPDATE: CommandSpec =
        CommandSpec::new(12041, ApiDomain::Catalog, "/api/prodcatalog/product/update");
    pub const PRODUCT_DELETE: CommandSpec =
        CommandSpec::new(12042, ApiDomain::Catalog, "/api/prodcatalog/product/delete");
    pub const PRODUCT_VIEW: CommandSpec =
        CommandSpec::new(12057, ApiDomain::Catalog, "/api/prodcatalog/product/view");
    pub const CREATE: CommandSpec =
        CommandSpec::new(12073, ApiDomain::Catalog, "/api/prodcatalog/catalog/create");
    pub const UPDATE: CommandSpec =
        CommandSpec::new(12078, ApiDomain::Catalog, "/api/prodcatalog/catalog/update");
    pub const DELETE: CommandSpec =
        CommandSpec::new(12079, ApiDomain::Catalog, "/api/prodcatalog/catalog/delete");
    pub const PRODUCT_MDELETE: CommandSpec = CommandSpec::new(
        12127,
        ApiDomain::Catalog,
        "/api/prodcatalog/product/mdelete",
    );
}

pub mod quick_message {
    use super::{ApiDomain, CommandSpec};

    pub const LIST: CommandSpec =
        CommandSpec::new(12025, ApiDomain::QuickMessage, "/api/quickmessage/list");
    pub const UPDATE: CommandSpec =
        CommandSpec::new(12026, ApiDomain::QuickMessage, "/api/quickmessage/update");
    pub const CREATE: CommandSpec =
        CommandSpec::new(12029, ApiDomain::QuickMessage, "/api/quickmessage/create");
    pub const DELETE: CommandSpec =
        CommandSpec::new(12032, ApiDomain::QuickMessage, "/api/quickmessage/delete");
}

pub mod transfer {
    use super::{ApiDomain, CommandSpec};

    pub const CARD: CommandSpec =
        CommandSpec::new(15220, ApiDomain::ZInstantMsg, "/api/transfer/card");
}

pub mod recent_search {
    use super::{ApiDomain, CommandSpec};

    pub const LIST: CommandSpec =
        CommandSpec::new(12125, ApiDomain::RecentSearch, "/api/recentsearch/list");
    pub const UPDATE: CommandSpec =
        CommandSpec::new(12126, ApiDomain::RecentSearch, "/api/recentsearch/update");
}

pub mod group_board {
    use super::{ApiDomain, CommandSpec};

    pub const PIN_LIST: CommandSpec =
        CommandSpec::new(12001, ApiDomain::GroupBoard, "/api/board/pin/list");
    pub const PIN_UPDATE: CommandSpec =
        CommandSpec::new(12002, ApiDomain::GroupBoard, "/api/board/pin/update");
    pub const PIN_V2: CommandSpec =
        CommandSpec::new(12004, ApiDomain::GroupBoard, "/api/board/pinv2");
    pub const UNPIN_V2: CommandSpec =
        CommandSpec::new(12005, ApiDomain::GroupBoard, "/api/board/unpinv2");
    pub const TOPIC_CREATE_V2: CommandSpec =
        CommandSpec::new(12007, ApiDomain::GroupBoard, "/api/board/topic/createv2");
    pub const TOPIC_UPDATE_V2: CommandSpec =
        CommandSpec::new(12008, ApiDomain::GroupBoard, "/api/board/topic/updatev2");
    pub const MULTI_UNPIN: CommandSpec =
        CommandSpec::new(12010, ApiDomain::GroupBoard, "/api/board/multi_unpin");
    pub const LIST_RESPONSE_EVENT: CommandSpec = CommandSpec::new(
        12086,
        ApiDomain::GroupBoard,
        "/api/board/topic/listResponseEvent",
    );
    pub const UPDATE_EVENT_RESPONSE: CommandSpec = CommandSpec::new(
        12087,
        ApiDomain::GroupBoard,
        "/api/board/topic/updateEventResponse",
    );
    pub const GET_REMINDER: CommandSpec =
        CommandSpec::new(12088, ApiDomain::GroupBoard, "/api/board/topic/getReminder");
    pub const LIST: CommandSpec = CommandSpec::new(12140, ApiDomain::GroupBoard, "/api/board/list");
    pub const TOPIC_REMOVE: CommandSpec =
        CommandSpec::new(12143, ApiDomain::GroupBoard, "/api/board/topic/remove");
    pub const LIST_REMINDER: CommandSpec =
        CommandSpec::new(12425, ApiDomain::GroupBoard, "/api/board/listReminder");
}

pub mod friend_board {
    use super::{ApiDomain, CommandSpec};

    pub const LIST: CommandSpec =
        CommandSpec::new(12065, ApiDomain::FriendBoard, "/api/friendboard/list");
    pub const CREATE: CommandSpec =
        CommandSpec::new(12067, ApiDomain::FriendBoard, "/api/friendboard/create");
    pub const REORDER: CommandSpec =
        CommandSpec::new(12068, ApiDomain::FriendBoard, "/api/friendboard/reorder");
    pub const MULTI_UNPIN: CommandSpec = CommandSpec::new(
        12069,
        ApiDomain::FriendBoard,
        "/api/friendboard/multi_unpin",
    );
}

pub mod personal_board {
    use super::{ApiDomain, CommandSpec};

    pub const TODO_CREATE: CommandSpec =
        CommandSpec::new(12413, ApiDomain::Board, "/api/board/personal/todo/create");
    pub const TODO_UPDATE: CommandSpec =
        CommandSpec::new(12414, ApiDomain::Board, "/api/board/personal/todo/update");
    pub const TODO_DELETE: CommandSpec =
        CommandSpec::new(12415, ApiDomain::Board, "/api/board/personal/delete");
    pub const TODO_LIST: CommandSpec =
        CommandSpec::new(12416, ApiDomain::Board, "/api/board/personal/list");
    pub const TODO_GET: CommandSpec =
        CommandSpec::new(12417, ApiDomain::Board, "/api/board/personal/get");
    pub const TODO_STATUS: CommandSpec =
        CommandSpec::new(12418, ApiDomain::Board, "/api/board/personal/todo/status");
    pub const ONEONE_CREATE: CommandSpec =
        CommandSpec::new(12429, ApiDomain::GroupBoard, "/api/board/oneone/create");
    pub const ONEONE_UPDATE: CommandSpec =
        CommandSpec::new(12430, ApiDomain::GroupBoard, "/api/board/oneone/update");
    pub const ONEONE_REMOVE: CommandSpec =
        CommandSpec::new(12431, ApiDomain::GroupBoard, "/api/board/oneone/remove");
    pub const ONEONE_LIST: CommandSpec =
        CommandSpec::new(12432, ApiDomain::GroupBoard, "/api/board/oneone/list");
    pub const TODO_VERIFY: CommandSpec =
        CommandSpec::new(12603, ApiDomain::Board, "/api/board/personal/todo/verify");
}

pub mod ws;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_registry_is_strictly_sorted_unique_and_lookup_consistent() {
        assert_eq!(COMMAND_REGISTRY.len(), 469);
        for pair in COMMAND_REGISTRY.windows(2) {
            assert!(
                pair[0].id < pair[1].id,
                "COMMAND_REGISTRY must be strictly sorted: {} >= {}",
                pair[0].id,
                pair[1].id
            );
        }
        for &spec in COMMAND_REGISTRY {
            assert!(
                spec.path.starts_with('/'),
                "command {} path must start with '/': {}",
                spec.id,
                spec.path
            );
            assert_eq!(lookup_command(spec.id), Some(spec));
            let key = spec.domain.service_key();
            assert_eq!(ApiDomain::from_service_key(key), Some(spec.domain));
            assert!(
                spec.domain.fallback_host().is_some(),
                "every ApiDomain must resolve a fallback host in endpoints.rs: {:?} ({key})",
                spec.domain
            );
        }
        for &spec in COMMAND_COLLISIONS {
            assert!(
                spec.path.starts_with('/'),
                "colliding command {} path must start with '/': {}",
                spec.id,
                spec.path
            );
            let primary = lookup_command(spec.id).unwrap_or_else(|| {
                panic!(
                    "COMMAND_COLLISIONS entry {} ({}) must collide with a primary entry",
                    spec.id, spec.path
                )
            });
            assert_ne!(primary.path, spec.path);
            assert_eq!(lookup_command_by_path(spec.path), Some(spec));
            let key = spec.domain.service_key();
            assert_eq!(ApiDomain::from_service_key(key), Some(spec.domain));
            assert!(spec.domain.fallback_host().is_some());
        }
    }

    #[test]
    fn named_constants_match_master_registry_and_build_encrypted_paths() {
        assert_eq!(lookup_command(12000), Some(sync::PULL_MOBILE_MSG));
        assert_eq!(lookup_command(12390), Some(sync::ZNOISE_PROFILE_FALLBACK));
        assert_eq!(lookup_command(12506), Some(cloud::GET_RECENT_V2));
        assert_eq!(lookup_command(12507), Some(cloud::GET_OLD_V2));
        assert_eq!(lookup_command(16000), Some(e2ee::MSG_SMS));
        assert_eq!(lookup_command(16100), Some(e2ee::GROUP_SMS));
        assert_eq!(lookup_command(12025), Some(quick_message::LIST));
        assert_eq!(lookup_command(12026), Some(quick_message::UPDATE));
        assert_eq!(lookup_command(12029), Some(quick_message::CREATE));
        assert_eq!(lookup_command(12032), Some(quick_message::DELETE));
        for spec in [
            message::PHOTO_ORIGINAL_SEND,
            group::PHOTO_ORIGINAL_SEND,
            group::DELETE_MSG,
            group::DELETE_CONVER,
            group::GET_MG_V2,
            group::ASYNC_FILE_MSG,
            social::FRIEND_PROFILE_GET,
            social::FRIEND_REQ_STATUS,
            social::FRIEND_UNDO,
            social::GROUP_MEMBERS,
            social::PROFILE_LAST_ONLINE,
            sticker::STICKER_DETAIL,
            sticker::CATEGORY_DETAIL,
            sticker::SUGGEST_KEYWORDS,
            sticker::SUGGEST_STICKERS,
            sticker::SEARCH,
            sticker::CATEGORY_LIST_V2,
            group_poll::CREATE,
            group_poll::DETAIL,
            group_poll::OPTION_ADD,
            group_poll::VOTE,
            group_poll::SHARE,
            group_poll::END,
            auto_reply::LIST,
            auto_reply::CREATE,
            auto_reply::UPDATE,
            auto_reply::DELETE,
            business_profile::GET_BIZACC,
            business_profile::ENTERPRISE_PROFILES,
            catalog::REGISTER,
            catalog::UPLOAD_PHOTO,
            catalog::LIST,
            catalog::PRODUCT_LIST,
            catalog::PRODUCT_CREATE,
            catalog::PRODUCT_UPDATE,
            catalog::PRODUCT_DELETE,
            catalog::PRODUCT_VIEW,
            catalog::CREATE,
            catalog::UPDATE,
            catalog::DELETE,
            catalog::PRODUCT_MDELETE,
            transfer::CARD,
            group_board::PIN_LIST,
            group_board::PIN_UPDATE,
            group_board::PIN_V2,
            group_board::UNPIN_V2,
            group_board::TOPIC_CREATE_V2,
            group_board::TOPIC_UPDATE_V2,
            group_board::MULTI_UNPIN,
            group_board::LIST_RESPONSE_EVENT,
            group_board::GET_REMINDER,
            group_board::LIST,
            group_board::TOPIC_REMOVE,
            group_board::LIST_REMINDER,
            friend_board::LIST,
            friend_board::CREATE,
            friend_board::REORDER,
            friend_board::MULTI_UNPIN,
            personal_board::TODO_CREATE,
            personal_board::TODO_UPDATE,
            personal_board::TODO_DELETE,
            personal_board::TODO_LIST,
            personal_board::TODO_GET,
            personal_board::TODO_STATUS,
            personal_board::ONEONE_CREATE,
            personal_board::ONEONE_UPDATE,
            personal_board::ONEONE_REMOVE,
            personal_board::ONEONE_LIST,
            personal_board::TODO_VERIFY,
            voice_call::GROUP_JOIN,
            voice_call::GROUP_SHARE_SCREEN,
            voice_call::REQUEST_SHARE_SCREEN,
            cloud_media::VERIFY,
            cloud_media::GET_VIEWER_KEY,
            cloud_media::RESET_ZCLOUD,
            cloud_media::SUBMIT_MEDIA_EXT_INFO,
            cloud_media::SUBMIT_ERROR_INFO,
            cloud_media::SUBMIT_ONBOARDING_INFO,
            cloud_media::GET_MYCLOUD_USAGE,
            cloud_media::GET_USAGE_V2,
            cloud_media::SUBMIT_VERIFY_ACTION,
            cloud_media::GET_UPLOAD_URL,
            cloud_media::MIGRATE_RECENT,
            cloud_media::CLOUD_INFO,
            cloud_media::QOS_ALL_QUEUE,
            cloud_media::CLOUD_SETTINGS,
            cloud_media::FAMILY_PROFILE,
            cloud_media::FAMILY_USAGE,
            cloud_media::FAMILY_VIEWER_KEY,
            cloud_media::CANCEL_SUBSCRIPTION,
            cloud_media::VERIFY_V2,
        ] {
            assert_eq!(lookup_command(spec.id), Some(spec));
        }
        assert_eq!(lookup_command(12743), Some(auth::LOG_OUT_V2));
        assert_eq!(
            ApiDomain::from_service_key("maintenance"),
            Some(ApiDomain::Maintenance)
        );
        assert_eq!(
            ApiDomain::Maintenance.fallback_host(),
            Some("https://maint.chat.zalo.me")
        );
        // push_act resolves dynamically from service_map_v3; upstream defines no static fallback URL.
        assert_eq!(
            ApiDomain::from_service_key("push_act"),
            Some(ApiDomain::PushAction)
        );
        assert_eq!(ApiDomain::PushAction.service_key(), "push_act");
        assert_eq!(
            lookup_command_by_path(cloud_media::DOWNLOAD_URL.path),
            Some(cloud_media::DOWNLOAD_URL)
        );
        assert_eq!(
            lookup_commands(12743),
            vec![auth::LOG_OUT_V2, cloud_media::DOWNLOAD_URL]
        );
        assert_eq!(
            lookup_command_by_path("/api/preloadconvers/get-last-msgs"),
            Some(conv::PRELOAD_GET_LAST_MSGS)
        );
        assert_eq!(ws::cmd_name(540), Some("E2EE_SUBMIT_BUNDLE"));
        assert_eq!(ws::cmd_name(590), Some("SYNC_MESSAGE_REQUEST"));

        let mut s = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.secret_key = Some(vec![0x42; 32]);
        let payload = serde_json::json!({"pc_name": "arch-t14s"});
        let q = sync::PULL_MOBILE_MSG
            .query_path(&s, Some(&payload))
            .unwrap();
        assert!(q.starts_with("/api/message/pull_mobile_msg?zpw_ver="));
        assert!(q.contains("&params="));
    }

    #[test]
    fn session_candidates_resolve_for_every_registered_command_and_dynamic_service_map() {
        let mut s = Session::new(
            alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        for &spec in COMMAND_REGISTRY {
            let cands = s.domains.candidates(spec.domain.service_key());
            assert!(
                !cands.is_empty(),
                "command {} ({:?}) resolved zero host candidates",
                spec.id,
                spec.domain
            );
            assert!(cands[0].starts_with("https://"));
        }

        s.apply_server_info(&serde_json::json!({
            "zpw_service_map_v3": {
                "chat_e2e": ["https://custom-e2ee.chat.zalo.me"],
                "backuppcmobile": ["https://custom-bk.zaloapp.com"]
            }
        }));
        let e2ee_cands = s.domains.candidates(e2ee::MSG_SMS.domain.service_key());
        assert_eq!(e2ee_cands[0], "https://custom-e2ee.chat.zalo.me");
        let bk_cands = s
            .domains
            .candidates(sync::BACKUP_PC2MB_UPLOAD.domain.service_key());
        assert_eq!(bk_cands[0], "https://custom-bk.zaloapp.com");
    }
}
