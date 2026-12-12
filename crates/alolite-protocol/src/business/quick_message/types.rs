use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct QuickMessageItem {
    pub id: i64,
    pub keyword: String,
    pub title: String,
    #[serde(default)]
    pub message_params: Option<String>,
    pub msg_type: i32,
    #[serde(default)]
    pub media_json: Option<String>,
    #[serde(skip)]
    pub raw_json: String,
    pub created_ts: i64,
    pub updated_ts: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct QuickMessagesSnapshot {
    pub items: Vec<QuickMessageItem>,
    pub version: i64,
    #[serde(default)]
    pub cursor: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct QuickMessageCreateDraft {
    pub keyword: String,
    pub title: String,
    #[serde(default)]
    pub media_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(tag = "mode", content = "media_json", rename_all = "snake_case")]
pub enum QuickMessageMediaUpdate {
    #[default]
    PreserveExisting,
    Clear,
    Replace(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct QuickMessageUpdateDraft {
    pub keyword: String,
    pub title: String,
    #[serde(default)]
    pub media: QuickMessageMediaUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickMessageListResult {
    NotModified { version: i64, cursor: i64 },
    FullSnapshot(QuickMessagesSnapshot),
    AmbiguousOrRegressed { server_version: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickMessageMutationResult {
    pub item: QuickMessageItem,
    pub version: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickMessageDeleteResult {
    pub item_ids: Vec<i64>,
    pub version: Option<i64>,
}
