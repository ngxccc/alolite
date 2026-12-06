use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::protocol::messaging::model::MessageKind;
use crate::protocol::messaging::reactions::resolve_target_msg_type;
use crate::protocol::messaging::threads::ChatMessage;
use crate::protocol::wire::{
    field_str, strip_group_prefix, unwrap_data, val_i64, val_u64, ErrorEnvelopeWireData, WireData,
};

use super::{
    BoardItemKind, BoardTopic, PinnedTopicEntry, ReminderRepeatMode, ReminderResponses,
    SaveGroupTopicRequest, DEFAULT_NOTE_COLOR, DEFAULT_REMINDER_COLOR, ERROR_CODE_INVALID_GROUP,
    GROUP_BOARD_SRC, GROUP_TOPIC_TYPE_MESSAGE, GROUP_TOPIC_TYPE_NOTE_OR_REMINDER, UNSET_SCHEDULE,
};

pub fn ensure_board_ok_code(resp: &Value, context: &str) -> Result<()> {
    let envelope = ErrorEnvelopeWireData::parse(resp);
    let code = val_i64(envelope.error_code.as_ref()).unwrap_or(0);
    if code == 0 {
        return Ok(());
    }
    if code == ERROR_CODE_INVALID_GROUP {
        bail!("Group does not exist or access denied (error_code=161)");
    }
    let message = field_str(envelope.error_message.as_ref()).unwrap_or_default();
    let detail = if message.is_empty() {
        format!("error_code={code}")
    } else {
        format!("error_code={code} ({message})")
    };
    bail!("{context} failed: {detail}")
}

pub fn merge_topic_params_json(req: &SaveGroupTopicRequest) -> String {
    let mut map = req
        .raw_params_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    map.insert("title".to_string(), json!(req.title.trim()));
    if req.only_me {
        map.insert("onlyMe".to_string(), json!(1));
    } else {
        map.remove("onlyMe");
    }
    Value::Object(map).to_string()
}

fn pin_message_fallback_title(msg: &ChatMessage) -> String {
    let text = msg.text.trim();
    if !text.is_empty() {
        return text.to_string();
    }
    if let Some(title) = msg
        .link_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return title.to_string();
    }
    match msg.kind {
        MessageKind::Photo => "[Hình ảnh]".to_string(),
        MessageKind::Video => "[Video]".to_string(),
        MessageKind::Voice => "[Tin nhắn thoại]".to_string(),
        MessageKind::Sticker => "[Nhãn dán]".to_string(),
        MessageKind::File => "[Tập tin]".to_string(),
        MessageKind::Gif => "[GIF]".to_string(),
        MessageKind::Location => "[Vị trí]".to_string(),
        MessageKind::Contact => "[Danh thiếp]".to_string(),
        MessageKind::Link => msg
            .link_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("[Liên kết]")
            .to_string(),
        _ => "[Tin nhắn]".to_string(),
    }
}

pub fn build_pin_message_params(msg: &ChatMessage, self_uin: &str) -> Result<Value> {
    let global_id = msg.id.trim();
    if global_id.is_empty()
        || global_id.starts_with("local_")
        || global_id.starts_with("out_")
        || global_id.starts_with('.')
    {
        bail!("Cannot pin an unconfirmed local message");
    }
    if msg.is_recalled || msg.kind == MessageKind::Recall {
        bail!("Cannot pin a recalled message");
    }

    let client_id = {
        let trimmed = msg.client_message_id.trim();
        if !trimmed.is_empty() {
            trimmed.to_string()
        } else if msg.ts > 0 {
            msg.ts.to_string()
        } else {
            global_id.to_string()
        }
    };
    let sender_uid = msg
        .sender_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "0")
        .unwrap_or_else(|| self_uin.trim());
    let title = pin_message_fallback_title(msg);

    let mut map = Map::new();
    map.insert("client_msg_id".to_string(), json!(client_id));
    map.insert("global_msg_id".to_string(), json!(global_id));
    map.insert("senderUid".to_string(), json!(sender_uid));
    map.insert("senderName".to_string(), json!(msg.sender.trim()));
    map.insert("msg_type".to_string(), json!(resolve_target_msg_type(msg)));
    map.insert("title".to_string(), json!(title));
    if let Some(href) = msg
        .link_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        map.insert("href".to_string(), json!(href));
        map.insert("linkCaption".to_string(), json!(title));
    }
    if let Some(thumb) = msg
        .link_thumb
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        map.insert("thumb".to_string(), json!(thumb));
    }
    if let Some(poll_id) = msg.poll_id {
        map.insert("pollId".to_string(), json!(poll_id));
    }
    Ok(Value::Object(map))
}

