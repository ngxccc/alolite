use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::messaging::model::DeliveryState;
use crate::registry::ws;
use crate::wire::{strip_group_prefix, unwrap_data, val_i64, wire_identity, WireData};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingDeliveryUpdate {
    pub thread_id: String,
    pub msg_id: String,
    pub delivery: DeliveryState,
    pub seen_uids: Vec<String>,
    pub delivered_uids: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct DeliveredItemWireData {
    #[serde(rename = "msgId")]
    msg_id: Option<Value>,
    #[serde(rename = "realMsgId")]
    real_msg_id: Option<Value>,
    #[serde(rename = "groupId", alias = "gid", alias = "grid")]
    group_id: Option<Value>,
    #[serde(rename = "idTo")]
    id_to: Option<Value>,
    #[serde(rename = "deliveredUids")]
    delivered_uids: Vec<Value>,
    #[serde(rename = "seenUids")]
    seen_uids: Vec<Value>,
    seen: Option<Value>,
}

impl DeliveredItemWireData {
    fn resolved_msg_id(&self) -> Option<String> {
        wire_identity(self.real_msg_id.as_ref()).or_else(|| wire_identity(self.msg_id.as_ref()))
    }

    fn group_id(&self) -> Option<String> {
        wire_identity(self.group_id.as_ref())
    }

    fn group_or_id_to(&self) -> Option<String> {
        self.group_id()
            .or_else(|| wire_identity(self.id_to.as_ref()))
    }

    fn non_self_uids(list: &[Value], self_uin: &str) -> Vec<String> {
        list.iter()
            .filter_map(|v| wire_identity(Some(v)))
            .filter(|uid| self_uin.is_empty() || uid != self_uin)
            .collect()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct UserSeenItemWireData {
    #[serde(rename = "idTo")]
    id_to: Option<Value>,
    #[serde(rename = "msgId")]
    msg_id: Option<Value>,
    #[serde(rename = "realMsgId")]
    real_msg_id: Option<Value>,
}

impl UserSeenItemWireData {
    fn thread_id(&self) -> Option<String> {
        wire_identity(self.id_to.as_ref())
    }

    fn resolved_msg_id(&self) -> Option<String> {
        wire_identity(self.real_msg_id.as_ref()).or_else(|| wire_identity(self.msg_id.as_ref()))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct GroupSeenItemWireData {
    #[serde(rename = "groupId", alias = "gid", alias = "grid")]
    group_id: Option<Value>,
    #[serde(rename = "msgId")]
    msg_id: Option<Value>,
    #[serde(rename = "realMsgId")]
    real_msg_id: Option<Value>,
    #[serde(rename = "seenUids")]
    seen_uids: Vec<Value>,
}

impl GroupSeenItemWireData {
    fn group_id(&self) -> Option<String> {
        wire_identity(self.group_id.as_ref())
    }

    fn resolved_msg_id(&self) -> Option<String> {
        wire_identity(self.real_msg_id.as_ref()).or_else(|| wire_identity(self.msg_id.as_ref()))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PushStatusEnvelopeWireData {
    delivereds: Vec<Value>,
    seens: Vec<Value>,
    #[serde(rename = "groupSeens")]
    group_seens: Vec<Value>,
}

pub fn parse_delivery_status_events(
    cmd: u16,
    data_node: &Value,
    self_uin: &str,
) -> Vec<IncomingDeliveryUpdate> {
    if !matches!(
        cmd,
        ws::PUSH_STATUS_1_1
            | ws::PUSH_STATUS_GROUP
            | ws::GET_LAST_DELIVER_SEEN
            | ws::GET_LAST_SEEN_CHAT_CONTAINER
            | ws::E2EE_DELIVER_SEEN_ONEONE
            | ws::E2EE_DELIVER_SEEN_GROUP
    ) {
        return Vec::new();
    }

    let raw_root = unwrap_data(data_node);
    let parsed_root;
    let root = match raw_root {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                parsed_root = serde_json::from_str::<Value>(trimmed).unwrap_or(Value::Null);
                &parsed_root
            } else {
                raw_root
            }
        }
        other => other,
    };
    let envelope = PushStatusEnvelopeWireData::from_value(root);
    let mut out = Vec::new();

    let is_group_cmd = matches!(cmd, ws::PUSH_STATUS_GROUP | ws::E2EE_DELIVER_SEEN_GROUP);

    if matches!(
        cmd,
        ws::PUSH_STATUS_1_1
            | ws::GET_LAST_DELIVER_SEEN
            | ws::GET_LAST_SEEN_CHAT_CONTAINER
            | ws::E2EE_DELIVER_SEEN_ONEONE
    ) {
        for raw in &envelope.delivereds {
            let item = DeliveredItemWireData::from_value(raw);
            if item.group_id().is_some() {
                continue;
            }
            let Some(msg_id) = item.resolved_msg_id() else {
                continue;
            };
            let peer_delivered =
                DeliveredItemWireData::non_self_uids(&item.delivered_uids, self_uin);
            let peer_seen = DeliveredItemWireData::non_self_uids(&item.seen_uids, self_uin);
            let Some(thread_id) = peer_delivered
                .first()
                .or_else(|| peer_seen.first())
                .cloned()
            else {
                continue;
            };
            let delivery = if val_i64(item.seen.as_ref()) == Some(1) || !peer_seen.is_empty() {
                DeliveryState::Read
            } else {
                DeliveryState::Delivered
            };
            let seen_uids = if delivery == DeliveryState::Read {
                if peer_seen.is_empty() {
                    vec![thread_id.clone()]
                } else {
                    peer_seen
                }
            } else {
                Vec::new()
            };
            out.push(IncomingDeliveryUpdate {
                thread_id,
                msg_id,
                delivery,
                seen_uids,
                delivered_uids: peer_delivered,
            });
        }

        for raw in &envelope.seens {
            let item = UserSeenItemWireData::from_value(raw);
            let Some(thread_id) = item.thread_id() else {
                continue;
            };
            if !self_uin.is_empty() && thread_id == self_uin {
                continue;
            }
            let Some(msg_id) = item.resolved_msg_id() else {
                continue;
            };
            out.push(IncomingDeliveryUpdate {
                seen_uids: vec![thread_id.clone()],
                delivered_uids: Vec::new(),
                thread_id,
                msg_id,
                delivery: DeliveryState::Read,
            });
        }
    }

    if is_group_cmd
        || !envelope.group_seens.is_empty()
        || envelope
            .delivereds
            .iter()
            .any(|raw| DeliveredItemWireData::from_value(raw).group_id().is_some())
    {
        for raw in &envelope.delivereds {
            let item = DeliveredItemWireData::from_value(raw);
            let Some(gid) = (if is_group_cmd {
                item.group_or_id_to()
            } else {
                item.group_id()
            }) else {
                continue;
            };
            let Some(msg_id) = item.resolved_msg_id() else {
                continue;
            };
            let peer_delivered =
                DeliveredItemWireData::non_self_uids(&item.delivered_uids, self_uin);
            let peer_seen = DeliveredItemWireData::non_self_uids(&item.seen_uids, self_uin);
            if peer_delivered.is_empty() && peer_seen.is_empty() {
                continue;
            }
            let delivery = if !peer_seen.is_empty() {
                DeliveryState::Read
            } else {
                DeliveryState::Delivered
            };
            out.push(IncomingDeliveryUpdate {
                thread_id: format!("g{}", strip_group_prefix(&gid)),
                msg_id,
                delivery,
                seen_uids: if delivery == DeliveryState::Read {
                    peer_seen
                } else {
                    Vec::new()
                },
                delivered_uids: peer_delivered,
            });
        }

        for raw in &envelope.group_seens {
            let item = GroupSeenItemWireData::from_value(raw);
            let Some(gid) = item.group_id() else {
                continue;
            };
            let Some(msg_id) = item.resolved_msg_id() else {
                continue;
            };
            let peer_seen = DeliveredItemWireData::non_self_uids(&item.seen_uids, self_uin);
            if peer_seen.is_empty() {
                continue;
            }
            out.push(IncomingDeliveryUpdate {
                thread_id: format!("g{}", strip_group_prefix(&gid)),
                msg_id,
                delivery: DeliveryState::Read,
                seen_uids: peer_seen,
                delivered_uids: Vec::new(),
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_one_to_one_delivered_and_seen_when_push_status_1_1_arrives() {
        let payload = json!({
            "delivereds": [
                {
                    "msgId": "1001",
                    "realMsgId": "50001",
                    "seen": 0,
                    "deliveredUids": ["2001"],
                    "seenUids": []
                }
            ],
            "seens": [
                {
                    "idTo": "2002",
                    "msgId": "1002",
                    "realMsgId": "50002"
                }
            ]
        });

        assert_eq!(
            parse_delivery_status_events(ws::PUSH_STATUS_1_1, &payload, "9999"),
            vec![
                IncomingDeliveryUpdate {
                    thread_id: "2001".into(),
                    msg_id: "50001".into(),
                    delivery: DeliveryState::Delivered,
                    seen_uids: vec![],
                    delivered_uids: vec!["2001".into()],
                },
                IncomingDeliveryUpdate {
                    thread_id: "2002".into(),
                    msg_id: "50002".into(),
                    delivery: DeliveryState::Read,
                    seen_uids: vec!["2002".into()],
                    delivered_uids: vec![],
                },
            ]
        );
    }

    #[test]
    fn parses_group_delivered_and_seen_when_push_status_group_arrives() {
        let payload = json!({
            "delivereds": [
                {
                    "groupId": "777",
                    "msgId": "60001",
                    "deliveredUids": ["9999", "3001"],
                    "seenUids": []
                },
                {
                    "groupId": "777",
                    "msgId": "60002",
                    "deliveredUids": ["9999"],
                    "seenUids": []
                }
            ],
            "groupSeens": [
                {
                    "groupId": "777",
                    "msgId": "60003",
                    "seenUids": ["3002"]
                }
            ]
        });

        assert_eq!(
            parse_delivery_status_events(ws::PUSH_STATUS_GROUP, &payload, "9999"),
            vec![
                IncomingDeliveryUpdate {
                    thread_id: "g777".into(),
                    msg_id: "60001".into(),
                    delivery: DeliveryState::Delivered,
                    seen_uids: vec![],
                    delivered_uids: vec!["3001".into()],
                },
                IncomingDeliveryUpdate {
                    thread_id: "g777".into(),
                    msg_id: "60003".into(),
                    delivery: DeliveryState::Read,
                    seen_uids: vec!["3002".into()],
                    delivered_uids: vec![],
                },
            ]
        );
    }

    #[test]
    fn ignores_delivery_status_when_command_is_not_push_status() {
        let payload = json!({
            "seens": [{ "idTo": "2002", "msgId": "50002" }]
        });
        assert!(parse_delivery_status_events(ws::CTRL_ACTION, &payload, "9999").is_empty());
    }

    #[test]
    fn parses_stringified_group_status_and_get_last_deliver_seen() {
        let stringified = json!({
            "data": r#"{"groupSeens":[{"groupId":"777","realMsgId":"60002","seenUids":["2001","9999"]}]}"#
        });
        let updates = parse_delivery_status_events(ws::GET_LAST_DELIVER_SEEN, &stringified, "9999");
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].thread_id, "g777");
        assert_eq!(updates[0].msg_id, "60002");
        assert_eq!(updates[0].seen_uids, vec!["2001".to_string()]);
    }
}
