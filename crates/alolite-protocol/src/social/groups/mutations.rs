//! Group lifecycle, membership, admin role, and settings mutation RPCs.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::wire::{value_str, wire_flag_bool};
use crate::registry;
use crate::session::Session;
use crate::wire::{require_login, strip_group_prefix, unwrap_data};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CreateGroupDataWireData {
    #[serde(rename = "groupId", alias = "grid", alias = "gid")]
    group_id: Option<Value>,
    #[serde(rename = "existGroup", alias = "isExistGroup")]
    exist_group: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateGroupResult {
    pub group_id: String,
    pub name: String,
    pub is_existing: bool,
}

pub(super) fn build_create_group_params(
    client_id: u64,
    name: &str,
    member_ids: &[String],
    imei: &str,
) -> Value {
    let trimmed = name.trim();
    let name_changed = if trimmed.is_empty() { 0 } else { 1 };
    let member_types: Vec<i64> = vec![-1; member_ids.len()];
    json!({
        "clientId": client_id,
        "gname": trimmed,
        "gdesc": Value::Null,
        "members": member_ids,
        "memberTypes": member_types,
        "nameChanged": name_changed,
        "createLink": 1,
        "clientLang": "vi",
        "imei": imei,
        "groupType": 1,
    })
}

pub async fn create_group(
    s: &Session,
    name: &str,
    member_ids: &[String],
) -> Result<CreateGroupResult> {
    require_login(s)?;
    if name.trim().is_empty() {
        anyhow::bail!("Group name must not be empty");
    }
    let clean_members: Vec<String> = member_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    if clean_members.is_empty() {
        anyhow::bail!("Select at least 1 member to create a group");
    }
    let client_id = crate::wire::next_client_message_id();
    let params = build_create_group_params(client_id, name, &clean_members, &s.imei);
    let dec = s.api_get(registry::group::CREATE_V2, Some(&params)).await?;
    check_group_api_error(&dec, "Create group failed")?;
    let root = unwrap_data(&dec);
    let parsed: CreateGroupDataWireData = serde_json::from_value(root.clone()).unwrap_or_default();
    let gid = parsed
        .group_id
        .as_ref()
        .and_then(value_str)
        .ok_or_else(|| anyhow::anyhow!("Server did not return groupId"))?;
    Ok(CreateGroupResult {
        group_id: format!("g{}", strip_group_prefix(&gid)),
        name: if name.trim().is_empty() {
            format!("Nhóm {}", strip_group_prefix(&gid))
        } else {
            name.trim().to_string()
        },
        is_existing: wire_flag_bool(parsed.exist_group.as_ref()),
    })
}

fn check_group_api_error(dec: &Value, default_msg: &str) -> Result<()> {
    let env = crate::wire::ErrorEnvelopeWireData::parse(dec);
    if env.code_opt().unwrap_or(0) != 0 {
        let code = env.code_opt().unwrap_or(-1);
        let msg = if env.message().is_empty() {
            default_msg
        } else {
            env.message()
        };
        anyhow::bail!("{msg} (code {code})");
    }
    Ok(())
}

pub(crate) fn build_invite_members_params(
    group_id: &str,
    member_ids: &[String],
    imei: &str,
) -> Value {
    let clean_gid = strip_group_prefix(group_id);
    let member_types: Vec<i64> = vec![-1; member_ids.len()];
    json!({
        "grid": clean_gid,
        "members": member_ids,
        "memberTypes": member_types,
        "imei": imei,
        "clientLang": "vi",
    })
}

pub async fn invite_group_members(
    s: &Session,
    group_id: &str,
    member_ids: &[String],
) -> Result<()> {
    require_login(s)?;
    let clean_members: Vec<String> = member_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    if clean_members.is_empty() {
        anyhow::bail!("Select at least 1 member");
    }
    let body = build_invite_members_params(group_id, &clean_members, &s.imei);
    let dec = s.api_post(registry::group::INVITE_V2, Some(&body)).await?;
    check_group_api_error(&dec, "Group invite failed")
}

pub async fn remove_group_member(s: &Session, group_id: &str, member_id: &str) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "members": [member_id.trim()],
        "imei": s.imei,
    });
    let dec = s.api_post(registry::group::KICKOUT, Some(&body)).await?;
    check_group_api_error(&dec, "Group kickout failed")
}

