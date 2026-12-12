use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub enum FriendshipStatus {
    #[default]
    Unknown,
    Friend,
    OutgoingPending,
    IncomingPending,
    Stranger,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PhoneLookupResult {
    pub user_id: String,
    pub display_name: String,
    pub zalo_name: String,
    pub phone: String,
    pub avatar: String,
    pub status: String,
    #[serde(default)]
    pub friendship: FriendshipStatus,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct UserProfileDetail {
    pub user_id: String,
    pub display_name: String,
    pub zalo_name: String,
    pub avatar: String,
    pub full_avatar: String,
    pub feed_photos: Vec<String>,
    pub cover: String,
    pub gender: i64,
    pub sdob: String,
    pub status: String,
    pub biz_pkg_id: i32,
    pub biz_desc: String,
    pub biz_cate: String,
    pub biz_addr: String,
    pub biz_website: String,
    pub biz_email: String,
    pub is_online: bool,
    pub last_online_label: String,
    pub phone_number: String,
    pub is_friend: bool,
    pub is_blocked: bool,
}

/// One incoming friend request from `/api/friend/requested/list` (cmd `12203`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct IncomingFriendRequest {
    pub user_id: String,
    pub display_name: String,
    pub zalo_name: String,
    pub avatar: String,
    pub message: String,
    pub created_at: i64,
    #[serde(default)]
    pub recomm_type: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FriendWireData {
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "friendId")]
    pub friend_id: Option<Value>,
    #[serde(rename = "globalId")]
    pub global_id: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name_camel: Option<Value>,
    #[serde(rename = "zaloName")]
    pub zalo_name: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name_snake: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "profile_displayName")]
    pub profile_display_name: Option<Value>,
    #[serde(rename = "profile")]
    pub profile: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
    #[serde(rename = "profile_avatar")]
    pub profile_avatar: Option<Value>,
    #[serde(rename = "phoneNumber")]
    pub phone_number_camel: Option<Value>,
    #[serde(rename = "phone_number")]
    pub phone_number_snake: Option<Value>,
    #[serde(rename = "phone")]
    pub phone: Option<Value>,
    #[serde(rename = "lastActionTime")]
    pub last_action_time: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneProfileWireData {
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "globalId")]
    pub global_id: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name_snake: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name_camel: Option<Value>,
    #[serde(rename = "zalo_name")]
    pub zalo_name_snake: Option<Value>,
    #[serde(rename = "zaloName")]
    pub zalo_name_camel: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
    #[serde(rename = "status")]
    pub status: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FriendReqStatusWireData {
    #[serde(alias = "is_friend")]
    pub is_friend: Option<Value>,
    #[serde(alias = "is_requesting")]
    pub is_requesting: Option<Value>,
    #[serde(alias = "is_requested")]
    pub is_requested: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserProfilePrivacySettings {
    /// Kept as `Option<Value>` because Zalo returns both boolean (`true`/`false`) and numeric (`1`/`0`).
    #[serde(rename = "show_online_status", alias = "showOnlineStatus")]
    pub show_online_status: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastOnlineWireData {
    #[serde(rename = "lastOnline")]
    pub last_online: Option<Value>,
    pub settings: Option<UserProfilePrivacySettings>,
}
