//! Wire structs and scalar helpers for group info, settings, and mini-profiles.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::wire::strip_group_prefix;

pub(super) fn value_str(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(n) = v.as_i64() {
        return Some(n.to_string());
    }
    if let Some(n) = v.as_u64() {
        return Some(n.to_string());
    }
    None
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupInfoWireData {
    pub name: Option<Value>,
    #[serde(rename = "groupName")]
    pub group_name: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name_field: Option<Value>,
    #[serde(rename = "fullAvt")]
    pub full_avt: Option<Value>,
    pub avt: Option<Value>,
    pub avatar: Option<Value>,
    #[serde(rename = "totalMember")]
    pub total_member: Option<Value>,
    #[serde(rename = "memVerList")]
    pub mem_ver_list: Vec<Value>,
    #[serde(rename = "creatorId")]
    pub creator_id: Option<Value>,
    #[serde(rename = "adminIds")]
    pub admin_ids: Vec<Value>,
    pub setting: Option<GroupSettingWireData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupSettingWireData {
    #[serde(rename = "blockName")]
    pub block_name: Option<Value>,
    #[serde(rename = "setTopicOnly")]
    pub set_topic_only: Option<Value>,
    #[serde(rename = "lockCreatePost")]
    pub lock_create_post: Option<Value>,
    #[serde(rename = "lockCreatePoll")]
    pub lock_create_poll: Option<Value>,
    #[serde(rename = "lockSendMsg")]
    pub lock_send_msg: Option<Value>,
    #[serde(rename = "joinAppr")]
    pub join_appr: Option<Value>,
    #[serde(rename = "signAdminMsg")]
    pub sign_admin_msg: Option<Value>,
    #[serde(rename = "enableMsgHistory")]
    pub enable_msg_history: Option<Value>,
    #[serde(rename = "lockViewMember")]
    pub lock_view_member: Option<Value>,
}

pub(super) fn wire_flag_bool(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.trim(), "1" | "true"),
        _ => false,
    }
}

impl GroupSettingWireData {
    pub fn to_group_settings(&self) -> crate::messaging::GroupSettings {
        crate::messaging::GroupSettings {
            block_name: wire_flag_bool(self.block_name.as_ref()),
            set_topic_only: wire_flag_bool(self.set_topic_only.as_ref()),
            lock_create_post: wire_flag_bool(self.lock_create_post.as_ref()),
            lock_create_poll: wire_flag_bool(self.lock_create_poll.as_ref()),
            lock_send_msg: wire_flag_bool(self.lock_send_msg.as_ref()),
            join_appr: wire_flag_bool(self.join_appr.as_ref()),
            sign_admin_msg: wire_flag_bool(self.sign_admin_msg.as_ref()),
            enable_msg_history: wire_flag_bool(self.enable_msg_history.as_ref()),
            lock_view_member: wire_flag_bool(self.lock_view_member.as_ref()),
        }
    }
}

impl GroupInfoWireData {
    pub fn display_name(&self) -> Option<String> {
        [&self.name, &self.group_name, &self.display_name_field]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(value_str))
            .filter(|s| !s.is_empty())
    }

    pub fn avatar(&self) -> Option<String> {
        [&self.full_avt, &self.avt, &self.avatar]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(value_str))
            .filter(|u| !u.ends_with("/default"))
    }

    pub fn total_member(&self) -> usize {
        self.total_member
            .as_ref()
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MiniProfileWireData {
    #[serde(rename = "zaloName")]
    pub zalo_name: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name_snake: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
    #[serde(rename = "profile_avatar")]
    pub profile_avatar: Option<Value>,
}

impl MiniProfileWireData {
    pub fn display_name(&self) -> Option<String> {
        [
            &self.zalo_name,
            &self.display_name,
            &self.name,
            &self.display_name_snake,
        ]
        .into_iter()
        .find_map(|v| v.as_ref().and_then(value_str))
        .filter(|s| !s.is_empty())
    }

    pub fn avatar(&self) -> Option<String> {
        [&self.avatar_url, &self.avt, &self.profile_avatar]
            .into_iter()
            .find_map(|v| v.as_ref().and_then(value_str))
            .filter(|u| !u.is_empty() && !u.ends_with("/default"))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupProfilesWireData {
    #[serde(rename = "gridInfoMap")]
    pub grid_info_map: Map<String, Value>,
    #[serde(rename = "removedsGroup")]
    pub removeds_group: Vec<Value>,
}

impl GroupProfilesWireData {
    /// Non-object entries degrade to `Default` instead of failing the batch.
    pub fn typed_info_map(&self) -> BTreeMap<String, GroupInfoWireData> {
        self.grid_info_map
            .iter()
            .map(|(k, v)| {
                let parsed = match serde_json::from_value::<GroupInfoWireData>(v.clone()) {
                    Ok(g) => g,
                    Err(e) => {
                        alolite_common::logger::log_error(
                            "groups::typed_info_map",
                            &format!("failed to decode group {k}: {e}"),
                        );
                        GroupInfoWireData::default()
                    }
                };
                (k.clone(), parsed)
            })
            .collect()
    }

    pub fn removed_ids(&self) -> HashSet<String> {
        self.removeds_group
            .iter()
            .filter_map(value_str)
            .map(|id| strip_group_prefix(&id).to_string())
            .filter(|id| !id.is_empty())
            .collect()
    }
}