pub async fn update_group_name(s: &Session, group_id: &str, name: &str) -> Result<()> {
    require_login(s)?;
    let trimmed = name.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Group name must not be empty");
    }
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "gname": trimmed,
        "imei": s.imei,
    });
    let dec = s
        .api_post(registry::group::UPDATE_INFO, Some(&body))
        .await?;
    check_group_api_error(&dec, "Group rename failed")
}

pub(crate) fn build_update_group_settings_params(
    group_id: &str,
    settings: &crate::messaging::GroupSettings,
    imei: &str,
) -> Value {
    let flag = |b: bool| if b { 1 } else { 0 };
    json!({
        "grid": strip_group_prefix(group_id),
        "imei": imei,
        "blockName": flag(settings.block_name),
        "setTopicOnly": flag(settings.set_topic_only),
        "lockCreatePost": flag(settings.lock_create_post),
        "lockCreatePoll": flag(settings.lock_create_poll),
        "lockSendMsg": flag(settings.lock_send_msg),
        "joinAppr": flag(settings.join_appr),
        "signAdminMsg": flag(settings.sign_admin_msg),
        "enableMsgHistory": flag(settings.enable_msg_history),
        "lockViewMember": flag(settings.lock_view_member),
    })
}

pub async fn update_group_settings(
    s: &Session,
    group_id: &str,
    settings: &crate::messaging::GroupSettings,
) -> Result<()> {
    require_login(s)?;
    let params = build_update_group_settings_params(group_id, settings, &s.imei);
    let dec = s
        .api_get(registry::group::SETTING_UPDATE, Some(&params))
        .await?;
    check_group_api_error(&dec, "Group settings update failed")
}

async fn update_group_admin_role(
    s: &Session,
    spec: registry::CommandSpec,
    group_id: &str,
    member_id: &str,
    default_msg: &str,
) -> Result<()> {
    require_login(s)?;
    let params = json!({
        "grid": strip_group_prefix(group_id),
        "members": [member_id.trim()],
        "imei": s.imei,
    });
    let dec = s.api_get(spec, Some(&params)).await?;
    check_group_api_error(&dec, default_msg)
}

pub async fn add_group_admin(s: &Session, group_id: &str, member_id: &str) -> Result<()> {
    update_group_admin_role(
        s,
        registry::group::ADMINS_ADD,
        group_id,
        member_id,
        "Add group admin failed",
    )
    .await
}

pub async fn remove_group_admin(s: &Session, group_id: &str, member_id: &str) -> Result<()> {
    update_group_admin_role(
        s,
        registry::group::ADMINS_REMOVE,
        group_id,
        member_id,
        "Remove group admin failed",
    )
    .await
}

pub async fn change_group_owner(s: &Session, group_id: &str, new_owner_id: &str) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "newAdminId": new_owner_id.trim(),
        "imei": s.imei,
        "language": "vi",
    });
    let dec = s
        .api_post(registry::group::CHANGE_OWNER, Some(&body))
        .await?;
    check_group_api_error(&dec, "Change group owner failed")
}

pub async fn leave_group(s: &Session, group_id: &str, silent: bool) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grids": [strip_group_prefix(group_id)],
        "imei": s.imei,
        "silent": if silent { 1 } else { 0 },
        "language": "vi",
    });
    let dec = s.api_post(registry::group::LEAVE, Some(&body)).await?;
    check_group_api_error(&dec, "Leave group failed")
}

pub async fn disperse_group(s: &Session, group_id: &str) -> Result<()> {
    require_login(s)?;
    let body = json!({
        "grid": strip_group_prefix(group_id),
        "imei": s.imei,
    });
    let dec = s.api_post(registry::group::DISPERSE, Some(&body)).await?;
    check_group_api_error(&dec, "Disperse group failed")
}