pub fn build_group_pin_message_payload(group_id: &str, params: &Value, imei: &str) -> Value {
    let grid = strip_group_prefix(group_id.trim());
    json!({
        "grid": grid,
        "type": GROUP_TOPIC_TYPE_MESSAGE,
        "color": DEFAULT_NOTE_COLOR,
        "emoji": "",
        "startTime": UNSET_SCHEDULE,
        "duration": UNSET_SCHEDULE,
        "params": params.to_string(),
        "pinAct": 1,
        "repeat": 0,
        "src": GROUP_BOARD_SRC,
        "imei": imei,
    })
}

pub fn build_one_on_one_pin_message_payload(
    uid: &str,
    params: &Value,
    version: i64,
    topic_type: i32,
) -> Value {
    let clean_uid = strip_group_prefix(uid.trim()).trim_start_matches('u');
    json!({
        "conversationId": clean_uid,
        "topic": {
            "color": DEFAULT_NOTE_COLOR,
            "duration": UNSET_SCHEDULE,
            "emoji": "",
            "params": params.to_string(),
            "pinAct": 1,
            "repeat": 0,
            "src": -1,
            "startTime": UNSET_SCHEDULE,
            "type": topic_type,
        },
        "version": version,
        "lang": "vi",
    })
}

pub fn find_matching_pinned_topic_ref(
    raw_items: &[Value],
    entries: &[PinnedTopicEntry],
    msg: &ChatMessage,
) -> Option<(String, i32)> {
    let msg_id = msg.id.trim();
    let client_id = msg.client_message_id.trim();
    let poll_id_str = msg.poll_id.map(|id| id.to_string());

    for (idx, item) in raw_items.iter().enumerate() {
        let entry = entries.get(idx);
        let topic_wire = TopicWireData::from_value(item);
        let (params_obj, _) = decode_params_object(topic_wire.params.as_ref());
        let topic_id = field_str(topic_wire.id.as_ref())
            .or_else(|| field_str(params_obj.get("topicId")))
            .or_else(|| entry.map(|e| e.topic_id.clone()))
            .unwrap_or_default();
        if topic_id.is_empty() {
            continue;
        }
        let topic_type = val_i64(topic_wire.topic_type.as_ref())
            .map(|v| v as i32)
            .or_else(|| entry.map(|e| e.kind.topic_type_code()))
            .unwrap_or(GROUP_TOPIC_TYPE_MESSAGE);

        let global_match = !msg_id.is_empty()
            && ([
                field_str(params_obj.get("global_msg_id")),
                field_str(params_obj.get("globalMsgId")),
                field_str(params_obj.get("msgId")),
                field_str(params_obj.get("msg_id")),
            ]
            .into_iter()
            .flatten()
            .any(|v| v == msg_id)
                || topic_id == msg_id);

        let client_match = !client_id.is_empty()
            && [
                field_str(params_obj.get("client_msg_id")),
                field_str(params_obj.get("cliMsgId")),
                field_str(params_obj.get("clientMsgId")),
            ]
            .into_iter()
            .flatten()
            .any(|v| v == client_id);

        let poll_match = poll_id_str.as_deref().is_some_and(|pid| {
            topic_id == pid || field_str(params_obj.get("pollId")).as_deref() == Some(pid)
        });

        if global_match || client_match || poll_match {
            return Some((topic_id, topic_type));
        }
    }

    None
}

