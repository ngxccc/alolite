use std::collections::HashMap;

use anyhow::Result;
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::messaging::Thread;
use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{ensure_ok_code, field_str, obj, require_login, ActionAck};

pub const ALIAS_PAGE_SIZE: u32 = 100;
const MAX_ALIAS_PAGES: u32 = 50;

pub fn build_alias_list_v1_params(page: u32, count: u32, imei: &str) -> Value {
    obj(&[
        ("page", json!(page)),
        ("count", json!(count)),
        ("imei", json!(imei)),
    ])
}

pub fn build_alias_list_v2_params(page: u32, count: u32, src: i32, imei: &str) -> Value {
    obj(&[
        ("page", json!(page)),
        ("count", json!(count)),
        ("src", json!(src)),
        ("imei", json!(imei)),
    ])
}

pub fn build_alias_update_params(friend_id: &str, alias: &str, imei: &str) -> Value {
    obj(&[
        ("friendId", json!(friend_id)),
        ("alias", json!(alias)),
        ("imei", json!(imei)),
    ])
}

pub fn build_alias_remove_params(friend_id: &str) -> Value {
    obj(&[("friendId", json!(friend_id))])
}

fn parse_data_node(raw: &Value) -> Value {
    match raw.get("data") {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => raw.clone(),
    }
}

pub fn parse_alias_list_page(
    raw: &Value,
    self_uin: &str,
    page_size: usize,
) -> (HashMap<String, String>, bool, usize) {
    let data = parse_data_node(raw);
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let raw_count = items.len();
    let mut out = HashMap::with_capacity(raw_count);
    for item in items {
        let Some(uid) = field_str(item.get("userId")) else {
            continue;
        };
        let uid = uid.trim();
        if uid.is_empty() || (!self_uin.is_empty() && uid == self_uin) {
            continue;
        }
        let Some(alias) = item.get("alias").and_then(Value::as_str) else {
            continue;
        };
        let alias = alias.trim();
        if alias.is_empty() {
            continue;
        }
        out.insert(uid.to_string(), alias.to_string());
    }
    let has_more = data
        .get("hasMore")
        .and_then(|v| v.as_bool().or_else(|| v.as_i64().map(|n| n != 0)))
        .unwrap_or(page_size > 0 && raw_count >= page_size);
    (out, has_more, raw_count)
}

pub async fn fetch_contact_aliases(s: &Session, src: i32) -> Result<HashMap<String, String>> {
    require_login(s)?;
    let self_uin = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
    let mut all = HashMap::new();
    for page in 1..=MAX_ALIAS_PAGES {
        let body = build_alias_list_v2_params(page, ALIAS_PAGE_SIZE, src, &s.imei);
        let resp = s
            .api_get(registry::social::ALIAS_LIST_V2, Some(&body))
            .await?;
        ensure_ok_code(&resp, "alias/list/v2 error")?;
        let (page_map, has_more, raw_count) =
            parse_alias_list_page(&resp, self_uin, ALIAS_PAGE_SIZE as usize);
        all.extend(page_map);
        if !has_more || raw_count == 0 {
            break;
        }
        if page == MAX_ALIAS_PAGES {
            crate::logger::log_tag(
                "alias",
                crate::logger::LogLevel::Warn,
                "reached MAX_ALIAS_PAGES while hasMore=true; alias list truncated",
            );
        }
    }
    Ok(all)
}

fn map_alias_mutation_error(
    code: i64,
    fallback_msg: Option<String>,
    fallback_reason: CoreErrorReason,
    action: &str,
) -> TypedCoreError {
    match code {
        237 => TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::AliasLimitReached,
            "contact alias list limit reached (code=237)",
        ),
        221 => TypedCoreError::with_reason(
            CoreErrorCode::RateLimited,
            CoreErrorReason::AliasRateLimited,
            "contact alias mutation rate limited (code=221)",
        ),
        239 => TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::AliasStrangerForbidden,
            "cannot set contact alias for stranger (code=239)",
        ),
        _ => {
            if let Some(msg) = fallback_msg.filter(|m| !m.trim().is_empty()) {
                TypedCoreError::new(CoreErrorCode::Protocol, msg)
            } else {
                TypedCoreError::with_reason(
                    CoreErrorCode::Protocol,
                    fallback_reason,
                    format!("{action} failed (code={code})"),
                )
                .with_param("code", code)
            }
        }
    }
}

