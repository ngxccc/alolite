//! Reaction wire payload and event decoders.

use serde_json::Value;

use super::icons::{emoji_for_type, icon_to_emoji, type_for_icon};
use super::ledger::add;
use super::types::{
    LegacyReactionWireData, ReactionContentWireData, ReactionEvent, ReactionEventWireData,
    ReactionSummary, ReactionTargetWireData,
};
use crate::wire::WireData;

fn id(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn count(value: &Value) -> Option<(u64, bool)> {
    if value.as_str() == Some("9k+") {
        return Some((9001, true));
    }
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| *n > 0)
        .map(|n| (n, false))
}

impl LegacyReactionWireData {
    pub fn icon(&self) -> Option<&str> {
        self.r_icon.as_ref().and_then(Value::as_str)
    }

    pub fn count(&self) -> (u64, bool) {
        self.count.as_ref().and_then(count).unwrap_or((1, false))
    }
}

impl ReactionTargetWireData {
    pub fn message_id(&self) -> String {
        id(self.global_msg_id.as_ref())
    }

    pub fn client_message_id(&self) -> String {
        id(self.client_msg_id.as_ref())
    }
}

impl ReactionContentWireData {
    pub fn r_type(&self) -> Option<i32> {
        self.r_type
            .as_ref()
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
    }

    pub fn targets(&self) -> &[Value] {
        self.r_msg.as_deref().unwrap_or_default()
    }

    pub fn r_icon(&self) -> Option<&str> {
        self.r_icon.as_ref().and_then(Value::as_str)
    }
}

impl ReactionEventWireData {
    pub fn sender_id(&self) -> String {
        id(self.uid_from.as_ref())
    }

    pub fn timestamp(&self) -> i64 {
        self.ts
            .as_ref()
            .and_then(|v| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok()))
            .unwrap_or(0)
    }

    pub fn thread_id(&self) -> String {
        if self.has_nested_params() {
            id(self.msg_key.as_ref())
        } else {
            id(self.id_to.as_ref())
        }
    }

    pub fn has_nested_params(&self) -> bool {
        self.content
            .as_ref()
            .and_then(|c| c.get("params"))
            .is_some()
    }

    pub fn reaction_content(&self) -> Option<ReactionContentWireData> {
        let outer = self.content.as_ref()?;
        let value = outer.get("params").unwrap_or(outer);
        let value = match value {
            Value::String(s) => serde_json::from_str::<Value>(s).ok()?,
            other => other.clone(),
        };
        Some(ReactionContentWireData::from_value(&value))
    }
}

/// An absent/null payload is not an authoritative clear; callers must preserve that distinction.
pub fn parse_reactions(value: &Value) -> Vec<ReactionSummary> {
    let root = value.get("reacts").unwrap_or(value);
    let payload = root.get("reactions").unwrap_or(root);
    let mut out = Vec::new();
    if let Some(users) = payload.as_object() {
        for (key, val) in users {
            if let Some(types) = val.as_object() {
                for (kind, v) in types {
                    let Ok(kind) = kind.parse::<i32>() else {
                        continue;
                    };
                    if kind < 0 {
                        continue;
                    }
                    if let Some((n, lower)) = count(v) {
                        add(
                            &mut out,
                            Some(kind),
                            emoji_for_type(kind).into(),
                            n,
                            lower,
                            Some(key),
                        );
                    }
                }
            } else if let Ok(kind) = key.parse::<i32>() {
                if kind >= 0 {
                    if let Some((n, lower)) = count(val) {
                        add(
                            &mut out,
                            Some(kind),
                            emoji_for_type(kind).into(),
                            n,
                            lower,
                            None,
                        );
                    }
                }
            }
        }
    } else if let Some(items) = payload.as_array() {
        for item in items {
            let wire = LegacyReactionWireData::from_value(item);
            let icon = item.as_str().or_else(|| wire.icon());
            let Some(icon) = icon else { continue };
            let kind = type_for_icon(icon);
            let emoji = kind.map(emoji_for_type).unwrap_or(icon).to_owned();
            let (n, lower) = wire.count();
            add(&mut out, kind, emoji, n, lower, None);
        }
    }
    out.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.r_type.cmp(&b.r_type))
            .then_with(|| a.emoji.cmp(&b.emoji))
    });
    out
}

pub fn parse_reaction_events(value: &Value) -> Vec<ReactionEvent> {
    if let Some(items) = value.as_array() {
        return items.iter().flat_map(parse_reaction_events).collect();
    }
    let wire = ReactionEventWireData::from_value(value);
    if wire.reacts.is_some() || wire.react_groups.is_some() {
        let mut events = Vec::new();
        for item in wire.reacts.iter().flatten() {
            let mut item = item.clone();
            let uid_from = id(item.get("uidFrom"));
            if !uid_from.is_empty() && uid_from != "0" {
                item["idTo"] = Value::String(uid_from);
            }
            events.extend(parse_reaction_events(&item));
        }
        for item in wire.react_groups.iter().flatten() {
            let mut item = item.clone();
            let group_id = id(item.get("idTo"));
            if group_id.is_empty() {
                continue;
            }
            item["idTo"] = Value::String(format!("g{group_id}"));
            events.extend(parse_reaction_events(&item));
        }
        return events;
    }
    if let Some(items) = &wire.reactions {
        return items.iter().flat_map(parse_reaction_events).collect();
    }
    if let Some(items) = &wire.messages {
        return items
            .iter()
            .filter(|item| item.get("msgType").and_then(Value::as_str) == Some("chat.reaction"))
            .flat_map(parse_reaction_events)
            .collect();
    }
    let Some(content) = wire.reaction_content() else {
        return Vec::new();
    };
    let Some(r_type) = content.r_type() else {
        return Vec::new();
    };
    if r_type < -1 {
        return Vec::new();
    }
    let sender_id = wire.sender_id();
    if sender_id.is_empty() {
        return Vec::new();
    }
    let mut thread_id = wire.thread_id();
    if thread_id == "0" {
        thread_id = sender_id.clone();
    }
    if thread_id.is_empty() {
        return Vec::new();
    }
    content
        .targets()
        .iter()
        .filter_map(|target| {
            let target = ReactionTargetWireData::from_value(target);
            let mut message_id = target.message_id();
            let client_message_id = target.client_message_id();
            if message_id == "0" {
                message_id.clear();
            }
            if message_id.is_empty() && (client_message_id.is_empty() || client_message_id == "0") {
                return None;
            }
            Some(ReactionEvent {
                message_id,
                client_message_id,
                thread_id: thread_id.clone(),
                sender_id: sender_id.clone(),
                event_id: {
                    let mid = id(wire.msg_id.as_ref());
                    if !mid.is_empty() && mid != "0" {
                        mid
                    } else {
                        id(wire.action_id.as_ref())
                    }
                },
                client_event_id: id(wire.cli_msg_id.as_ref()),
                r_type,
                emoji: content
                    .r_icon()
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| icon_to_emoji(s).to_string())
                    .unwrap_or_else(|| emoji_for_type(r_type).to_string()),
                historical: false,
                ts: wire.timestamp(),
            })
        })
        .collect()
}