pub fn build_save_topic_payload(req: &SaveGroupTopicRequest, imei: &str) -> Value {
    let grid = strip_group_prefix(req.group_id.trim());
    let is_reminder = matches!(req.kind, BoardItemKind::Reminder);
    let is_update = req.topic_id.is_some();

    let color = req.color.unwrap_or(if is_reminder && !is_update {
        DEFAULT_REMINDER_COLOR
    } else {
        DEFAULT_NOTE_COLOR
    });
    let emoji = req.emoji.clone().unwrap_or_default();
    let start_time = if is_reminder {
        req.start_time.unwrap_or(UNSET_SCHEDULE)
    } else {
        UNSET_SCHEDULE
    };
    let duration = req.duration.unwrap_or(UNSET_SCHEDULE);
    let repeat = if is_reminder { req.repeat.to_wire() } else { 0 };
    let pin_act = if is_update {
        if req.pin_to_board {
            1
        } else {
            2
        }
    } else if req.pin_to_board {
        1
    } else {
        0
    };
    let params_str = merge_topic_params_json(req);

    let mut payload = Map::new();
    payload.insert("grid".to_string(), json!(grid));
    payload.insert("type".to_string(), json!(GROUP_TOPIC_TYPE_NOTE_OR_REMINDER));
    payload.insert("color".to_string(), json!(color));
    payload.insert("emoji".to_string(), json!(emoji));
    payload.insert("startTime".to_string(), json!(start_time));
    payload.insert("duration".to_string(), json!(duration));
    payload.insert("params".to_string(), json!(params_str));
    payload.insert("pinAct".to_string(), json!(pin_act));
    payload.insert("repeat".to_string(), json!(repeat));
    if is_reminder {
        if let Some(rule_json) = build_repeat_rule_json(req.repeat, &req.repeat_days) {
            payload.insert("repeatRule".to_string(), json!(rule_json));
        }
    }
    payload.insert("imei".to_string(), json!(imei));

    if let Some(topic_id) = &req.topic_id {
        payload.insert("topicId".to_string(), json!(topic_id.trim()));
    } else {
        payload.insert("src".to_string(), json!(GROUP_BOARD_SRC));
    }

    Value::Object(payload)
}

const CANONICAL_WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

fn normalize_weekdays(days: &[String]) -> Vec<String> {
    CANONICAL_WEEKDAYS
        .iter()
        .filter(|code| days.iter().any(|d| d.trim().eq_ignore_ascii_case(code)))
        .map(|code| (*code).to_string())
        .collect()
}

pub(crate) fn build_repeat_rule_json(
    repeat: ReminderRepeatMode,
    repeat_days: &[String],
) -> Option<String> {
    let rule = match repeat {
        ReminderRepeatMode::Daily => "RRULE:FREQ=DAILY;INTERVAL=1;".to_string(),
        ReminderRepeatMode::Weekly => {
            let normalized = normalize_weekdays(repeat_days);
            if normalized.is_empty() {
                "RRULE:FREQ=WEEKLY;INTERVAL=1;".to_string()
            } else {
                format!(
                    "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY={};",
                    normalized.join(",")
                )
            }
        }
        ReminderRepeatMode::Monthly => "RRULE:FREQ=MONTHLY;INTERVAL=1;".to_string(),
        ReminderRepeatMode::Yearly => "RRULE:FREQ=YEARLY;INTERVAL=1;".to_string(),
        ReminderRepeatMode::None | ReminderRepeatMode::Unknown(_) => return None,
    };
    Some(json!([rule]).to_string())
}

