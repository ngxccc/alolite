pub mod todos;
pub mod topics;
pub mod wire;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::protocol::wire::strip_group_prefix;

pub const DEFAULT_NOTE_COLOR: i32 = -16_777_216;
pub const DEFAULT_REMINDER_COLOR: i32 = -16_245_706;
pub const UNSET_SCHEDULE: i64 = -1;
pub const GROUP_BOARD_SRC: i32 = 1;
pub const GROUP_TOPIC_TYPE_NOTE_OR_REMINDER: i32 = 0;
pub const GROUP_TOPIC_TYPE_MESSAGE: i32 = 2;
pub const GROUP_TOPIC_TYPE_POLL: i32 = 3;
pub const ERROR_CODE_INVALID_GROUP: i64 = 161;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum BoardItemKind {
    #[default]
    Note,
    Reminder,
    PinnedMessage,
    Poll,
    Unknown(i32),
}

impl BoardItemKind {
    pub fn from_board_type(code: i32, has_schedule: bool) -> Self {
        match code {
            1 if has_schedule => Self::Reminder,
            1 => Self::Note,
            2 => Self::PinnedMessage,
            3 => Self::Poll,
            other => Self::Unknown(other),
        }
    }

    pub fn topic_type_code(self) -> i32 {
        match self {
            Self::Note | Self::Reminder => GROUP_TOPIC_TYPE_NOTE_OR_REMINDER,
            Self::PinnedMessage => GROUP_TOPIC_TYPE_MESSAGE,
            Self::Poll => GROUP_TOPIC_TYPE_POLL,
            Self::Unknown(code) => code,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ReminderRepeatMode {
    #[default]
    None,
    Daily,
    Weekly,
    Monthly,
    Yearly,
    Unknown(i32),
}

impl ReminderRepeatMode {
    pub fn from_wire(code: i32) -> Self {
        match code {
            0 => Self::None,
            1 => Self::Daily,
            2 => Self::Weekly,
            3 => Self::Monthly,
            4 => Self::Yearly,
            other => Self::Unknown(other),
        }
    }

    pub fn to_wire(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Daily => 1,
            Self::Weekly => 2,
            Self::Monthly => 3,
            Self::Yearly => 4,
            Self::Unknown(code) => code,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct BoardTopic {
    pub topic_id: String,
    pub group_id: String,
    pub kind: BoardItemKind,
    pub title: String,
    pub creator_id: String,
    pub editor_id: String,
    pub color: i32,
    pub emoji: String,
    pub start_time: i64,
    pub duration: i64,
    pub repeat: ReminderRepeatMode,
    #[serde(default)]
    pub repeat_days: Vec<String>,
    pub is_pinned: bool,
    pub only_me: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub accept_count: u32,
    pub reject_count: u32,
    pub my_response: i32,
    pub raw_params_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PinnedTopicEntry {
    pub topic_id: String,
    pub kind: BoardItemKind,
    pub title: String,
    pub creator_id: String,
    pub order: u32,
    pub created_at: i64,
    pub raw_params_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct GroupBoardPage {
    pub topics: Vec<BoardTopic>,
    pub pinned_topics: Vec<PinnedTopicEntry>,
    pub board_version: i64,
    pub total_count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ReminderResponses {
    pub event_id: String,
    pub accept_members: Vec<String>,
    pub reject_members: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ListGroupBoardRequest {
    pub group_id: String,
    #[serde(default)]
    pub board_type: i32,
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_count")]
    pub count: u32,
}

fn default_page() -> u32 {
    1
}

fn default_count() -> u32 {
    20
}

impl ListGroupBoardRequest {
    pub fn validate(&self) -> Result<()> {
        if strip_group_prefix(self.group_id.trim()).is_empty() {
            bail!("Invalid group ID");
        }
        if self.page == 0 {
            bail!("Invalid board page number");
        }
        if self.count == 0 || self.count > 100 {
            bail!("Invalid board item count");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct SaveGroupTopicRequest {
    pub group_id: String,
    #[serde(default)]
    pub topic_id: Option<String>,
    pub kind: BoardItemKind,
    pub title: String,
    #[serde(default)]
    pub color: Option<i32>,
    #[serde(default)]
    pub emoji: Option<String>,
    #[serde(default)]
    pub start_time: Option<i64>,
    #[serde(default)]
    pub duration: Option<i64>,
    #[serde(default)]
    pub repeat: ReminderRepeatMode,
    #[serde(default)]
    pub repeat_days: Vec<String>,
    #[serde(default)]
    pub pin_to_board: bool,
    #[serde(default)]
    pub only_me: bool,
    #[serde(default)]
    pub raw_params_json: Option<String>,
}

impl SaveGroupTopicRequest {
    pub fn validate(&self) -> Result<()> {
        if strip_group_prefix(self.group_id.trim()).is_empty() {
            bail!("Invalid group ID");
        }
        if self.title.trim().is_empty() {
            bail!("Board item title cannot be empty");
        }
        if !matches!(self.kind, BoardItemKind::Note | BoardItemKind::Reminder) {
            bail!("Invalid board item kind");
        }
        if let Some(topic_id) = &self.topic_id {
            if topic_id.trim().is_empty() {
                bail!("Invalid board topic ID");
            }
        }
        if matches!(self.kind, BoardItemKind::Reminder) {
            if let Some(ts) = self.start_time {
                if ts <= 0 {
                    bail!("Invalid reminder start time");
                }
            }
            for day in &self.repeat_days {
                if !matches!(day.as_str(), "MO" | "TU" | "WE" | "TH" | "FR" | "SA" | "SU") {
                    bail!("Invalid repeat weekday: {day}");
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GroupPinAction {
    Pin {
        topic_id: String,
        topic_type: i32,
    },
    Unpin {
        topic_id: String,
        board_version: i64,
    },
    MultiUnpin {
        topic_ids: Vec<String>,
        board_version: i64,
    },
    Reorder {
        topic_ids: Vec<String>,
        board_version: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct UpdateGroupPinsRequest {
    pub group_id: String,
    pub action: GroupPinAction,
}

impl UpdateGroupPinsRequest {
    pub fn validate(&self) -> Result<()> {
        if strip_group_prefix(self.group_id.trim()).is_empty() {
            bail!("Invalid group ID");
        }
        match &self.action {
            GroupPinAction::Pin { topic_id, .. } | GroupPinAction::Unpin { topic_id, .. } => {
                if topic_id.trim().is_empty() {
                    bail!("Invalid pinned topic ID");
                }
            }
            GroupPinAction::MultiUnpin { topic_ids, .. }
            | GroupPinAction::Reorder { topic_ids, .. } => {
                if topic_ids.is_empty() || topic_ids.iter().any(|id| id.trim().is_empty()) {
                    bail!("Invalid pinned topic list");
                }
            }
        }
        Ok(())
    }
}

pub use topics::{
    fetch_friend_pinned_topics, fetch_group_pinned_topics, get_group_reminder, list_group_board,
    list_group_reminders, list_reminder_responses, multi_unpin_group_topics,
    parse_group_pinned_topics_response, pin_chat_message, pin_group_topic, remove_group_topic,
    reorder_group_pinned_topics, respond_to_reminder, save_group_topic, unpin_chat_message,
    unpin_group_topic, unpin_group_topic_with_type,
};

pub use todos::{
    delete_personal_todo, list_oneone_reminders, list_personal_todos, remove_oneone_reminder,
    save_oneone_reminder, save_personal_todo, update_personal_todo_status, OneOnOneReminder,
    PersonalTodo, PersonalTodoVerifyPage, SaveOneOnOneReminderRequest, SavePersonalTodoRequest,
};
