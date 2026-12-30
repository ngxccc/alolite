//! Group invite link management and pending member join-request review RPCs.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::mutations::check_group_api_error;
use super::wire::value_str;
use crate::registry;
use crate::session::Session;
use crate::wire::{require_login, strip_group_prefix, unwrap_data};

/// Group invite link metadata returned by `/api/group/link/detail` and `/api/group/link/new`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupInviteLink {
    pub link: String,
    pub expiration_date: i64,
    pub enabled: bool,
}

/// Pending join request entry returned by `/api/group/pending-mems/list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingGroupMember {
    pub uid: String,
    pub display_name: String,
    pub avatar: String,
    pub dpn: String,
    pub time: i64,
}

/// Builds wire params for `/api/group/link/{detail,new,disable}` with canonicalized `grid`.
pub fn build_group_link_params(group_id: &str, imei: &str) -> Value {
    json!({
        "grid": strip_group_prefix(group_id),
        "imei": imei,
    })
}

/// Builds wire params for `/api/group/pending-mems/list` with canonicalized `grid`.
pub fn build_pending_members_list_params(group_id: &str, imei: &str) -> Value {
    json!({
        "grid": strip_group_prefix(group_id),
        "imei": imei,
    })
}

/// Builds wire params for `/api/group/pending-mems/review`.
pub fn build_review_pending_members_params(
    group_id: &str,
    member_ids: &[String],
    approve: bool,
    imei: &str,
) -> Value {
    let clean_members: Vec<&str> = member_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    json!({
        "grid": strip_group_prefix(group_id),
        "members": clean_members,
        "isApprove": if approve { 1 } else { 0 },
        "imei": imei,
    })
}

