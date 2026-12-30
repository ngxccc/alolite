//! Quick message wire structs, input validators, error mapping, and item decoding.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::constants::{
    ERROR_CODE_ITEM_NOT_FOUND, ERROR_CODE_QUOTA_EXCEEDED, QUICK_MESSAGE_TYPE_MEDIA,
    QUICK_MESSAGE_TYPE_TEXT,
};
use super::types::QuickMessageItem;
use crate::session::SessionError;
use crate::wire::{val_i64, ErrorEnvelopeWireData, WireData};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct QuickMessageItemWireData {
    #[serde(alias = "itemId", alias = "item_id")]
    id: Option<Value>,
    keyword: Option<Value>,
    #[serde(rename = "type", alias = "msgType", alias = "msg_type")]
    msg_type: Option<Value>,
    message: Option<Value>,
    title: Option<Value>,
    media: Option<Value>,
    #[serde(rename = "createdTime", alias = "created_time", alias = "createTime")]
    created_time: Option<Value>,
    #[serde(
        rename = "lastModified",
        alias = "last_modified",
        alias = "modifiedTime",
        alias = "updateTime"
    )]
    last_modified: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct QuickMessageListWireData {
    version: Option<Value>,
    ver: Option<Value>,
    cursor: Option<Value>,
    items: Option<Value>,
    list: Option<Value>,
    #[serde(rename = "quickMessages")]
    quick_messages: Option<Value>,
}

impl QuickMessageListWireData {
    pub(super) fn resolved_version(&self) -> Option<i64> {
        val_i64(self.version.as_ref().or(self.ver.as_ref()))
    }

    pub(super) fn resolved_cursor(&self) -> Option<i64> {
        val_i64(self.cursor.as_ref())
    }

    pub(super) fn resolved_items(&self) -> Option<&Value> {
        self.items
            .as_ref()
            .or(self.list.as_ref())
            .or(self.quick_messages.as_ref())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct QuickMessageMutationWireData {
    pub(super) item: Option<Value>,
    pub(super) version: Option<Value>,
    pub(super) ver: Option<Value>,
    pub(super) id: Option<Value>,
    #[serde(rename = "itemId", alias = "item_id")]
    pub(super) item_id: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct QuickMessageDeleteWireData {
    #[serde(rename = "itemIds", alias = "item_ids")]
    pub(super) item_ids: Option<Value>,
    pub(super) version: Option<Value>,
    pub(super) ver: Option<Value>,
}

pub fn is_item_not_found_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<SessionError>()
        .is_some_and(|e| e.code == ERROR_CODE_ITEM_NOT_FOUND)
}

pub fn sort_quick_messages(items: &mut [QuickMessageItem]) {
    items.sort_by(|a, b| {
        a.keyword
            .to_lowercase()
            .cmp(&b.keyword.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}

pub(super) fn validate_keyword(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidQuickMessageKeyword,
            "quick message keyword must not be empty",
        )
        .into());
    }
    Ok(trimmed.to_string())
}

pub(super) fn validate_title(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidQuickMessageTitle,
            "quick message title must not be empty",
        )
        .into());
    }
    Ok(trimmed.to_string())
}

pub(super) fn validate_item_id(id: i64) -> Result<i64> {
    if id <= 0 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidQuickMessageId,
            "invalid quick message id",
        )
        .into());
    }
    Ok(id)
}

pub(super) fn validate_item_ids(ids: &[i64]) -> Result<Vec<i64>> {
    if ids.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidQuickMessageIdList,
            "quick message id list must not be empty",
        )
        .into());
    }
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        let valid = validate_item_id(id)?;
        if !out.contains(&valid) {
            out.push(valid);
        }
    }
    Ok(out)
}

pub(super) fn parse_optional_media_json(raw: Option<&str>) -> Result<Option<Value>> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let val: Value = serde_json::from_str(s).map_err(|e| {
        anyhow::Error::new(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidQuickMessageMediaJson,
            format!("invalid quick message media_json: {e}"),
        ))
    })?;
    if val.is_null() {
        return Ok(None);
    }
    Ok(Some(val))
}

fn extract_localized_error_message(obj: &Value) -> Option<&str> {
    let localized = obj.get("error_message_localized")?.as_object()?;
    for lang in ["vi", "en"] {
        if let Some(msg) = localized
            .get(lang)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(msg);
        }
    }
    None
}

pub(super) fn check_quick_message_error(resp: &Value, default_msg: &str) -> Result<()> {
    let outer = ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = val_i64(outer.error_code.as_ref()).filter(|&c| c != 0) {
        let msg = extract_localized_error_message(resp)
            .or_else(|| outer.error_message.as_ref().and_then(Value::as_str));
        return Err(quick_message_session_error(code, msg, default_msg));
    }
    if let Some(data) = resp.get("data").filter(|v| v.is_object()) {
        let inner = ErrorEnvelopeWireData::parse(data);
        if let Some(code) = val_i64(inner.error_code.as_ref()).filter(|&c| c != 0) {
            let msg = extract_localized_error_message(data)
                .or_else(|| inner.error_message.as_ref().and_then(Value::as_str));
            return Err(quick_message_session_error(code, msg, default_msg));
        }
    }
    Ok(())
}

pub(super) fn quick_message_session_error(
    code: i64,
    server_msg: Option<&str>,
    default_msg: &str,
) -> anyhow::Error {
    let fallback = match code {
        ERROR_CODE_ITEM_NOT_FOUND => "Không tìm thấy tin nhắn nhanh trên máy chủ",
        ERROR_CODE_QUOTA_EXCEEDED => "Đã đạt giới hạn số lượng tin nhắn nhanh",
        _ => default_msg,
    };
    let msg = server_msg
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    SessionError::new(code, msg).into()
}

fn parse_message_fields(wire: &QuickMessageItemWireData) -> (String, Option<String>) {
    match wire.message.as_ref() {
        Some(Value::Object(map)) => {
            let title = map
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    wire.title
                        .as_ref()
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let params = map.get("params").and_then(|v| match v {
                Value::Null => None,
                Value::String(s) => (!s.is_empty()).then(|| s.clone()),
                other => Some(other.to_string()),
            });
            (title, params)
        }
        Some(Value::String(s)) => (s.clone(), None),
        _ => (
            wire.title
                .as_ref()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            None,
        ),
    }
}

pub(super) fn parse_item(raw: &Value) -> Option<QuickMessageItem> {
    let wire = QuickMessageItemWireData::from_value(raw);
    let id = val_i64(wire.id.as_ref())?;
    if id <= 0 {
        return None;
    }
    let keyword = wire
        .keyword
        .as_ref()
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let (title, message_params) = parse_message_fields(&wire);
    let media_json = wire
        .media
        .as_ref()
        .filter(|v| !v.is_null())
        .map(Value::to_string);
    let msg_type = val_i64(wire.msg_type.as_ref())
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or_else(|| {
            if media_json.is_some() {
                QUICK_MESSAGE_TYPE_MEDIA
            } else {
                QUICK_MESSAGE_TYPE_TEXT
            }
        });
    let created_ts = val_i64(wire.created_time.as_ref()).unwrap_or(0);
    let updated_ts = val_i64(wire.last_modified.as_ref()).unwrap_or(created_ts);
    Some(QuickMessageItem {
        id,
        keyword,
        title,
        message_params,
        msg_type,
        media_json,
        raw_json: raw.to_string(),
        created_ts,
        updated_ts,
    })
}
