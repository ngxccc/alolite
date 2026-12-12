use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::registry::ws;
use crate::wire::{
    parse_control_data, strip_group_prefix, unwrap_data, val_bool, wire_identity, WireData,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingTypingEvent {
    pub thread_id: String,
    pub sender_id: String,
    pub is_group: bool,
    pub is_typing: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct TypingPayloadWireData {
    #[serde(
        alias = "uid",
        alias = "uidFrom",
        alias = "senderId",
        alias = "sender_id",
        alias = "userId",
        alias = "fromUid",
        alias = "idFrom"
    )]
    uid: Option<Value>,
    #[serde(alias = "gid", alias = "groupId", alias = "grid", alias = "group_id")]
    gid: Option<Value>,
    #[serde(alias = "isTyping", alias = "is_typing")]
    is_typing: Option<Value>,
}

impl TypingPayloadWireData {
    fn sender_id(&self) -> Option<String> {
        wire_identity(self.uid.as_ref())
    }

    fn group_id(&self) -> Option<String> {
        wire_identity(self.gid.as_ref())
    }

    fn explicit_typing(&self) -> Option<bool> {
        val_bool(self.is_typing.as_ref())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct TypingItemWireData {
    #[serde(alias = "act", alias = "action", alias = "type")]
    act: Option<String>,
    act_type: Option<String>,
    data: Option<Value>,
    #[serde(flatten)]
    fields: TypingPayloadWireData,
}

fn is_live_typing_cmd(cmd: u16) -> bool {
    matches!(
        cmd,
        ws::PUSH_STATUS_1_1 | ws::PUSH_STATUS_GROUP | ws::CTRL_PUSH_CTRL | ws::CTRL_ACTION
    )
}

fn parse_typing_data_value(raw: Option<&Value>) -> Value {
    let parsed = parse_control_data(raw);
    if parsed.is_object() {
        return parsed;
    }
    if let Some(text) = raw.and_then(Value::as_str) {
        let trimmed = text.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('{') && !trimmed.starts_with('[') {
            if let Ok(wrapped) = serde_json::from_str::<Value>(&format!("{{{trimmed}}}")) {
                if wrapped.is_object() {
                    return wrapped;
                }
            }
        }
    }
    Value::Null
}

fn parse_single_typing_item(cmd: u16, item: &Value, self_uin: &str) -> Option<IncomingTypingEvent> {
    let wire = TypingItemWireData::from_value(item);
    let act_lower = wire
        .act
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let act_type_lower = wire
        .act_type
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();

    let nested_val = parse_typing_data_value(wire.data.as_ref());
    let nested = if nested_val.is_object() {
        TypingPayloadWireData::from_value(&nested_val)
    } else {
        TypingPayloadWireData::default()
    };

    let explicit_typing = nested
        .explicit_typing()
        .or_else(|| wire.fields.explicit_typing());

    let is_typing_act = matches!(
        act_lower.as_str(),
        "typing" | "gtyping" | "typing_group" | "is_typing"
    ) || act_type_lower == "typing";
    let implicit_push_typing = matches!(cmd, ws::PUSH_STATUS_1_1 | ws::PUSH_STATUS_GROUP)
        && act_lower.is_empty()
        && act_type_lower.is_empty()
        && explicit_typing.is_some();
    if !is_typing_act && !implicit_push_typing {
        return None;
    }

    let sender_id = nested.sender_id().or_else(|| wire.fields.sender_id())?;
    if !self_uin.is_empty() && sender_id == self_uin {
        return None;
    }

    let gid = nested.group_id().or_else(|| wire.fields.group_id());
    let is_group_hint =
        cmd == ws::PUSH_STATUS_GROUP || act_lower == "gtyping" || act_lower == "typing_group";
    let (thread_id, is_group) = if let Some(gid) = gid {
        (format!("g{}", strip_group_prefix(&gid)), true)
    } else if is_group_hint {
        return None;
    } else {
        (sender_id.clone(), false)
    };

    Some(IncomingTypingEvent {
        thread_id,
        sender_id,
        is_group,
        is_typing: explicit_typing.unwrap_or(true),
    })
}

fn collect_actions(cmd: u16, node: &Value, self_uin: &str, out: &mut Vec<IncomingTypingEvent>) {
    if let Some(actions) = node.get("actions").and_then(Value::as_array) {
        for item in actions {
            if let Some(ev) = parse_single_typing_item(cmd, item, self_uin) {
                out.push(ev);
            }
        }
    }
}

pub fn parse_typing_events(
    cmd: u16,
    data_node: &Value,
    self_uin: &str,
) -> Vec<IncomingTypingEvent> {
    if !is_live_typing_cmd(cmd) {
        return Vec::new();
    }

    let decoded_node = if data_node.is_string() {
        Some(parse_typing_data_value(Some(data_node)))
    } else {
        None
    };
    let effective_node = decoded_node
        .as_ref()
        .filter(|v| !v.is_null())
        .unwrap_or(data_node);

    let has_direct_action = ["act", "action", "type", "act_type"]
        .iter()
        .any(|key| effective_node.get(*key).is_some());
    let unwrapped = if has_direct_action {
        effective_node
    } else {
        unwrap_data(effective_node)
    };
    let decoded_unwrapped = if unwrapped.is_string() {
        Some(parse_typing_data_value(Some(unwrapped)))
    } else {
        None
    };
    let root = decoded_unwrapped
        .as_ref()
        .filter(|v| !v.is_null())
        .unwrap_or(unwrapped);

    let mut out = Vec::new();
    collect_actions(cmd, root, self_uin, &mut out);

    for item in crate::wire::iter_control_items(root) {
        let decoded_item = if item.is_string() {
            Some(parse_typing_data_value(Some(item)))
        } else {
            None
        };
        let effective_item = decoded_item
            .as_ref()
            .filter(|v| !v.is_null())
            .unwrap_or(item);
        if effective_item
            .get("actions")
            .and_then(Value::as_array)
            .is_some()
        {
            if !std::ptr::eq(effective_item, root) {
                collect_actions(cmd, effective_item, self_uin, &mut out);
            }
        } else if let Some(ev) = parse_single_typing_item(cmd, effective_item, self_uin) {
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
    fn parses_ctrl_action_602_when_data_is_braceless_json_for_1_1_and_group() {
        let payload = json!({
            "actions": [
                {
                    "act_type": "typing",
                    "act": "typing",
                    "data": "\"uid\":\"2001\",\"ts\":\"1700000000\",\"isPC\":1"
                },
                {
                    "act_type": "typing",
                    "act": "gtyping",
                    "data": "\"uid\":\"3001\",\"gid\":\"88888\",\"ts\":\"1700000001\",\"isPC\":0"
                }
            ]
        });
        assert_eq!(
            parse_typing_events(ws::CTRL_ACTION, &payload, "9999"),
            vec![
                IncomingTypingEvent {
                    thread_id: "2001".into(),
                    sender_id: "2001".into(),
                    is_group: false,
                    is_typing: true,
                },
                IncomingTypingEvent {
                    thread_id: "g88888".into(),
                    sender_id: "3001".into(),
                    is_group: true,
                    is_typing: true,
                },
            ]
        );
    }

    #[test]
    fn parses_one_to_one_typing_when_push_status_1_1_has_action() {
        let payload = json!({
            "actions": [
                { "act": "typing", "data": { "uid": "2001", "isTyping": true } },
                { "act": "seen", "data": { "uid": "2002" } }
            ]
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_1_1, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "2001".into(),
                sender_id: "2001".into(),
                is_group: false,
                is_typing: true,
            }]
        );
    }

    #[test]
    fn ignores_typing_when_sender_is_self_or_zero() {
        let payload = json!({
            "actions": [
                { "act": "typing", "data": { "uid": "9999" } },
                { "act": "typing", "data": { "uid": "0" } },
                { "act": "typing", "data": { "uid": "   " } }
            ]
        });
        assert!(parse_typing_events(ws::PUSH_STATUS_1_1, &payload, "9999").is_empty());
    }

    #[test]
    fn parses_group_typing_when_data_is_stringified_json() {
        let payload = json!({
            "actions": [
                { "act": "typing", "data": "{\"uid\":\"3001\",\"gid\":\"88888\"}" }
            ]
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_GROUP, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "g88888".into(),
                sender_id: "3001".into(),
                is_group: true,
                is_typing: true,
            }]
        );
    }

    #[test]
    fn ignores_group_typing_when_gid_is_missing() {
        let push_group_payload = json!({
            "actions": [
                { "act": "typing", "data": { "uid": "3001" } },
                { "act": "gtyping", "data": { "uid": "3002" } }
            ]
        });
        assert!(parse_typing_events(ws::PUSH_STATUS_GROUP, &push_group_payload, "9999").is_empty());

        let ctrl_group_payload = json!({
            "actions": [{ "act_type": "typing", "act": "gtyping", "data": "\"uid\":\"3002\"" }]
        });
        assert!(parse_typing_events(ws::CTRL_ACTION, &ctrl_group_payload, "9999").is_empty());
    }

    #[test]
    fn parses_is_typing_false_when_explicitly_set() {
        let payload = json!({
            "actions": [
                { "act": "typing", "data": { "uid": "2001", "isTyping": false } }
            ]
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_1_1, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "2001".into(),
                sender_id: "2001".into(),
                is_group: false,
                is_typing: false,
            }]
        );
    }

    #[test]
    fn parses_push_status_when_act_is_empty_and_is_typing_is_present() {
        let payload = json!({
            "uid": "2005",
            "is_typing": true
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_1_1, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "2005".into(),
                sender_id: "2005".into(),
                is_group: false,
                is_typing: true,
            }]
        );
    }

