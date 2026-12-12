use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct ReactionSummary {
    pub emoji: String,
    pub count: u64,
    pub reactor_ids: Vec<String>,
    pub r_type: Option<i32>,
    pub count_is_lower_bound: bool,
    pub reactor_counts: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct ReactionEvent {
    pub message_id: String,
    pub client_message_id: String,
    pub thread_id: String,
    pub sender_id: String,
    pub event_id: String,
    pub client_event_id: String,
    pub r_type: i32,
    pub emoji: String,
    pub ts: i64,
    pub historical: bool,
}

/// Persisted per-reactor ledger. IDs deduplicate replay; chronological replay handles old pages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct ReactionVersion {
    pub ts: i64,
    pub event_id: String,
    pub client_event_id: String,
    pub events: Vec<ReactionEvent>,
    pub covered_events: Vec<ReactionEvent>,
    pub baseline: BTreeMap<i32, u64>,
    pub ledger_initialized: bool,
    pub snapshot_baseline: bool,
}

/// Legacy reaction list entry; absent `count` means a single reaction.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyReactionWireData {
    #[serde(rename = "rIcon")]
    pub r_icon: Option<Value>,
    #[serde(rename = "count")]
    pub count: Option<Value>,
}

/// Both `gMsgID` and `cMsgID` are retained because either may be the only local match.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReactionTargetWireData {
    #[serde(rename = "gMsgID")]
    pub global_msg_id: Option<Value>,
    #[serde(rename = "cMsgID")]
    pub client_msg_id: Option<Value>,
}

/// Reaction content payload; `rType == -1` clears all reactions from the sender.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReactionContentWireData {
    #[serde(rename = "rType")]
    pub r_type: Option<Value>,
    #[serde(rename = "rMsg")]
    pub r_msg: Option<Vec<Value>>,
    #[serde(rename = "rIcon")]
    pub r_icon: Option<Value>,
}

/// Reaction event envelope; nested `content.params` selects `msgKey` for the thread id instead of `idTo`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReactionEventWireData {
    #[serde(rename = "uidFrom")]
    pub uid_from: Option<Value>,
    #[serde(rename = "msgKey")]
    pub msg_key: Option<Value>,
    #[serde(rename = "idTo")]
    pub id_to: Option<Value>,
    #[serde(rename = "actionId")]
    pub action_id: Option<Value>,
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "ts")]
    pub ts: Option<Value>,
    #[serde(rename = "content")]
    pub content: Option<Value>,
    #[serde(rename = "reacts")]
    pub reacts: Option<Vec<Value>>,
    #[serde(rename = "reactGroups")]
    pub react_groups: Option<Vec<Value>>,
    #[serde(rename = "reactions")]
    pub reactions: Option<Vec<Value>>,
    #[serde(rename = "messages")]
    pub messages: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactSeenOutcome {
    Ack,
    TerminalStop(i64),
    Retryable(i64),
}

/// Persist source and capture watermark independently of the transient network-fresh bit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(default)]
pub struct ReactionSnapshotProvenance {
    pub source: String,
    pub captured_at_ms: i64,
}

/// Persist unresolved events to avoid reporting complete reaction coverage after a missed lookup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReactionCoverage {
    pub unresolved: Vec<ReactionEvent>,
}
