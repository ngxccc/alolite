use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PollOption {
    pub option_id: i64,
    pub content: String,
    pub votes: u32,
    pub voted: bool,
    pub voters: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PollDetail {
    pub poll_id: i64,
    pub group_id: String,
    pub creator: String,
    pub question: String,
    pub options: Vec<PollOption>,
    pub allow_multi_choices: bool,
    pub allow_add_new_option: bool,
    pub is_anonymous: bool,
    pub is_hide_vote_preview: bool,
    pub is_closed: bool,
    pub poll_type: i32,
    pub created_time: i64,
    pub expired_time: i64,
    pub total_votes: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CreatePollRequest {
    pub group_id: String,
    pub question: String,
    pub options: Vec<String>,
    #[serde(default)]
    pub allow_multi_choices: bool,
    #[serde(default)]
    pub allow_add_new_option: bool,
    #[serde(default)]
    pub is_anonymous: bool,
    #[serde(default)]
    pub is_hide_vote_preview: bool,
    #[serde(default)]
    pub expired_time: i64,
    #[serde(default)]
    pub pin_to_board: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum PollUpdateAction {
    Created,
    Voted,
    OptionAdded,
    Ended,
    #[default]
    Updated,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PollRealtimeUpdate {
    pub poll_id: i64,
    pub group_id: String,
    pub question: Option<String>,
    pub action: PollUpdateAction,
    pub detail: Option<PollDetail>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollOptionWireData {
    #[serde(rename = "option_id", alias = "optionId", alias = "id")]
    pub option_id: Option<Value>,
    #[serde(rename = "content", alias = "text", alias = "title")]
    pub content: Option<Value>,
    #[serde(rename = "votes", alias = "vote_count", alias = "voteCount")]
    pub votes: Option<Value>,
    #[serde(rename = "voted", alias = "is_voted", alias = "isVoted")]
    pub voted: Option<Value>,
    #[serde(rename = "voters", alias = "voter_ids", alias = "voterIds")]
    pub voters: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PollDetailWireData {
    #[serde(rename = "poll_id", alias = "pollId", alias = "id")]
    pub poll_id: Option<Value>,
    #[serde(rename = "group_id", alias = "groupId", alias = "grid")]
    pub group_id: Option<Value>,
    #[serde(rename = "creator", alias = "creatorUid", alias = "creatorId")]
    pub creator: Option<Value>,
    #[serde(rename = "question", alias = "title")]
    pub question: Option<Value>,
    #[serde(rename = "options")]
    pub options: Option<Vec<Value>>,
    #[serde(rename = "allow_multi_choices", alias = "allowMultiChoices")]
    pub allow_multi_choices: Option<Value>,
    #[serde(rename = "allow_add_new_option", alias = "allowAddNewOption")]
    pub allow_add_new_option: Option<Value>,
    #[serde(rename = "is_anonymous", alias = "isAnonymous")]
    pub is_anonymous: Option<Value>,
    #[serde(rename = "is_hide_vote_preview", alias = "isHideVotePreview")]
    pub is_hide_vote_preview: Option<Value>,
    #[serde(
        rename = "is_closed",
        alias = "isClosed",
        alias = "closed",
        alias = "is_ended",
        alias = "ended"
    )]
    pub is_closed: Option<Value>,
    #[serde(rename = "poll_type", alias = "pollType")]
    pub poll_type: Option<Value>,
    #[serde(rename = "created_time", alias = "createdTime")]
    pub created_time: Option<Value>,
    #[serde(rename = "expired_time", alias = "expiredTime")]
    pub expired_time: Option<Value>,
    #[serde(rename = "total_votes", alias = "totalVotes")]
    pub total_votes: Option<Value>,
}
