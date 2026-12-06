use crate::protocol::registry::ws;
use crate::protocol::wire::{parse_control_data, pick_str, strip_group_prefix, val_bool};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingTypingEvent {
    pub thread_id: String,
    pub sender_id: String,
    pub is_group: bool,
    pub is_typing: bool,
}

fn is_typing_cmd(cmd: u16) -> bool {
    matches!(
        cmd,
        ws::PUSH_STATUS_1_1
            | ws::PUSH_STATUS_GROUP
            | ws::CTRL_PUSH_CTRL
            | ws::CTRL_ACTION
            | ws::CTRL_PULL_CTRL
    )
}

fn parse_single_typing_item(cmd: u16, item: &Value, self_uin: &str) -> Option<IncomingTypingEvent> {
    let act = pick_str(item, &["act", "action", "type"]).unwrap_or_default();
    let act_lower = act.trim().to_ascii_lowercase();
    let nested = parse_control_data(item.get("data"));
    let payload = if nested.is_object() { &nested } else { item };

    let explicit_typing = val_bool(payload.get("isTyping"))
        .or_else(|| val_bool(payload.get("is_typing")))
        .or_else(|| val_bool(item.get("isTyping")))
        .or_else(|| val_bool(item.get("is_typing")));

    let is_typing_act =
        act_lower == "typing" || act_lower == "typing_group" || act_lower == "is_typing";
    if !is_typing_act
        && !(matches!(cmd, ws::PUSH_STATUS_1_1 | ws::PUSH_STATUS_GROUP)
            && act_lower.is_empty()
            && explicit_typing.is_some())
    {
        return None;
    }

    let sender_id = pick_str(
        payload,
        &[
            "uid",
            "uidFrom",
            "senderId",
            "sender_id",
            "userId",
            "fromUid",
            "idFrom",
        ],
    )
    .or_else(|| {
        pick_str(
            item,
            &[
                "uid",
                "uidFrom",
                "senderId",
                "sender_id",
                "userId",
                "fromUid",
                "idFrom",
            ],
        )
    })?;
    let sender_id = sender_id.trim().to_string();
    if sender_id.is_empty() || sender_id == "0" || (!self_uin.is_empty() && sender_id == self_uin) {
        return None;
    }

    let raw_gid = pick_str(payload, &["gid", "groupId", "grid", "group_id"])
        .or_else(|| pick_str(item, &["gid", "groupId", "grid", "group_id"]));
    let gid = raw_gid
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "0");

    let (thread_id, is_group) = if let Some(gid) = gid {
        (format!("g{}", strip_group_prefix(&gid)), true)
    } else if cmd == ws::PUSH_STATUS_GROUP || act_lower == "typing_group" {
        return None;
    } else {
        (sender_id.clone(), false)
    };

    let is_typing = explicit_typing.unwrap_or(true);
    Some(IncomingTypingEvent {
        thread_id,
        sender_id,
        is_group,
        is_typing,
    })
}

pub fn parse_typing_events(
    cmd: u16,
    data_node: &Value,
    self_uin: &str,
) -> Vec<IncomingTypingEvent> {
    if !is_typing_cmd(cmd) {
        return Vec::new();
    }

    let mut out = Vec::new();
    if let Some(actions) = data_node.get("actions").and_then(Value::as_array) {
        for item in actions {
            if let Some(ev) = parse_single_typing_item(cmd, item, self_uin) {
                out.push(ev);
            }
        }
        return out;
    }

    for item in crate::protocol::wire::iter_control_items(data_node) {
        if let Some(actions) = item.get("actions").and_then(Value::as_array) {
            for sub in actions {
                if let Some(ev) = parse_single_typing_item(cmd, sub, self_uin) {
                    out.push(ev);
                }
            }
        } else if let Some(ev) = parse_single_typing_item(cmd, item, self_uin) {
            out.push(ev);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_1_1_and_group_typing_events_and_ignores_self() {
        let one_to_one = json!({
            "actions": [
                { "act": "typing", "data": { "uid": "2001", "isTyping": true } },
                { "act": "typing", "data": { "uid": "9999" } },
                { "act": "seen", "data": { "uid": "2002" } }
            ]
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_1_1, &one_to_one, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "2001".into(),
                sender_id: "2001".into(),
                is_group: false,
                is_typing: true,
            }]
        );

        let group = json!({
            "actions": [
                { "act": "typing", "data": "{\"uid\":\"3001\",\"gid\":\"88888\"}" }
            ]
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_GROUP, &group, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "g88888".into(),
                sender_id: "3001".into(),
                is_group: true,
                is_typing: true,
            }]
        );
    }
}