pub async fn update_contact_alias(s: &Session, friend_id: &str, alias: &str) -> Result<ActionAck> {
    require_login(s)?;
    let fid = friend_id.trim();
    let trimmed_alias = alias.trim();
    if fid.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidUserId,
            "missing contact id",
        )
        .into());
    }
    if trimmed_alias.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ContactAliasEmpty,
            "contact alias must not be empty",
        )
        .into());
    }
    let body = build_alias_update_params(fid, trimmed_alias, &s.imei);
    let resp = s
        .api_get(registry::social::ALIAS_UPDATE, Some(&body))
        .await?;
    let ack = ActionAck::from_wire(&resp);
    if !ack.is_ok() {
        let code = ack.err_code().unwrap_or(-1);
        return Err(map_alias_mutation_error(
            code,
            ack.error_message,
            CoreErrorReason::AliasUpdateFailed,
            "update contact alias",
        )
        .into());
    }
    Ok(ack)
}

pub async fn remove_contact_alias(s: &Session, friend_id: &str) -> Result<ActionAck> {
    require_login(s)?;
    let fid = friend_id.trim();
    if fid.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidUserId,
            "missing contact id",
        )
        .into());
    }
    let body = build_alias_remove_params(fid);
    let resp = s
        .api_get(registry::social::ALIAS_REMOVE, Some(&body))
        .await?;
    let ack = ActionAck::from_wire(&resp);
    if !ack.is_ok() {
        let code = ack.err_code().unwrap_or(-1);
        return Err(map_alias_mutation_error(
            code,
            ack.error_message,
            CoreErrorReason::AliasRemoveFailed,
            "remove contact alias",
        )
        .into());
    }
    Ok(ack)
}

fn array_has_alias_act(val: Option<&Value>) -> bool {
    let Some(v) = val else {
        return false;
    };
    let parsed;
    let arr = match v {
        Value::Array(items) => items.as_slice(),
        Value::String(s) => {
            parsed = serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::Null);
            match parsed.as_array() {
                Some(items) => items.as_slice(),
                None => return false,
            }
        }
        _ => return false,
    };
    arr.iter().any(|item| {
        item.get("act_type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("alias"))
    })
}

fn value_has_alias_act(v: &Value) -> bool {
    let parsed;
    let obj = match v {
        Value::String(s) => {
            parsed = serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::Null);
            &parsed
        }
        other => other,
    };
    obj.get("act_type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("alias"))
        || array_has_alias_act(obj.get("alias"))
        || array_has_alias_act(obj.get("profile"))
}

pub fn extract_alias_sync_signal(data_node: &Value) -> bool {
    array_has_alias_act(data_node.get("alias"))
        || array_has_alias_act(data_node.get("profile"))
        || crate::protocol::wire::iter_control_items(data_node)
            .into_iter()
            .any(value_has_alias_act)
}