pub(crate) fn parse_rrule_by_day(raw: Option<&Value>) -> Vec<String> {
    let Some(val) = raw else {
        return Vec::new();
    };
    let rules: Vec<String> = match val {
        Value::Array(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('[') {
                serde_json::from_str::<Vec<String>>(trimmed).unwrap_or_default()
            } else if trimmed.starts_with("RRULE:") {
                vec![trimmed.to_owned()]
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    };
    for rule in rules {
        let Some(body) = rule.trim().strip_prefix("RRULE:") else {
            continue;
        };
        for part in body.split(';') {
            if let Some(by_day) = part.trim().strip_prefix("BYDAY=") {
                let raw_days: Vec<String> = by_day
                    .split(',')
                    .map(|s| s.trim().to_ascii_uppercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                let normalized = normalize_weekdays(&raw_days);
                if !normalized.is_empty() {
                    return normalized;
                }
            }
        }
    }
    Vec::new()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TopicWireData {
    #[serde(alias = "topicId", alias = "topic_id", alias = "eventId")]
    pub id: Option<Value>,
    #[serde(alias = "groupId", alias = "group_id", alias = "grid")]
    pub group_id: Option<Value>,
    #[serde(rename = "type", alias = "topicType")]
    pub topic_type: Option<Value>,
    #[serde(
        alias = "creatorId",
        alias = "creator_id",
        alias = "creatorUid",
        alias = "creator"
    )]
    pub creator_id: Option<Value>,
    #[serde(alias = "editorId", alias = "editor_id", alias = "editorUid")]
    pub editor_id: Option<Value>,
    pub color: Option<Value>,
    pub emoji: Option<Value>,
    #[serde(alias = "startTime", alias = "start_time")]
    pub start_time: Option<Value>,
    pub duration: Option<Value>,
    pub repeat: Option<Value>,
    #[serde(rename = "repeatRule")]
    pub repeat_rule: Option<Value>,
    #[serde(rename = "repeatData")]
    pub repeat_data: Option<Value>,
    #[serde(rename = "onlyMe")]
    pub only_me: Option<Value>,
    #[serde(alias = "createTime", alias = "created_at", alias = "created_time")]
    pub create_time: Option<Value>,
    #[serde(alias = "editTime", alias = "updated_at")]
    pub edit_time: Option<Value>,
    pub params: Option<Value>,
    #[serde(alias = "responseMem")]
    pub response_mem: Option<Value>,
    #[serde(alias = "isPinned", alias = "pinAct")]
    pub is_pinned: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct BoardListItemWireData {
    #[serde(alias = "boardType", alias = "board_type")]
    pub board_type: Option<Value>,
    pub data: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct BoardListResponseWireData {
    pub items: Option<Vec<Value>>,
    pub count: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PinListResponseWireData {
    pub items: Option<Vec<Value>>,
    pub topics: Option<Vec<Value>>,
    pub data: Option<Vec<Value>>,
    #[serde(alias = "boardVersion", alias = "board_version", alias = "version")]
    pub board_version: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ReminderResponsesWireData {
    #[serde(alias = "acceptMember", alias = "accept_member")]
    pub accept_member: Option<Vec<Value>>,
    #[serde(alias = "rejectMember", alias = "reject_member")]
    pub reject_member: Option<Vec<Value>>,
}

pub(super) fn decode_params_object(raw_params: Option<&Value>) -> (Value, Option<String>) {
    match raw_params {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                (Value::Null, None)
            } else {
                let parsed = serde_json::from_str::<Value>(trimmed).unwrap_or(Value::Null);
                (parsed, Some(trimmed.to_string()))
            }
        }
        Some(v) if v.is_object() => (v.clone(), Some(v.to_string())),
        _ => (Value::Null, None),
    }
}

pub fn parse_topic_value(
    value: &Value,
    fallback_group_id: &str,
    board_type_hint: Option<i32>,
) -> Option<BoardTopic> {
    let wire = TopicWireData::from_value(value);
    let (params_obj, raw_params_json) = decode_params_object(wire.params.as_ref());

    let topic_id = field_str(wire.id.as_ref())
        .or_else(|| field_str(params_obj.get("topicId")))
        .or_else(|| field_str(params_obj.get("pollId")))
        .or_else(|| field_str(value.get("poll_id")))
        .unwrap_or_default();
    if topic_id.is_empty() {
        return None;
    }

    let start_time = val_i64(wire.start_time.as_ref()).unwrap_or(UNSET_SCHEDULE);
    let duration = val_i64(wire.duration.as_ref()).unwrap_or(UNSET_SCHEDULE);
    let repeat_code = val_i64(wire.repeat.as_ref()).unwrap_or(0) as i32;
    let has_schedule = start_time > 0;

    let kind = if let Some(bt) = board_type_hint {
        BoardItemKind::from_board_type(bt, has_schedule)
    } else {
        match val_i64(wire.topic_type.as_ref()).unwrap_or(0) as i32 {
            2 => BoardItemKind::PinnedMessage,
            3 => BoardItemKind::Poll,
            0 if has_schedule => BoardItemKind::Reminder,
            0 => BoardItemKind::Note,
            other => BoardItemKind::Unknown(other),
        }
    };

    let title = field_str(params_obj.get("title"))
        .or_else(|| field_str(value.get("question")))
        .or_else(|| field_str(params_obj.get("question")))
        .or_else(|| field_str(params_obj.get("content")))
        .or_else(|| field_str(params_obj.get("msg")))
        .unwrap_or_default();

    let only_me = val_i64(params_obj.get("onlyMe")).unwrap_or(0) == 1
        || params_obj
            .get("onlyMe")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        || val_i64(wire.only_me.as_ref()).unwrap_or(0) == 1
        || wire
            .only_me
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false)
        || field_str(params_obj.get("audience")).as_deref() == Some("onlyMe");

    let (accept_count, reject_count, my_response) = wire
        .response_mem
        .as_ref()
        .map(|rm| {
            (
                val_u64(rm.get("acceptMember")).unwrap_or(0) as u32,
                val_u64(rm.get("rejectMember")).unwrap_or(0) as u32,
                val_i64(rm.get("myResp")).unwrap_or(0) as i32,
            )
        })
        .unwrap_or((0, 0, 0));

    let is_pinned = match wire.is_pinned.as_ref() {
        Some(Value::Bool(b)) => *b,
        Some(v) => val_i64(Some(v)).unwrap_or(0) == 1,
        None => false,
    };

    let group_id = field_str(wire.group_id.as_ref())
        .map(|s| strip_group_prefix(&s).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| strip_group_prefix(fallback_group_id).to_string());

    let repeat_days = {
        let from_rule = parse_rrule_by_day(wire.repeat_rule.as_ref());
        if from_rule.is_empty() {
            parse_rrule_by_day(wire.repeat_data.as_ref())
        } else {
            from_rule
        }
    };

    Some(BoardTopic {
        topic_id,
        group_id,
        kind,
        title,
        creator_id: field_str(wire.creator_id.as_ref()).unwrap_or_default(),
        editor_id: field_str(wire.editor_id.as_ref()).unwrap_or_default(),
        color: val_i64(wire.color.as_ref()).unwrap_or(DEFAULT_NOTE_COLOR as i64) as i32,
        emoji: field_str(wire.emoji.as_ref()).unwrap_or_default(),
        start_time,
        duration,
        repeat: ReminderRepeatMode::from_wire(repeat_code),
        repeat_days,
        is_pinned,
        only_me,
        created_at: val_i64(wire.create_time.as_ref()).unwrap_or(0),
        updated_at: val_i64(wire.edit_time.as_ref()).unwrap_or(0),
        accept_count,
        reject_count,
        my_response,
        raw_params_json,
    })
}

pub fn parse_board_list_response(resp: &Value, group_id: &str) -> Result<(Vec<BoardTopic>, u32)> {
    ensure_board_ok_code(resp, "list_group_board")?;
    let data = unwrap_data(resp);
    let wire = BoardListResponseWireData::from_value(data);
    let raw_items = wire
        .items
        .or_else(|| data.as_array().cloned())
        .unwrap_or_default();

    let mut topics = Vec::with_capacity(raw_items.len());
    for entry in &raw_items {
        let item_wire = BoardListItemWireData::from_value(entry);
        let board_type = val_i64(item_wire.board_type.as_ref()).map(|v| v as i32);
        let inner = item_wire.data.as_ref().unwrap_or(entry);
        if let Some(topic) = parse_topic_value(inner, group_id, board_type) {
            topics.push(topic);
        }
    }
    let count = val_u64(wire.count.as_ref())
        .map(|v| v as u32)
        .unwrap_or(topics.len() as u32);
    Ok((topics, count))
}

pub fn parse_group_reminders_response(resp: &Value, group_id: &str) -> Result<Vec<BoardTopic>> {
    ensure_board_ok_code(resp, "list_group_reminders")?;
    let raw_data = unwrap_data(resp);
    let data = match raw_data {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        other => other.clone(),
    };
    let items = data
        .as_array()
        .cloned()
        .or_else(|| data.get("items").and_then(Value::as_array).cloned())
        .unwrap_or_default();

    Ok(items
        .iter()
        .filter_map(|item| {
            let item_wire = BoardListItemWireData::from_value(item);
            let board_type = val_i64(item_wire.board_type.as_ref()).map(|v| v as i32);
            let unwrapped_inner;
            let inner = match item_wire.data.as_ref() {
                Some(Value::String(s)) => {
                    unwrapped_inner = serde_json::from_str::<Value>(s).unwrap_or(Value::Null);
                    &unwrapped_inner
                }
                Some(v) => v,
                None => item,
            };
            let mut topic = parse_topic_value(inner, group_id, board_type.or(Some(1)))?;
            topic.kind = BoardItemKind::Reminder;
            Some(topic)
        })
        .collect())
}

pub fn parse_pin_list_entries(resp: &Value) -> Result<(Vec<PinnedTopicEntry>, i64, Vec<Value>)> {
    ensure_board_ok_code(resp, "list_group_pins")?;
    let data = unwrap_data(resp);
    let wire = PinListResponseWireData::from_value(data);
    let board_version = val_i64(wire.board_version.as_ref()).unwrap_or(0);
    let raw_items = wire
        .items
        .or(wire.topics)
        .or(wire.data)
        .or_else(|| data.as_array().cloned())
        .unwrap_or_default();

    let mut entries = Vec::with_capacity(raw_items.len());
    for (idx, item) in raw_items.iter().enumerate() {
        let topic_wire = TopicWireData::from_value(item);
        let (params_obj, raw_params_json) = decode_params_object(topic_wire.params.as_ref());
        let topic_id = field_str(topic_wire.id.as_ref())
            .or_else(|| field_str(params_obj.get("topicId")))
            .or_else(|| field_str(params_obj.get("globalMsgId")))
            .or_else(|| field_str(params_obj.get("msgId")))
            .unwrap_or_default();
        if topic_id.is_empty() {
            continue;
        }
        let start_time = val_i64(topic_wire.start_time.as_ref()).unwrap_or(UNSET_SCHEDULE);
        let kind = match val_i64(topic_wire.topic_type.as_ref()).unwrap_or(0) as i32 {
            2 => BoardItemKind::PinnedMessage,
            3 => BoardItemKind::Poll,
            0 if start_time > 0 => BoardItemKind::Reminder,
            0 => BoardItemKind::Note,
            other => BoardItemKind::Unknown(other),
        };
        let title = field_str(params_obj.get("title"))
            .or_else(|| field_str(params_obj.get("content")))
            .or_else(|| field_str(params_obj.get("msg")))
            .unwrap_or_else(|| "[Mục đã ghim]".to_string());
        entries.push(PinnedTopicEntry {
            topic_id,
            kind,
            title,
            creator_id: field_str(topic_wire.creator_id.as_ref()).unwrap_or_default(),
            order: idx as u32,
            created_at: val_i64(topic_wire.create_time.as_ref()).unwrap_or(0),
            raw_params_json,
        });
    }

    Ok((entries, board_version, raw_items))
}

pub fn parse_reminder_responses(resp: &Value, event_id: &str) -> Result<ReminderResponses> {
    ensure_board_ok_code(resp, "list_reminder_responses")?;
    let data = unwrap_data(resp);
    let wire = ReminderResponsesWireData::from_value(data);
    let to_uids = |list: Option<Vec<Value>>| -> Vec<String> {
        list.unwrap_or_default()
            .iter()
            .filter_map(|v| field_str(Some(v)))
            .filter(|s| !s.is_empty())
            .collect()
    };
    Ok(ReminderResponses {
        event_id: event_id.to_string(),
        accept_members: to_uids(wire.accept_member),
        reject_members: to_uids(wire.reject_member),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_topic_payload_enforces_group_prefix_defaults_and_opaque_params() {
        let req = SaveGroupTopicRequest {
            group_id: "g123456".to_string(),
            topic_id: None,
            kind: BoardItemKind::Note,
            title: "  Nội quy nhóm  ".to_string(),
            color: None,
            emoji: None,
            start_time: None,
            duration: None,
            repeat: ReminderRepeatMode::None,
            repeat_days: Vec::new(),
            pin_to_board: true,
            only_me: false,
            raw_params_json: Some(r#"{"title":"Old","customKey":42}"#.to_string()),
        };
        req.validate().unwrap();
        let payload = build_save_topic_payload(&req, "imei-1");

        assert_eq!(payload["grid"], "123456");
        assert_eq!(payload["color"], DEFAULT_NOTE_COLOR);
        assert_eq!(payload["startTime"], -1);
        assert_eq!(payload["duration"], -1);
        assert_eq!(payload["repeat"], 0);
        assert_eq!(payload["pinAct"], 1);
        assert_eq!(payload["src"], 1);
        let params: Value = serde_json::from_str(payload["params"].as_str().unwrap()).unwrap();
        assert_eq!(params["title"], "Nội quy nhóm");
        assert_eq!(params["customKey"], 42);
        assert!(params.get("onlyMe").is_none());
    }

    #[test]
    fn save_reminder_update_sets_only_me_and_unpin_act_two() {
        let req = SaveGroupTopicRequest {
            group_id: "g999".to_string(),
            topic_id: Some("topic-7".to_string()),
            kind: BoardItemKind::Reminder,
            title: "Họp tuần".to_string(),
            color: None,
            emoji: Some("clock".to_string()),
            start_time: Some(1_765_000_000_000),
            duration: None,
            repeat: ReminderRepeatMode::Weekly,
            repeat_days: vec!["MO".to_string(), "FR".to_string()],
            pin_to_board: false,
            only_me: true,
            raw_params_json: None,
        };
        req.validate().unwrap();
        let payload = build_save_topic_payload(&req, "imei-2");

        assert_eq!(payload["topicId"], "topic-7");
        assert_eq!(payload["pinAct"], 2);
        assert_eq!(payload["repeat"], 2);
        assert_eq!(
            payload["repeatRule"],
            r#"["RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,FR;"]"#
        );
        assert_eq!(payload["startTime"], 1_765_000_000_000i64);
        assert!(payload.get("src").is_none());
        let params: Value = serde_json::from_str(payload["params"].as_str().unwrap()).unwrap();
        assert_eq!(params["onlyMe"], 1);
    }

    #[test]
    fn parse_board_list_handles_double_encoded_params_and_mixed_types() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "count": 2,
                "items": [
                    {
                        "boardType": 1,
                        "data": {
                            "id": 1001,
                            "type": 0,
                            "color": -16777216,
                            "startTime": -1,
                            "duration": -1,
                            "repeat": 0,
                            "creatorId": "user-1",
                            "params": "{\"title\":\"Ghi chú 1\",\"extra\":\"keep\"}"
                        }
                    },
                    {
                        "boardType": 1,
                        "data": {
                            "id": "rem-2",
                            "type": 0,
                            "startTime": 1765000000000i64,
                            "repeat": 99,
                            "creatorId": "user-2",
                            "params": { "title": "Nhắc hẹn riêng", "onlyMe": 1 },
                            "responseMem": { "acceptMember": 3, "rejectMember": 1, "myResp": 1 }
                        }
                    }
                ]
            }
        });

        let (topics, count) = parse_board_list_response(&resp, "g555").unwrap();
        assert_eq!(count, 2);
        assert_eq!(topics.len(), 2);
        assert_eq!(topics[0].topic_id, "1001");
        assert_eq!(topics[0].kind, BoardItemKind::Note);
        assert_eq!(topics[0].title, "Ghi chú 1");
        assert_eq!(topics[0].creator_id, "user-1");
        assert!(topics[0]
            .raw_params_json
            .as_deref()
            .unwrap()
            .contains("\"extra\":\"keep\""));

        assert_eq!(topics[1].topic_id, "rem-2");
        assert_eq!(topics[1].kind, BoardItemKind::Reminder);
        assert_eq!(topics[1].repeat, ReminderRepeatMode::Unknown(99));
        assert!(topics[1].only_me);
        assert_eq!(topics[1].accept_count, 3);
        assert_eq!(topics[1].reject_count, 1);
        assert_eq!(topics[1].creator_id, "user-2");
    }

    #[test]
    fn parse_group_reminders_unwraps_stringified_array_data() {
        let inner = json!([
            {
                "id": "ev-1",
                "groupId": "555",
                "creatorId": "user-1",
                "startTime": 1765000000000i64,
                "repeat": 1,
                "params": { "title": "Daily standup" }
            }
        ])
        .to_string();
        let resp = json!({ "error_code": 0, "data": inner });
        let reminders = parse_group_reminders_response(&resp, "g555").unwrap();
        assert_eq!(reminders.len(), 1);
        assert_eq!(reminders[0].topic_id, "ev-1");
        assert_eq!(reminders[0].repeat, ReminderRepeatMode::Daily);
        assert_eq!(reminders[0].title, "Daily standup");
        assert_eq!(reminders[0].group_id, "555");
        assert_eq!(reminders[0].creator_id, "user-1");
    }

    #[test]
    fn parse_group_reminders_unwraps_board_list_item_envelope() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "items": [{
                    "boardType": 1,
                    "data": {
                        "id": "ev-2",
                        "creatorId": "user-2",
                        "startTime": 1_765_000_000_000i64,
                        "repeat": 0,
                        "params": "{\"title\":\"dfdf\"}"
                    }
                }]
            }
        });
        let reminders = parse_group_reminders_response(&resp, "g555").unwrap();
        assert_eq!(reminders.len(), 1);
        assert_eq!(reminders[0].topic_id, "ev-2");
        assert_eq!(reminders[0].kind, BoardItemKind::Reminder);
        assert_eq!(reminders[0].title, "dfdf");
    }

    #[test]
    fn parse_error_envelope_maps_error_161_invalid_group() {
        let resp = json!({ "error_code": 161, "error_message": "invalid group" });
        let err = ensure_board_ok_code(&resp, "list_group_board").unwrap_err();
        assert!(err.to_string().contains("161"));
    }

    #[test]
    fn parse_reminder_responses_reads_accept_and_reject_members() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "acceptMember": ["user-1", 2002],
                "rejectMember": ["user-3"]
            }
        });
        let rsvp = parse_reminder_responses(&resp, "ev-1").unwrap();
        assert_eq!(rsvp.event_id, "ev-1");
        assert_eq!(rsvp.accept_members, vec!["user-1", "2002"]);
        assert_eq!(rsvp.reject_members, vec!["user-3"]);
    }

    #[test]
    fn parse_group_reminders_handles_both_repeat_rule_and_repeat_data_keys() {
        let inner = json!([
            {
                "color": -1,
                "createTime": 1_796_649_869_992i64,
                "creatorId": "user-1",
                "duration": -1,
                "editTime": 1_796_649_869_992i64,
                "editorId": "user-1",
                "emoji": "⏰",
                "eventType": 5,
                "groupId": "555666777",
                "id": "ev-live-1",
                "onlyMe": 0,
                "params": { "setTitle": true, "title": "Nhắc hẹn test" },
                "repeat": 2,
                "repeatData": ["RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE;"],
                "repeatInfo": { "list_ts": [] },
                "repeatRule": [],
                "responseMem": { "acceptMember": 1, "myResp": 1, "rejectMember": 0 },
                "startTime": 1_796_651_666_974i64,
                "type": 0
            }
        ])
        .to_string();
        let resp = json!({ "error_code": 0, "data": inner });
        let reminders = parse_group_reminders_response(&resp, "g555666777").unwrap();
        assert_eq!(reminders.len(), 1);
        assert_eq!(reminders[0].topic_id, "ev-live-1");
        assert_eq!(reminders[0].title, "Nhắc hẹn test");
        assert_eq!(reminders[0].repeat, ReminderRepeatMode::Weekly);
        assert_eq!(reminders[0].repeat_days, vec!["MO", "WE"]);
        assert_eq!(reminders[0].accept_count, 1);
        assert_eq!(reminders[0].my_response, 1);
        assert!(!reminders[0].only_me);
    }

    #[test]
    fn build_pin_message_params_and_matching_cover_group_and_one_on_one() {
        let msg = ChatMessage {
            id: "700123456".to_string(),
            client_message_id: "1796650000111".to_string(),
            sender: "Ngọc".to_string(),
            sender_id: Some("0".to_string()),
            text: "Ghim tin nhắn này".to_string(),
            kind: MessageKind::Text,
            ..Default::default()
        };
        let params = build_pin_message_params(&msg, "self-999").unwrap();
        assert_eq!(params["global_msg_id"], "700123456");
        assert_eq!(params["client_msg_id"], "1796650000111");
        assert_eq!(params["senderUid"], "self-999");
        assert_eq!(params["msg_type"], 1);
        assert_eq!(params["title"], "Ghim tin nhắn này");

        let group_payload = build_group_pin_message_payload("g888", &params, "imei-1");
        assert_eq!(group_payload["grid"], "888");
        assert_eq!(group_payload["type"], GROUP_TOPIC_TYPE_MESSAGE);
        assert_eq!(group_payload["pinAct"], 1);

        let friend_payload =
            build_one_on_one_pin_message_payload("u12345", &params, 7, GROUP_TOPIC_TYPE_MESSAGE);
        assert_eq!(friend_payload["conversationId"], "12345");
        assert_eq!(friend_payload["version"], 7);
        assert_eq!(friend_payload["topic"]["type"], GROUP_TOPIC_TYPE_MESSAGE);
        assert_eq!(friend_payload["topic"]["src"], -1);

        let pin_list = json!({
            "error_code": 0,
            "data": {
                "boardVersion": 9,
                "items": [{
                    "id": "topic-900",
                    "type": 2,
                    "params": params.to_string()
                }]
            }
        });
        let (entries, version, raw_items) = parse_pin_list_entries(&pin_list).unwrap();
        assert_eq!(version, 9);
        assert_eq!(
            find_matching_pinned_topic_ref(&raw_items, &entries, &msg),
            Some(("topic-900".to_string(), GROUP_TOPIC_TYPE_MESSAGE))
        );
    }
}