/// Parses invite link metadata from an unwrapped server `data` payload.
pub fn parse_group_invite_link(payload: &Value) -> GroupInviteLink {
    let data = unwrap_data(payload);
    let link = data.get("link").and_then(value_str).unwrap_or_default();
    let expiration_date = data
        .get("expiration_date")
        .or_else(|| data.get("expirationDate"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let enabled = match data.get("enabled") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => !link.is_empty(),
    };
    GroupInviteLink {
        link,
        expiration_date,
        enabled,
    }
}

/// Parses pending join requests from an unwrapped server `data` payload.
pub fn parse_pending_members(payload: &Value) -> Vec<PendingGroupMember> {
    let data = unwrap_data(payload);
    let Some(items) = data
        .get("users")
        .or_else(|| data.get("members"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let uid = item
                .get("uid")
                .or_else(|| item.get("userId"))
                .and_then(value_str)
                .filter(|s| !s.is_empty())?;
            let display_name = item
                .get("displayName")
                .or_else(|| item.get("dName"))
                .or_else(|| item.get("dpn"))
                .and_then(value_str)
                .unwrap_or_default();
            let dpn = item
                .get("dpn")
                .and_then(value_str)
                .unwrap_or_else(|| display_name.clone());
            let avatar = item
                .get("avatar")
                .or_else(|| item.get("avatar_120"))
                .and_then(value_str)
                .unwrap_or_default();
            let time = item
                .get("time")
                .or_else(|| item.get("requestTime"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            Some(PendingGroupMember {
                uid,
                display_name,
                avatar,
                dpn,
                time,
            })
        })
        .collect()
}

fn require_group_id(group_id: &str) -> Result<()> {
    if strip_group_prefix(group_id).trim().is_empty() {
        anyhow::bail!("Group ID must not be empty");
    }
    Ok(())
}

/// Fetches the current invite link status for a group.
pub async fn get_group_invite_link(s: &Session, group_id: &str) -> Result<GroupInviteLink> {
    require_login(s)?;
    require_group_id(group_id)?;
    let params = build_group_link_params(group_id, &s.imei);
    let dec = s
        .api_get(registry::group::LINK_DETAIL, Some(&params))
        .await?;
    check_group_api_error(&dec, "Fetch group invite link failed")?;
    Ok(parse_group_invite_link(&dec))
}

/// Enables or resets the invite link for a group and returns the new link.
pub async fn enable_group_invite_link(s: &Session, group_id: &str) -> Result<GroupInviteLink> {
    require_login(s)?;
    require_group_id(group_id)?;
    let params = build_group_link_params(group_id, &s.imei);
    let dec = s.api_get(registry::group::LINK_NEW, Some(&params)).await?;
    check_group_api_error(&dec, "Enable/reset group invite link failed")?;
    Ok(parse_group_invite_link(&dec))
}

/// Disables the active invite link for a group.
pub async fn disable_group_invite_link(s: &Session, group_id: &str) -> Result<()> {
    require_login(s)?;
    require_group_id(group_id)?;
    let params = build_group_link_params(group_id, &s.imei);
    let dec = s
        .api_get(registry::group::LINK_DISABLE, Some(&params))
        .await?;
    check_group_api_error(&dec, "Disable group invite link failed")
}

/// Lists pending member join requests for a group.
pub async fn list_pending_group_members(
    s: &Session,
    group_id: &str,
) -> Result<Vec<PendingGroupMember>> {
    require_login(s)?;
    require_group_id(group_id)?;
    let params = build_pending_members_list_params(group_id, &s.imei);
    let dec = s
        .api_get(registry::group::PENDING_LIST, Some(&params))
        .await?;
    check_group_api_error(&dec, "List pending group members failed")?;
    Ok(parse_pending_members(&dec))
}

/// Approves (`approve = true`) or rejects (`approve = false`) pending join requests.
pub async fn review_pending_group_members(
    s: &Session,
    group_id: &str,
    member_ids: &[String],
    approve: bool,
) -> Result<()> {
    require_login(s)?;
    require_group_id(group_id)?;
    let params = build_review_pending_members_params(group_id, member_ids, approve, &s.imei);
    let members_non_empty = params["members"]
        .as_array()
        .is_some_and(|arr| !arr.is_empty());
    if !members_non_empty {
        anyhow::bail!("Pending member IDs must not be empty");
    }
    let dec = s
        .api_get(registry::group::PENDING_REVIEW, Some(&params))
        .await?;
    check_group_api_error(&dec, "Review pending group members failed")
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn wire_builders_canonicalize_group_id_and_trim_members() {
        let link = build_group_link_params("g12345", "imei-x");
        assert_eq!(link["grid"], "12345");
        assert_eq!(link["imei"], "imei-x");

        let list = build_pending_members_list_params("12345", "imei-x");
        assert_eq!(list["grid"], "12345");

        let review = build_review_pending_members_params(
            "g999",
            &[" u1 ".into(), "".into(), "u2".into()],
            true,
            "imei-x",
        );
        assert_eq!(review["grid"], "999");
        assert_eq!(review["members"], json!(["u1", "u2"]));
        assert_eq!(review["isApprove"], 1);

        let reject = build_review_pending_members_params("999", &["u3".into()], false, "imei-x");
        assert_eq!(reject["isApprove"], 0);
    }

    #[test]
    fn parse_group_invite_link_roundtrips_enabled_and_disabled_payloads() {
        let enabled = parse_group_invite_link(&json!({
            "error_code": 0,
            "data": {
                "link": "https://zalo.me/g/abc123",
                "expiration_date": 1893456000,
                "enabled": 1
            }
        }));
        assert_eq!(
            enabled,
            GroupInviteLink {
                link: "https://zalo.me/g/abc123".into(),
                expiration_date: 1893456000,
                enabled: true,
            }
        );

        let disabled = parse_group_invite_link(&json!({
            "data": { "link": "", "enabled": 0 }
        }));
        assert!(!disabled.enabled);
        assert!(disabled.link.is_empty());
    }

    #[test]
    fn parse_pending_members_handles_users_alias_and_skips_empty_uid() {
        let parsed = parse_pending_members(&json!({
            "error_code": 0,
            "data": {
                "users": [
                    {
                        "uid": "1001",
                        "dpn": "Minh Nguyen",
                        "avatar": "https://cdn.example/a.jpg",
                        "time": 1700000000
                    },
                    {
                        "userId": 1002,
                        "displayName": "Lan Tran",
                        "requestTime": 1700000005
                    },
                    {
                        "displayName": "No UID"
                    }
                ]
            }
        }));
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].uid, "1001");
        assert_eq!(parsed[0].display_name, "Minh Nguyen");
        assert_eq!(parsed[0].time, 1700000000);
        assert_eq!(parsed[1].uid, "1002");
        assert_eq!(parsed[1].dpn, "Lan Tran");
        assert_eq!(parsed[1].time, 1700000005);

        assert!(parse_pending_members(&json!({"data": {}})).is_empty());
    }
}
