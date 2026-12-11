use super::wire::decode_params_object;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::protocol::registry::personal_board as pb_cmd;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    field_str, obj, require_login, unwrap_data, val_i64, ErrorEnvelopeWireData, WireData,
};

use super::wire::ensure_board_ok_code;
use super::{
    ReminderRepeatMode, DEFAULT_NOTE_COLOR, DEFAULT_REMINDER_COLOR, GROUP_BOARD_SRC,
    GROUP_TOPIC_TYPE_NOTE_OR_REMINDER, UNSET_SCHEDULE,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct OneOnOneReminder {
    pub reminder_id: String,
    pub thread_id: String,
    pub creator_id: String,
    pub title: String,
    pub color: i32,
    pub emoji: String,
    pub start_time: i64,
    pub end_time: i64,
    pub repeat: ReminderRepeatMode,
    pub created_at: i64,
    pub updated_at: i64,
    pub raw_object_data_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct SaveOneOnOneReminderRequest {
    pub thread_id: String,
    #[serde(default)]
    pub reminder_id: Option<String>,
    pub title: String,
    pub start_time: i64,
    #[serde(default)]
    pub repeat: ReminderRepeatMode,
    #[serde(default)]
    pub color: Option<i32>,
    #[serde(default)]
    pub emoji: Option<String>,
    #[serde(default)]
    pub raw_object_data_json: Option<String>,
}

impl SaveOneOnOneReminderRequest {
    pub fn validate(&self) -> Result<()> {
        if self.thread_id.trim().is_empty() {
            bail!("Invalid direct thread ID");
        }
        if self.title.trim().is_empty() {
            bail!("Reminder title cannot be empty");
        }
        if self.start_time <= 0 {
            bail!("Invalid reminder start time");
        }
        if let Some(id) = &self.reminder_id {
            if id.trim().is_empty() {
                bail!("Invalid reminder ID");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PersonalTodo {
    pub todo_id: String,
    pub creator_id: String,
    pub content: String,
    pub description: String,
    pub due_date: i64,
    pub status: i32,
    pub assignees: Vec<String>,
    pub watchers: Vec<String>,
    pub to_uid: Option<String>,
    pub updated_at: i64,
    pub raw_extra_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct SavePersonalTodoRequest {
    #[serde(default)]
    pub todo_id: Option<String>,
    pub content: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub due_date: Option<i64>,
    #[serde(default)]
    pub status: Option<i32>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub watchers: Vec<String>,
    #[serde(default)]
    pub to_uid: Option<String>,
    #[serde(default)]
    pub raw_extra_json: Option<String>,
}

impl SavePersonalTodoRequest {
    pub fn validate(&self) -> Result<()> {
        if self.content.trim().is_empty() {
            bail!("Todo content cannot be empty");
        }
        if let Some(id) = &self.todo_id {
            if id.trim().is_empty() {
                bail!("Invalid todo ID");
            }
        }
        if let Some(due) = self.due_date {
            if due < UNSET_SCHEDULE || due == 0 {
                bail!("Invalid todo due date");
            }
        }
        if let Some(status) = self.status {
            if !matches!(status, 0 | 1) {
                bail!("Invalid todo status");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct PersonalTodoVerifyPage {
    pub todos: Vec<PersonalTodo>,
    pub scroll_id: String,
    #[serde(default)]
    pub feature_disabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct OneOnOneReminderWireData {
    #[serde(alias = "reminderId", alias = "reminder_id", alias = "id")]
    reminder_id: Option<Value>,
    #[serde(alias = "toUid", alias = "to_uid", alias = "uid")]
    to_uid: Option<Value>,
    #[serde(alias = "creatorUid", alias = "creatorId", alias = "creator_id")]
    creator_uid: Option<Value>,
    color: Option<Value>,
    emoji: Option<Value>,
    #[serde(alias = "startTime", alias = "start_time")]
    start_time: Option<Value>,
    #[serde(alias = "endTime", alias = "end_time")]
    end_time: Option<Value>,
    repeat: Option<Value>,
    #[serde(alias = "createTime", alias = "created_at")]
    create_time: Option<Value>,
    #[serde(alias = "editTime", alias = "updated_at")]
    edit_time: Option<Value>,
    params: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersonalTodoWireData {
    #[serde(alias = "taskId", alias = "todoId", alias = "todo_id")]
    id: Option<Value>,
    #[serde(alias = "creatorId", alias = "creatorUid", alias = "creator_id")]
    creator: Option<Value>,
    #[serde(alias = "title")]
    content: Option<Value>,
    description: Option<Value>,
    #[serde(alias = "dueDate", alias = "due_date")]
    due_date: Option<Value>,
    status: Option<Value>,
    assignees: Option<Value>,
    watchers: Option<Value>,
    extra: Option<Value>,
    #[serde(alias = "updatedTime", alias = "editTime", alias = "updated_at")]
    updated_at: Option<Value>,
}

fn parse_string_list(raw: Option<&Value>) -> Vec<String> {
    let owned = match raw {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    };
    owned
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|v| field_str(Some(v)))
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn build_oneone_object_data(req: &SaveOneOnOneReminderRequest, creator_uid: &str) -> String {
    let is_update = req.reminder_id.is_some();
    let mut map = req
        .raw_object_data_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let color = req.color.unwrap_or(if is_update {
        DEFAULT_NOTE_COLOR
    } else {
        DEFAULT_REMINDER_COLOR
    });
    let emoji = req.emoji.clone().unwrap_or_default();

    map.insert("toUid".to_string(), json!(req.thread_id.trim()));
    map.insert("type".to_string(), json!(GROUP_TOPIC_TYPE_NOTE_OR_REMINDER));
    map.insert("color".to_string(), json!(color));
    map.insert("emoji".to_string(), json!(emoji));
    map.insert("startTime".to_string(), json!(req.start_time));
    map.insert("duration".to_string(), json!(UNSET_SCHEDULE));
    let mut params_map = map
        .get("params")
        .and_then(|v| match v {
            Value::Object(obj) => Some(obj.clone()),
            Value::String(s) => serde_json::from_str::<Map<String, Value>>(s).ok(),
            _ => None,
        })
        .unwrap_or_default();
    params_map.insert("title".to_string(), json!(req.title.trim()));
    map.insert("params".to_string(), Value::Object(params_map));
    map.insert("needPin".to_string(), json!(false));
    map.insert("repeat".to_string(), json!(req.repeat.to_wire()));

    if let Some(reminder_id) = &req.reminder_id {
        map.remove("creatorUid");
        map.remove("src");
        map.insert("reminderId".to_string(), json!(reminder_id.trim()));
    } else {
        map.insert("creatorUid".to_string(), json!(creator_uid));
        map.insert("src".to_string(), json!(GROUP_BOARD_SRC));
    }

    Value::Object(map).to_string()
}

pub fn build_save_todo_payload(
    req: &SavePersonalTodoRequest,
    creator_uid: &str,
    imei: &str,
) -> Value {
    let due_date = req.due_date.unwrap_or(UNSET_SCHEDULE);
    let status = req.status.unwrap_or(0);
    let watchers_str = if req.watchers.is_empty() {
        "[]".to_string()
    } else {
        serde_json::to_string(&req.watchers).unwrap_or_else(|_| "[]".to_string())
    };
    let assignees_str = if req.assignees.is_empty() {
        "[]".to_string()
    } else {
        serde_json::to_string(&req.assignees).unwrap_or_else(|_| "[]".to_string())
    };

    let mut payload = Map::new();
    payload.insert("content".to_string(), json!(req.content.trim()));
    payload.insert("description".to_string(), json!(req.description.trim()));
    payload.insert("dueDate".to_string(), json!(due_date));
    payload.insert("assignees".to_string(), json!(assignees_str));
    payload.insert("watchers".to_string(), json!(watchers_str));
    payload.insert("status".to_string(), json!(status));

    if let Some(todo_id) = &req.todo_id {
        payload.insert("id".to_string(), json!(todo_id.trim()));
    } else {
        let mut extra_map = req
            .raw_extra_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        if let Some(to_uid) = &req.to_uid {
            if !to_uid.trim().is_empty() {
                extra_map.insert("toUid".to_string(), json!(to_uid.trim()));
                extra_map
                    .entry("isGroup".to_string())
                    .or_insert(json!(false));
            }
        }
        payload.insert("creator".to_string(), json!(creator_uid));
        payload.insert(
            "extra".to_string(),
            json!(Value::Object(extra_map).to_string()),
        );
        payload.insert("src".to_string(), json!(GROUP_BOARD_SRC));
        payload.insert("imei".to_string(), json!(imei));
    }

    Value::Object(payload)
}

pub fn parse_oneone_reminder(value: &Value, fallback_thread_id: &str) -> Option<OneOnOneReminder> {
    let wire = OneOnOneReminderWireData::from_value(value);
    let reminder_id = field_str(wire.reminder_id.as_ref()).unwrap_or_default();
    if reminder_id.is_empty() {
        return None;
    }
    let (params_obj, _) = decode_params_object(wire.params.as_ref());
    let title = field_str(params_obj.get("title")).unwrap_or_default();
    let thread_id = field_str(wire.to_uid.as_ref())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_thread_id.to_string());
    let repeat_code = val_i64(wire.repeat.as_ref()).unwrap_or(0) as i32;

    Some(OneOnOneReminder {
        reminder_id,
        thread_id,
        creator_id: field_str(wire.creator_uid.as_ref()).unwrap_or_default(),
        title,
        color: val_i64(wire.color.as_ref()).unwrap_or(DEFAULT_NOTE_COLOR as i64) as i32,
        emoji: field_str(wire.emoji.as_ref()).unwrap_or_default(),
        start_time: val_i64(wire.start_time.as_ref()).unwrap_or(UNSET_SCHEDULE),
        end_time: val_i64(wire.end_time.as_ref()).unwrap_or(UNSET_SCHEDULE),
        repeat: ReminderRepeatMode::from_wire(repeat_code),
        created_at: val_i64(wire.create_time.as_ref()).unwrap_or(0),
        updated_at: val_i64(wire.edit_time.as_ref()).unwrap_or(0),
        raw_object_data_json: if value.is_object() {
            Some(value.to_string())
        } else {
            None
        },
    })
}

pub fn parse_oneone_reminders_response(
    resp: &Value,
    thread_id: &str,
) -> Result<Vec<OneOnOneReminder>> {
    let envelope = ErrorEnvelopeWireData::parse(resp);
    if val_i64(envelope.error_code.as_ref()) == Some(-1) {
        // Zalo `/api/board/oneone/list` returns `error_code=-1` when the 1:1 thread has no reminders.
        return Ok(Vec::new());
    }
    ensure_board_ok_code(resp, "list_oneone_reminders")?;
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
        .filter_map(|v| parse_oneone_reminder(v, thread_id))
        .collect())
}

pub fn parse_personal_todo(value: &Value) -> Option<PersonalTodo> {
    let wire = PersonalTodoWireData::from_value(value);
    let todo_id = field_str(wire.id.as_ref()).unwrap_or_default();
    if todo_id.is_empty() {
        return None;
    }
    let (extra_obj, raw_extra_json) = decode_params_object(wire.extra.as_ref());
    let to_uid = field_str(extra_obj.get("toUid")).filter(|s| !s.is_empty());

    Some(PersonalTodo {
        todo_id,
        creator_id: field_str(wire.creator.as_ref()).unwrap_or_default(),
        content: field_str(wire.content.as_ref()).unwrap_or_default(),
        description: field_str(wire.description.as_ref()).unwrap_or_default(),
        due_date: val_i64(wire.due_date.as_ref()).unwrap_or(UNSET_SCHEDULE),
        status: val_i64(wire.status.as_ref()).unwrap_or(0) as i32,
        assignees: parse_string_list(wire.assignees.as_ref()),
        watchers: parse_string_list(wire.watchers.as_ref()),
        to_uid,
        updated_at: val_i64(wire.updated_at.as_ref()).unwrap_or(0),
        raw_extra_json,
    })
}

pub fn parse_personal_todos_response(resp: &Value) -> Result<PersonalTodoVerifyPage> {
    ensure_board_ok_code(resp, "list_personal_todos")?;
    let raw_data = unwrap_data(resp);
    let data = match raw_data {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        other => other.clone(),
    };
    let items = data
        .get("tasks")
        .and_then(Value::as_array)
        .or_else(|| data.get("items").and_then(Value::as_array))
        .or_else(|| data.get("todos").and_then(Value::as_array))
        .or_else(|| data.get("data").and_then(Value::as_array))
        .or_else(|| data.as_array())
        .cloned()
        .unwrap_or_default();
    let scroll_id = field_str(data.get("scrollId")).unwrap_or_default();

    Ok(PersonalTodoVerifyPage {
        todos: items.iter().filter_map(parse_personal_todo).collect(),
        scroll_id,
        feature_disabled: false,
    })
}

pub async fn list_oneone_reminders(
    s: &Session,
    thread_id: &str,
    page: u32,
    count: u32,
) -> Result<Vec<OneOnOneReminder>> {
    require_login(s)?;
    let clean_uid = thread_id.trim();
    if clean_uid.is_empty() {
        bail!("Invalid direct thread ID");
    }
    let object_data = json!({
        "uid": clean_uid,
        "board_type": 1,
        "page": page.max(1),
        "count": count.clamp(1, 100),
        "last_id": 0,
        "last_type": 0,
    })
    .to_string();
    let body = obj(&[("objectData", json!(object_data)), ("imei", json!(s.imei))]);
    let resp = s.api_get(pb_cmd::ONEONE_LIST, Some(&body)).await?;
    parse_oneone_reminders_response(&resp, clean_uid)
}

pub async fn save_oneone_reminder(
    s: &Session,
    req: &SaveOneOnOneReminderRequest,
) -> Result<OneOnOneReminder> {
    require_login(s)?;
    req.validate()?;
    let my_uid = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
    let object_data = build_oneone_object_data(req, my_uid);
    let (spec, body) = if req.reminder_id.is_some() {
        (
            pb_cmd::ONEONE_UPDATE,
            obj(&[("objectData", json!(object_data))]),
        )
    } else {
        (
            pb_cmd::ONEONE_CREATE,
            obj(&[("objectData", json!(object_data)), ("imei", json!(s.imei))]),
        )
    };
    let resp = s.api_post(spec, Some(&body)).await?;
    ensure_board_ok_code(&resp, "save_oneone_reminder")?;
    let raw_data = unwrap_data(&resp);
    let data = match raw_data {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| raw_data.clone()),
        other => other.clone(),
    };
    Ok(
        parse_oneone_reminder(&data, req.thread_id.trim()).unwrap_or_else(|| OneOnOneReminder {
            reminder_id: req.reminder_id.clone().unwrap_or_default(),
            thread_id: req.thread_id.trim().to_string(),
            creator_id: my_uid.to_string(),
            title: req.title.trim().to_string(),
            start_time: req.start_time,
            repeat: req.repeat,
            ..Default::default()
        }),
    )
}

pub async fn remove_oneone_reminder(s: &Session, thread_id: &str, reminder_id: &str) -> Result<()> {
    require_login(s)?;
    let clean_uid = thread_id.trim();
    let clean_rid = reminder_id.trim();
    if clean_uid.is_empty() || clean_rid.is_empty() {
        bail!("Invalid thread ID or reminder ID");
    }
    let body = obj(&[("uid", json!(clean_uid)), ("reminderId", json!(clean_rid))]);
    let resp = s.api_post(pb_cmd::ONEONE_REMOVE, Some(&body)).await?;
    let envelope = ErrorEnvelopeWireData::parse(&resp);
    if val_i64(envelope.error_code.as_ref()) == Some(-20012) {
        // Reminder was already deleted on the server; treat as idempotent so refresh clears stale UI state.
        return Ok(());
    }
    ensure_board_ok_code(&resp, "remove_oneone_reminder")
}

pub async fn list_personal_todos(s: &Session) -> Result<PersonalTodoVerifyPage> {
    require_login(s)?;
    let queries = json!({ "role": "all" }).to_string();
    let body = obj(&[
        ("scrollId", json!("")),
        ("offset", json!(0)),
        ("limit", json!(50)),
        ("queries", json!(queries)),
        ("type", json!(0)),
    ]);
    match s.api_get(pb_cmd::TODO_LIST, Some(&body)).await {
        Ok(resp) => parse_personal_todos_response(&resp),
        Err(err) if err.to_string().contains("server error -69") => {
            // Zalo returns -69 ("Stop retry.") when personal To-Do is disabled for the account.
            Ok(PersonalTodoVerifyPage {
                feature_disabled: true,
                ..Default::default()
            })
        }
        Err(err) => Err(err),
    }
}

pub async fn save_personal_todo(
    s: &Session,
    req: &SavePersonalTodoRequest,
) -> Result<PersonalTodo> {
    require_login(s)?;
    req.validate()?;
    let my_uid = s.login.as_ref().map(|l| l.uin.as_str()).unwrap_or_default();
    let payload = build_save_todo_payload(req, my_uid, &s.imei);
    let spec = if req.todo_id.is_some() {
        pb_cmd::TODO_UPDATE
    } else {
        pb_cmd::TODO_CREATE
    };
    let resp = s.api_post(spec, Some(&payload)).await?;
    ensure_board_ok_code(&resp, "save_personal_todo")?;
    let raw_data = unwrap_data(&resp);
    let data = match raw_data {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| raw_data.clone()),
        other => other.clone(),
    };
    Ok(parse_personal_todo(&data).unwrap_or_else(|| PersonalTodo {
        todo_id: req.todo_id.clone().unwrap_or_default(),
        creator_id: my_uid.to_string(),
        content: req.content.trim().to_string(),
        description: req.description.trim().to_string(),
        due_date: req.due_date.unwrap_or(UNSET_SCHEDULE),
        status: req.status.unwrap_or(0),
        assignees: req.assignees.clone(),
        watchers: req.watchers.clone(),
        to_uid: req.to_uid.clone(),
        ..Default::default()
    }))
}

pub async fn update_personal_todo_status(s: &Session, task_id: &str, status: i32) -> Result<()> {
    require_login(s)?;
    let clean_id = task_id.trim();
    if clean_id.is_empty() {
        bail!("Invalid todo ID");
    }
    if !matches!(status, 0 | 1) {
        bail!("Invalid todo status");
    }
    let body = obj(&[
        ("id", json!(clean_id)),
        ("status", json!(status)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s.api_get(pb_cmd::TODO_STATUS, Some(&body)).await?;
    ensure_board_ok_code(&resp, "update_personal_todo_status")
}

pub async fn delete_personal_todo(s: &Session, task_id: &str) -> Result<()> {
    require_login(s)?;
    let clean_id = task_id.trim();
    if clean_id.is_empty() {
        bail!("Invalid todo ID");
    }
    let body = obj(&[("id", json!(clean_id))]);
    let resp = s.api_get(pb_cmd::TODO_DELETE, Some(&body)).await?;
    ensure_board_ok_code(&resp, "delete_personal_todo")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oneone_object_data_keeps_params_as_plain_object_and_preserves_unknown_fields() {
        let req = SaveOneOnOneReminderRequest {
            thread_id: "user-2".to_string(),
            reminder_id: None,
            title: "  Gửi báo cáo  ".to_string(),
            start_time: 1_765_000_000_000,
            repeat: ReminderRepeatMode::Daily,
            color: None,
            emoji: None,
            raw_object_data_json: Some(r#"{"customFlag":true}"#.to_string()),
        };
        req.validate().unwrap();
        let encoded = build_oneone_object_data(&req, "user-1");
        let parsed: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(parsed["toUid"], "user-2");
        assert_eq!(parsed["creatorUid"], "user-1");
        assert_eq!(parsed["color"], DEFAULT_REMINDER_COLOR);
        assert_eq!(parsed["duration"], -1);
        assert_eq!(parsed["needPin"], false);
        assert_eq!(parsed["repeat"], 1);
        assert_eq!(parsed["src"], 1);
        assert_eq!(parsed["params"]["title"], "Gửi báo cáo");
        assert_eq!(parsed["customFlag"], true);
    }

    #[test]
    fn parse_oneone_reminders_unwraps_stringified_array_data() {
        let inner = json!([
            {
                "reminderId": "rem-10",
                "creatorUid": "user-1",
                "toUid": "user-2",
                "startTime": 1765000000000i64,
                "repeat": 2,
                "params": { "title": "Gọi khách hàng", "setTitle": true }
            }
        ])
        .to_string();
        let resp = json!({ "error_code": 0, "data": inner });
        let items = parse_oneone_reminders_response(&resp, "user-2").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].reminder_id, "rem-10");
        assert_eq!(items[0].creator_id, "user-1");
        assert_eq!(items[0].title, "Gọi khách hàng");
        assert_eq!(items[0].repeat, ReminderRepeatMode::Weekly);
    }

    #[test]
    fn parse_oneone_reminders_treats_error_minus_one_as_empty_list() {
        let resp = json!({ "error_code": -1, "error_message": "" });
        let items = parse_oneone_reminders_response(&resp, "user-2").unwrap();
        assert!(items.is_empty());
    }

    #[test]
    fn save_todo_payload_enforces_defaults_and_preserves_extra() {
        let req = SavePersonalTodoRequest {
            todo_id: None,
            content: "  Review PR #297  ".to_string(),
            description: "Kiểm tra wire spec".to_string(),
            due_date: None,
            status: None,
            assignees: vec!["user-1".to_string()],
            watchers: vec![],
            to_uid: Some("user-2".to_string()),
            raw_extra_json: Some(r#"{"msgId":"m-1"}"#.to_string()),
        };
        req.validate().unwrap();
        let payload = build_save_todo_payload(&req, "user-1", "imei-1");
        assert_eq!(payload["creator"], "user-1");
        assert_eq!(payload["content"], "Review PR #297");
        assert_eq!(payload["dueDate"], -1);
        assert_eq!(payload["watchers"], "[]");
        assert_eq!(payload["src"], 1);
        let extra: Value = serde_json::from_str(payload["extra"].as_str().unwrap()).unwrap();
        assert_eq!(extra["toUid"], "user-2");
        assert_eq!(extra["msgId"], "m-1");
    }

    #[test]
    fn parse_personal_todos_reads_tasks_and_scroll_id() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "scrollId": "cursor-2",
                "tasks": [
                    {
                        "id": "todo-1",
                        "creator": "user-1",
                        "content": "Chốt tài liệu",
                        "dueDate": -1,
                        "status": 1,
                        "assignees": "[\"user-1\"]",
                        "watchers": "[]",
                        "extra": "{\"toUid\":\"user-2\"}"
                    }
                ]
            }
        });
        let page = parse_personal_todos_response(&resp).unwrap();
        assert_eq!(page.scroll_id, "cursor-2");
        assert_eq!(page.todos.len(), 1);
        assert_eq!(page.todos[0].todo_id, "todo-1");
        assert_eq!(page.todos[0].to_uid.as_deref(), Some("user-2"));
        assert_eq!(page.todos[0].assignees, vec!["user-1"]);
    }

    #[test]
    fn oneone_update_strips_create_only_fields_and_preserves_inner_params() {
        let req = SaveOneOnOneReminderRequest {
            thread_id: "peer-1".to_string(),
            reminder_id: Some("rem-9".to_string()),
            title: "Đã cập nhật".to_string(),
            start_time: 1_760_000_000_000,
            repeat: ReminderRepeatMode::Daily,
            color: None,
            emoji: None,
            raw_object_data_json: Some(
                r#"{"creatorUid":"u1","src":1,"params":{"title":"Cũ","setTitle":true},"customFlag":42}"#
                    .to_string(),
            ),
        };
        let encoded = build_oneone_object_data(&req, "u1");
        let parsed: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(parsed["reminderId"], "rem-9");
        assert_eq!(parsed["color"], DEFAULT_NOTE_COLOR);
        assert!(parsed.get("creatorUid").is_none());
        assert!(parsed.get("src").is_none());
        assert_eq!(parsed["params"]["title"], "Đã cập nhật");
        assert_eq!(parsed["params"]["setTitle"], true);
        assert_eq!(parsed["customFlag"], 42);
    }

    #[test]
    fn save_todo_update_payload_sets_id_and_omits_create_only_fields() {
        let req = SavePersonalTodoRequest {
            todo_id: Some("todo-5".to_string()),
            content: "Hoàn thành báo cáo".to_string(),
            description: "Bản cuối".to_string(),
            due_date: Some(1_760_000_000_000),
            status: Some(1),
            assignees: vec!["u2".to_string()],
            watchers: vec![],
            to_uid: Some("peer-1".to_string()),
            raw_extra_json: Some(r#"{"msgId":"m1"}"#.to_string()),
        };
        let payload = build_save_todo_payload(&req, "u1", "imei-1");
        assert_eq!(payload["id"], "todo-5");
        assert_eq!(payload["status"], 1);
        assert!(payload.get("creator").is_none());
        assert!(payload.get("extra").is_none());
        assert!(payload.get("src").is_none());
        assert!(payload.get("imei").is_none());
    }

    #[test]
    fn validation_rejects_zero_due_date_and_invalid_todo_status() {
        let bad_due = SavePersonalTodoRequest {
            content: "Task".to_string(),
            due_date: Some(0),
            ..Default::default()
        };
        assert!(bad_due.validate().is_err());

        let bad_status = SavePersonalTodoRequest {
            content: "Task".to_string(),
            status: Some(99),
            ..Default::default()
        };
        assert!(bad_status.validate().is_err());
    }
}
