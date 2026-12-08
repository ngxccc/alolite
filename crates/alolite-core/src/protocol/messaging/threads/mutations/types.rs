use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::wire::{field_str, strip_group_prefix, val_i64, ActionAck};

/// Accepts either a wrapped `conversations` array or a bare array root.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedConversationsWireData {
    #[serde(rename = "conversations")]
    pub conversations: Option<Vec<Value>>,
}

impl PinnedConversationsWireData {
    pub fn entries(&self, root: &Value) -> Vec<Value> {
        self.conversations
            .clone()
            .or_else(|| root.as_array().cloned())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedConversationWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "threadId")]
    pub thread_id_camel: Option<Value>,
    #[serde(rename = "thread_id")]
    pub thread_id_snake: Option<Value>,
}

impl PinnedConversationWireData {
    pub fn thread_id(&self) -> Option<String> {
        crate::protocol::wire::field_str(self.id.as_ref())
            .or_else(|| crate::protocol::wire::field_str(self.thread_id_camel.as_ref()))
            .or_else(|| crate::protocol::wire::field_str(self.thread_id_snake.as_ref()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedThreadRef {
    pub thread_id: String,
    pub is_group: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedControlEvent {
    pub items: Vec<PinnedThreadRef>,
    pub pin: bool,
    pub ts: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteConversationAnchor {
    pub owner_id: String,
    pub cli_msg_id: String,
    pub global_msg_id: String,
}

impl DeleteConversationAnchor {
    pub fn normalized_with_self(&self, own_uin: &str) -> Self {
        let raw_owner = self.owner_id.trim();
        let owner_id = if raw_owner == "0" {
            own_uin.trim().to_string()
        } else {
            raw_owner.to_string()
        };
        Self {
            owner_id,
            cli_msg_id: self.cli_msg_id.trim().to_string(),
            global_msg_id: self.global_msg_id.trim().to_string(),
        }
    }

    pub fn is_valid(&self) -> bool {
        let owner = self.owner_id.trim();
        let cli = self.cli_msg_id.trim();
        let global = self.global_msg_id.trim();
        !owner.is_empty()
            && owner != "0"
            && !cli.is_empty()
            && !cli.starts_with("local_")
            && !cli.starts_with("out_")
            && !global.is_empty()
            && global != "0"
            && !global.starts_with("local_")
            && !global.starts_with("out_")
    }

    pub fn to_wire_json(&self) -> Value {
        json!({
            "ownerId": self.owner_id.trim(),
            "cliMsgId": self.cli_msg_id.trim(),
            "globalMsgId": self.global_msg_id.trim()
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenChatThreadRef {
    pub thread_id: String,
    pub is_group: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenChatSnapshot {
    pub pin_hash: Option<String>,
    pub threads: Vec<HiddenChatThreadRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HiddenChatControlEvent {
    AddRemove {
        add_items: Vec<HiddenChatThreadRef>,
        del_items: Vec<HiddenChatThreadRef>,
    },
    ChangePin {
        pin_hash: String,
    },
    Reset,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchivedChatItemWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "type")]
    pub thread_type: Option<Value>,
}

impl ArchivedChatItemWireData {
    pub fn to_ref(&self) -> Option<ArchivedThreadRef> {
        let raw_id = field_str(self.id.as_ref())?;
        let clean = strip_group_prefix(&raw_id).trim().to_string();
        if clean.is_empty() || clean == "0" {
            return None;
        }
        let is_group = val_i64(self.thread_type.as_ref()).is_some_and(|t| t == 1);
        Some(ArchivedThreadRef {
            thread_id: clean,
            is_group,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchivedChatListWireData {
    pub version: Option<Value>,
    pub items: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchivedChatUpdateWireData {
    pub version: Option<Value>,
    #[serde(alias = "needResync", alias = "needSync")]
    pub need_resync: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedThreadRef {
    pub thread_id: String,
    pub is_group: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchivedChatSnapshot {
    pub version: i64,
    pub items: Vec<ArchivedThreadRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchivedChatUpdateAck {
    pub version: i64,
    pub need_resync: bool,
    pub ack: ActionAck,
}

impl ArchivedChatUpdateAck {
    pub fn is_ok(&self) -> bool {
        self.ack.is_ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedChatControlEvent {
    pub version: i64,
    pub items: Vec<ArchivedThreadRef>,
    pub ts: i64,
}