    #[test]
    fn parses_ctrl_push_typing_when_act_type_is_used() {
        let payload = json!({
            "controls": [
                {
                    "content": {
                        "act_type": "typing",
                        "data": "{\"uid\":\"4001\",\"gid\":\"777\"}"
                    }
                }
            ]
        });
        assert_eq!(
            parse_typing_events(ws::CTRL_PUSH_CTRL, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "g777".into(),
                sender_id: "4001".into(),
                is_group: true,
                is_typing: true,
            }]
        );
    }

    #[test]
    fn ignores_typing_when_command_is_offline_pull_or_non_typing() {
        let payload = json!({
            "actions": [{ "act": "typing", "data": { "uid": "2001" } }]
        });
        assert!(parse_typing_events(ws::CTRL_PULL_CTRL, &payload, "9999").is_empty());
        assert!(parse_typing_events(ws::PUSH_MSG_1_1, &payload, "9999").is_empty());
    }

    #[test]
    fn unwraps_nested_data_envelope_when_present() {
        let payload = json!({
            "data": {
                "data": {
                    "actions": [{ "act": "typing", "data": { "uid": "5001" } }]
                }
            }
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_1_1, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "5001".into(),
                sender_id: "5001".into(),
                is_group: false,
                is_typing: true,
            }]
        );
    }

    #[test]
    fn parses_flat_single_item_when_action_and_data_are_top_level() {
        let payload = json!({
            "act": "typing",
            "data": { "uid": "6001", "isTyping": true }
        });
        assert_eq!(
            parse_typing_events(ws::PUSH_STATUS_1_1, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "6001".into(),
                sender_id: "6001".into(),
                is_group: false,
                is_typing: true,
            }]
        );
    }

    #[test]
    fn parses_ctrl_action_602_when_data_node_is_json_string() {
        let payload = Value::String(
            r#"{"actions":[{"act_type":"typing","act":"typing","data":"\"uid\":\"2001\",\"ts\":\"1700000000\",\"isPC\":1"}]}"#
                .to_string(),
        );
        assert_eq!(
            parse_typing_events(ws::CTRL_ACTION, &payload, "9999"),
            vec![IncomingTypingEvent {
                thread_id: "2001".into(),
                sender_id: "2001".into(),
                is_group: false,
                is_typing: true,
            }]
        );
    }
}
