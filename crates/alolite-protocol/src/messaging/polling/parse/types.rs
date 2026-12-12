use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentTextWireData {
    #[serde(rename = "action")]
    pub action: Option<Value>,
    #[serde(rename = "title")]
    pub title: Option<Value>,
    #[serde(rename = "params")]
    pub params: Option<Value>,
    #[serde(rename = "href")]
    pub href: Option<Value>,
    #[serde(rename = "description")]
    pub description: Option<Value>,
    #[serde(rename = "caption")]
    pub caption: Option<Value>,
    #[serde(rename = "text")]
    pub text: Option<Value>,
    #[serde(rename = "msg")]
    pub msg: Option<Value>,
    #[serde(rename = "fileName")]
    pub file_name: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "thumb")]
    pub thumb_url: Option<Value>,
}

/// Normalizes numeric and string `msgType` spellings into `chat.*` tokens; unknown numbers keep decimal form.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageTypeWireData {
    #[serde(rename = "msgType")]
    pub msg_type: Option<Value>,
    #[serde(rename = "messageType")]
    pub message_type: Option<Value>,
    #[serde(rename = "type")]
    pub entry_type: Option<Value>,
}

/// Embedded sticker card; a bare `id` only counts as a sticker when a category key is present.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerContentWireData {
    #[serde(rename = "catId")]
    pub cat_id: Option<Value>,
    #[serde(rename = "cateId")]
    pub cate_id: Option<Value>,
    #[serde(rename = "stickerId")]
    pub sticker_id: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "type")]
    pub sticker_type: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RawContentWireData {
    #[serde(rename = "content")]
    pub content: Option<Value>,
    #[serde(rename = "message")]
    pub message: Option<Value>,
    #[serde(rename = "msg")]
    pub msg: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QuoteWireData {
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "globalMsgId")]
    pub global_msg_id: Option<Value>,
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "fromD")]
    pub from_d: Option<Value>,
    #[serde(rename = "dName")]
    pub d_name: Option<Value>,
    #[serde(rename = "ownerId")]
    pub owner_id: Option<Value>,
    #[serde(rename = "fromUid")]
    pub from_uid: Option<Value>,
    #[serde(rename = "uidFrom")]
    pub uid_from: Option<Value>,
    #[serde(rename = "msg")]
    pub msg: Option<Value>,
    #[serde(rename = "message")]
    pub message: Option<Value>,
    #[serde(rename = "content")]
    pub content: Option<Value>,
    #[serde(rename = "attach")]
    pub attach: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UndoTargetRef {
    pub server_id: Option<String>,
    pub client_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UndoContentWireData {
    #[serde(rename = "globalMsgId")]
    pub global_msg_id: Option<Value>,
    #[serde(rename = "globalMsgIdUndo")]
    pub global_msg_id_undo: Option<Value>,
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "msgIdUndo")]
    pub msg_id_undo: Option<Value>,
    #[serde(rename = "realMsgId")]
    pub real_msg_id: Option<Value>,
    #[serde(rename = "undoMsgId")]
    pub undo_msg_id: Option<Value>,
    #[serde(rename = "rMsgId")]
    pub r_msg_id: Option<Value>,
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "cliMsgIdUndo")]
    pub cli_msg_id_undo: Option<Value>,
    #[serde(rename = "rClientMsgId")]
    pub r_client_msg_id: Option<Value>,
    #[serde(rename = "clientId")]
    pub client_id: Option<Value>,
    #[serde(rename = "params")]
    pub params: Option<Value>,
    #[serde(rename = "data")]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatMessageWireData {
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "cliMsgId")]
    pub cli_msg_id: Option<Value>,
    #[serde(rename = "globalMsgId")]
    pub global_msg_id: Option<Value>,
    #[serde(rename = "lastMsgId")]
    pub last_msg_id: Option<Value>,
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "clientId")]
    pub client_id: Option<Value>,
    #[serde(rename = "client_message_id")]
    pub client_message_id: Option<Value>,
    #[serde(rename = "uidFrom")]
    pub uid_from: Option<Value>,
    #[serde(rename = "fromUid")]
    pub from_uid: Option<Value>,
    #[serde(rename = "fromId")]
    pub from_id: Option<Value>,
    #[serde(rename = "senderId")]
    pub sender_id: Option<Value>,
    #[serde(rename = "sender")]
    pub sender: Option<Value>,
    #[serde(rename = "dName")]
    pub d_name: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name: Option<Value>,
    #[serde(rename = "fromName")]
    pub from_name: Option<Value>,
    #[serde(rename = "senderName")]
    pub sender_name: Option<Value>,
    #[serde(rename = "isOutgoing")]
    pub is_outgoing: Option<Value>,
    #[serde(rename = "is_outgoing")]
    pub is_outgoing_snake: Option<Value>,
    #[serde(rename = "ts")]
    pub ts: Option<Value>,
    #[serde(rename = "sendTime")]
    pub send_time: Option<Value>,
    #[serde(rename = "serverTime")]
    pub server_time: Option<Value>,
    #[serde(rename = "time")]
    pub time: Option<Value>,
    #[serde(rename = "quote")]
    pub quote: Option<Value>,
}