pub fn apply_contact_aliases_to_threads(
    threads: &mut [Thread],
    aliases: &HashMap<String, String>,
    send2me_id: &str,
) {
    if aliases.is_empty() {
        return;
    }
    for t in threads.iter_mut() {
        let is_cloud = !send2me_id.is_empty() && t.id == send2me_id;
        if !t.is_group && !is_cloud && !t.name.contains("Cloud của tôi") {
            if let Some(alias) = aliases.get(&t.id) {
                t.name = alias.clone();
            }
        }
        for member in &mut t.presentation.members {
            if let Some(alias) = aliases.get(&member.id) {
                member.name = alias.clone();
            }
        }
        let resolved_last_sender_id = if !t.presentation.last_sender_id.is_empty() {
            Some(t.presentation.last_sender_id.clone())
        } else {
            t.messages
                .last()
                .and_then(|m| m.sender_id.as_deref())
                .filter(|id| !id.is_empty())
                .or_else(|| {
                    (!t.presentation.last_sender.is_empty()
                        && t.presentation
                            .last_sender
                            .chars()
                            .all(|c| c.is_ascii_digit()))
                    .then_some(t.presentation.last_sender.as_str())
                })
                .or_else(|| {
                    (!t.is_group && !t.presentation.last_outgoing && !is_cloud)
                        .then_some(t.id.as_str())
                })
                .map(str::to_string)
        };
        if let Some(uid) = resolved_last_sender_id {
            if let Some(alias) = aliases.get(&uid) {
                t.presentation.last_sender = alias.clone();
                if t.presentation.last_sender_id.is_empty() {
                    t.presentation.last_sender_id = uid;
                }
            }
        }
        let msg_senders: HashMap<String, String> = t
            .messages
            .iter()
            .filter_map(|m| {
                let uid = m
                    .sender_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .or_else(|| {
                        (!m.sender.is_empty() && m.sender.chars().all(|c| c.is_ascii_digit()))
                            .then_some(m.sender.as_str())
                    })?;
                aliases.get(uid).map(|alias| (m.id.clone(), alias.clone()))
            })
            .collect();
        for msg in &mut t.messages {
            let uid = msg
                .sender_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .or_else(|| {
                    (!msg.sender.is_empty() && msg.sender.chars().all(|c| c.is_ascii_digit()))
                        .then_some(msg.sender.as_str())
                });
            if let Some(uid) = uid {
                if let Some(alias) = aliases.get(uid) {
                    msg.sender = alias.clone();
                }
            }
            if let Some(reply_sender) = msg.reply_to_sender.as_deref() {
                if !reply_sender.is_empty() && reply_sender.chars().all(|c| c.is_ascii_digit()) {
                    if let Some(alias) = aliases.get(reply_sender) {
                        msg.reply_to_sender = Some(alias.clone());
                        continue;
                    }
                }
            }
            if let Some(reply_id) = msg.reply_to_id.as_deref() {
                if let Some(alias) = msg_senders.get(reply_id) {
                    msg.reply_to_sender = Some(alias.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::messaging::threads::{ChatMessage, SidebarMember, SidebarPresentation};

    #[test]
    fn builds_alias_wire_params() {
        assert_eq!(
            build_alias_list_v1_params(1, 100, "imei-1"),
            json!({"page": 1, "count": 100, "imei": "imei-1"})
        );
        assert_eq!(
            build_alias_list_v2_params(2, 100, 4, "imei-1"),
            json!({"page": 2, "count": 100, "src": 4, "imei": "imei-1"})
        );
        assert_eq!(
            build_alias_update_params("1001", "Anh Minh", "imei-1"),
            json!({"friendId": "1001", "alias": "Anh Minh", "imei": "imei-1"})
        );
        assert_eq!(
            build_alias_remove_params("1001"),
            json!({"friendId": "1001"})
        );
    }

    #[test]
    fn parses_alias_list_page_and_filters_self_and_empty() {
        let raw = json!({
            "error_code": 0,
            "data": {
                "items": [
                    {"userId": "999", "alias": "Self Alias"},
                    {"userId": "1001", "alias": "  Anh Minh  "},
                    {"userId": 1002, "alias": "Em Lan"},
                    {"userId": "1003", "alias": "   "}
                ],
                "updateTime": 1710000000000u64,
                "hasMore": true
            }
        });
        let (map, has_more, raw_count) = parse_alias_list_page(&raw, "999", 100);
        assert!(has_more);
        assert_eq!(raw_count, 4);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get("1001").map(String::as_str), Some("Anh Minh"));
        assert_eq!(map.get("1002").map(String::as_str), Some("Em Lan"));
        assert!(!map.contains_key("999"));
        assert!(!map.contains_key("1003"));
    }

    #[test]
    fn extracts_alias_sync_signal_from_ws_control_payload() {
        assert!(extract_alias_sync_signal(&json!({
            "alias": [{"act_type": "alias", "act": "{}"}]
        })));
        assert!(extract_alias_sync_signal(&json!({
            "profile": [{"act_type": "alias", "act": "{}"}]
        })));
        assert!(!extract_alias_sync_signal(&json!({
            "profile": [{"act_type": "avatar", "act": "{}"}]
        })));
        assert!(!extract_alias_sync_signal(&json!({})));
    }

    #[test]
    fn applies_contact_aliases_to_threads_members_messages_and_replies() {
        let mut threads = vec![
            Thread {
                id: "1001".into(),
                name: "Nguyen Van A".into(),
                is_group: false,
                ..Default::default()
            },
            Thread {
                id: "send2me_1".into(),
                name: "Cloud của tôi".into(),
                is_group: false,
                ..Default::default()
            },
            Thread {
                id: "g_200".into(),
                name: "Team Dev".into(),
                is_group: true,
                presentation: SidebarPresentation {
                    members: vec![SidebarMember {
                        id: "1001".into(),
                        name: "Nguyen Van A".into(),
                        avatar: None,
                    }],
                    last_sender: "Nguyen Van A".into(),
                    last_sender_id: "1001".into(),
                    ..Default::default()
                },
                messages: vec![
                    ChatMessage {
                        id: "m1".into(),
                        sender: "Nguyen Van A".into(),
                        sender_id: Some("1001".into()),
                        text: "hi".into(),
                        ..Default::default()
                    },
                    ChatMessage {
                        id: "m2".into(),
                        sender: "1002".into(),
                        sender_id: None,
                        reply_to_id: Some("m1".into()),
                        reply_to_sender: Some("Nguyen Van A".into()),
                        text: "ok".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ];
        let aliases = HashMap::from([
            ("1001".to_string(), "Anh Minh".to_string()),
            ("1002".to_string(), "Em Lan".to_string()),
            ("send2me_1".to_string(), "Should Not Apply".to_string()),
        ]);
        apply_contact_aliases_to_threads(&mut threads, &aliases, "send2me_1");
        assert_eq!(threads[0].name, "Anh Minh");
        assert_eq!(threads[1].name, "Cloud của tôi");
        assert_eq!(threads[2].name, "Team Dev");
        assert_eq!(threads[2].presentation.members[0].name, "Anh Minh");
        assert_eq!(threads[2].presentation.last_sender, "Anh Minh");
        assert_eq!(threads[2].messages[0].sender, "Anh Minh");
        assert_eq!(threads[2].messages[1].sender, "Em Lan");
        assert_eq!(
            threads[2].messages[1].reply_to_sender.as_deref(),
            Some("Anh Minh")
        );
    }

    #[test]
    fn maps_alias_mutation_error_codes_and_fallbacks() {
        let err_237 =
            map_alias_mutation_error(237, None, CoreErrorReason::AliasUpdateFailed, "update");
        assert_eq!(err_237.code, CoreErrorCode::InvalidInput);
        assert_eq!(err_237.reason, Some(CoreErrorReason::AliasLimitReached));

        let err_221 =
            map_alias_mutation_error(221, None, CoreErrorReason::AliasUpdateFailed, "update");
        assert_eq!(err_221.code, CoreErrorCode::RateLimited);
        assert_eq!(err_221.reason, Some(CoreErrorReason::AliasRateLimited));

        let err_239 =
            map_alias_mutation_error(239, None, CoreErrorReason::AliasUpdateFailed, "update");
        assert_eq!(err_239.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            err_239.reason,
            Some(CoreErrorReason::AliasStrangerForbidden)
        );

        let err_custom = map_alias_mutation_error(
            500,
            Some("Server busy".into()),
            CoreErrorReason::AliasUpdateFailed,
            "update",
        );
        assert_eq!(err_custom.code, CoreErrorCode::Protocol);
        assert_eq!(err_custom.reason, None);
        assert_eq!(err_custom.message, "Server busy");

        let err_remove =
            map_alias_mutation_error(500, None, CoreErrorReason::AliasRemoveFailed, "remove");
        assert_eq!(err_remove.code, CoreErrorCode::Protocol);
        assert_eq!(err_remove.reason, Some(CoreErrorReason::AliasRemoveFailed));
        assert_eq!(
            err_remove
                .params
                .as_ref()
                .and_then(|m| m.get("code"))
                .map(String::as_str),
            Some("500")
        );
    }

    #[test]
    fn parses_stringified_data_and_integer_has_more() {
        let raw = json!({
            "error_code": 0,
            "data": "{\"items\":[{\"userId\":\"1001\",\"alias\":\"Minh\"}],\"hasMore\":1}"
        });
        let (map, has_more, raw_count) = parse_alias_list_page(&raw, "999", 100);
        assert!(has_more);
        assert_eq!(raw_count, 1);
        assert_eq!(map.get("1001").map(String::as_str), Some("Minh"));

        let raw_omitted = json!({
            "error_code": 0,
            "data": {"items": [{"userId": "1001", "alias": "Minh"}]}
        });
        let (_, has_more_omitted, _) = parse_alias_list_page(&raw_omitted, "999", 2);
        assert!(!has_more_omitted);
        let (_, has_more_full, _) = parse_alias_list_page(&raw_omitted, "999", 1);
        assert!(has_more_full);
    }

    #[test]
    fn extracts_alias_sync_signal_from_stringified_array_and_case_insensitive_act_type() {
        assert!(extract_alias_sync_signal(&json!({
            "alias": "[{\"act_type\":\"ALIAS\"}]"
        })));
    }

    #[test]
    fn extracts_alias_sync_signal_from_ws_controls_envelope() {
        assert!(extract_alias_sync_signal(&json!({
            "controls": [
                {"content": {"act_type": "alias", "act": "update", "data": "{}"}}
            ]
        })));
        assert!(extract_alias_sync_signal(&json!({
            "controls": [
                {"content": "{\"act_type\":\"alias\",\"act\":\"remove\"}"}
            ]
        })));
        assert!(!extract_alias_sync_signal(&json!({
            "controls": [
                {"content": {"act_type": "mute", "act": "set"}}
            ]
        })));
    }

    #[test]
    fn applies_alias_to_last_sender_when_last_sender_id_is_empty() {
        let mut threads = vec![Thread {
            id: "1001".into(),
            name: "Nguyen Van A".into(),
            is_group: false,
            presentation: SidebarPresentation {
                last_sender: "Nguyen Van A".into(),
                last_sender_id: String::new(),
                last_outgoing: false,
                ..Default::default()
            },
            ..Default::default()
        }];
        let aliases = HashMap::from([("1001".to_string(), "Anh Minh".to_string())]);
        apply_contact_aliases_to_threads(&mut threads, &aliases, "");
        assert_eq!(threads[0].presentation.last_sender, "Anh Minh");
        assert_eq!(threads[0].presentation.last_sender_id, "1001");
    }
}
