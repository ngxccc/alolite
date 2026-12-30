//! Quick message request parameter encoders and response decoders.

use anyhow::Result;
use serde_json::{json, Value};

use super::constants::{
    ERROR_CODE_DATA_UP_TO_DATE, QUICK_MESSAGE_TYPE_MEDIA, QUICK_MESSAGE_TYPE_TEXT,
};
use super::types::{
    QuickMessageCreateDraft, QuickMessageDeleteResult, QuickMessageItem, QuickMessageListResult,
    QuickMessageMutationResult, QuickMessagesSnapshot,
};
use super::wire::{
    check_quick_message_error, parse_item, parse_optional_media_json, sort_quick_messages,
    validate_item_id, validate_item_ids, validate_keyword, validate_title,
    QuickMessageDeleteWireData, QuickMessageListWireData, QuickMessageMutationWireData,
};
use crate::wire::{unwrap_data, val_i64, ErrorEnvelopeWireData, WireData};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

pub fn encode_list_params(version: i64, lang: i32, imei: &str) -> Result<Value> {
    if version < 0 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidQuickMessageSyncVersion,
            "invalid quick message sync version",
        )
        .into());
    }
    Ok(json!({
        "version": version,
        "lang": lang,
        "imei": imei,
    }))
}

pub fn encode_create_params(draft: &QuickMessageCreateDraft, imei: &str) -> Result<Value> {
    let keyword = validate_keyword(&draft.keyword)?;
    let title = validate_title(&draft.title)?;
    let media = parse_optional_media_json(draft.media_json.as_deref())?;
    let msg_type = if media.is_some() {
        QUICK_MESSAGE_TYPE_MEDIA
    } else {
        QUICK_MESSAGE_TYPE_TEXT
    };

    let mut params = json!({
        "keyword": keyword,
        "message": {
            "title": title,
            "params": "",
        },
        "type": msg_type,
        "imei": imei,
    });
    if let Some(media_val) = media {
        if let Some(map) = params.as_object_mut() {
            map.insert("media".to_string(), media_val);
        }
    }
    Ok(params)
}

pub fn encode_update_params(
    item_id: i64,
    keyword: &str,
    title: &str,
    resolved_media_json: Option<&str>,
    preserved_msg_type: Option<i32>,
) -> Result<Value> {
    let item_id = validate_item_id(item_id)?;
    let keyword = validate_keyword(keyword)?;
    let title = validate_title(title)?;
    let media = parse_optional_media_json(resolved_media_json)?;
    let msg_type = if media.is_some() {
        preserved_msg_type.unwrap_or(QUICK_MESSAGE_TYPE_MEDIA)
    } else {
        QUICK_MESSAGE_TYPE_TEXT
    };

    let mut params = json!({
        "itemId": item_id,
        "keyword": keyword,
        "message": {
            "title": title,
            "params": "",
        },
        "type": msg_type,
    });
    if let Some(media_val) = media {
        if let Some(map) = params.as_object_mut() {
            map.insert("media".to_string(), media_val);
        }
    }
    Ok(params)
}

pub fn encode_delete_params(item_ids: &[i64]) -> Result<Value> {
    let valid_ids = validate_item_ids(item_ids)?;
    Ok(json!({
        "itemIds": valid_ids,
    }))
}

fn response_error_code(resp: &Value) -> Option<i64> {
    let outer = ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = val_i64(outer.error_code.as_ref()).filter(|&c| c != 0) {
        return Some(code);
    }
    if let Some(data) = resp.get("data").filter(|v| v.is_object()) {
        let inner = ErrorEnvelopeWireData::parse(data);
        if let Some(code) = val_i64(inner.error_code.as_ref()).filter(|&c| c != 0) {
            return Some(code);
        }
    }
    None
}

pub fn parse_list_response(resp: &Value, local_version: i64) -> Result<QuickMessageListResult> {
    if local_version > 0 && response_error_code(resp) == Some(ERROR_CODE_DATA_UP_TO_DATE) {
        return Ok(QuickMessageListResult::NotModified {
            version: local_version,
            cursor: 0,
        });
    }
    check_quick_message_error(resp, "Không thể tải danh sách tin nhắn nhanh")?;
    let data = unwrap_data(resp);
    let wire = QuickMessageListWireData::from_value(data);
    let server_version = wire.resolved_version();
    let cursor = wire.resolved_cursor().unwrap_or(0);

    let items_array = wire
        .resolved_items()
        .and_then(Value::as_array)
        .or_else(|| data.as_array());
    let has_items_array = items_array.is_some();

    let mut items = Vec::new();
    if let Some(arr) = items_array {
        for raw in arr {
            if let Some(item) = parse_item(raw) {
                items.push(item);
            }
        }
    }
    sort_quick_messages(&mut items);

    if local_version <= 0 {
        if !has_items_array {
            return Ok(QuickMessageListResult::AmbiguousOrRegressed {
                server_version: server_version.unwrap_or(0),
            });
        }
        return Ok(QuickMessageListResult::FullSnapshot(
            QuickMessagesSnapshot {
                items,
                version: server_version.unwrap_or(0),
                cursor,
            },
        ));
    }

    let sv = server_version.unwrap_or(0);
    if sv == local_version || (sv == 0 && (!has_items_array || items.is_empty())) {
        return Ok(QuickMessageListResult::NotModified {
            version: local_version,
            cursor,
        });
    }
    if sv > local_version {
        if has_items_array {
            return Ok(QuickMessageListResult::FullSnapshot(
                QuickMessagesSnapshot {
                    items,
                    version: sv,
                    cursor,
                },
            ));
        }
        return Ok(QuickMessageListResult::AmbiguousOrRegressed { server_version: sv });
    }
    Ok(QuickMessageListResult::AmbiguousOrRegressed { server_version: sv })
}

pub fn parse_mutation_response(
    resp: &Value,
    fallback_id: Option<i64>,
    fallback_keyword: &str,
    fallback_title: &str,
    fallback_media_json: Option<String>,
    fallback_msg_type: i32,
    default_err: &str,
) -> Result<QuickMessageMutationResult> {
    check_quick_message_error(resp, default_err)?;
    let data = unwrap_data(resp);
    let wire = QuickMessageMutationWireData::from_value(data);
    let version = val_i64(wire.version.as_ref().or(wire.ver.as_ref()));

    if let Some(item_val) = wire.item.as_ref().filter(|v| v.is_object()) {
        if let Some(item) = parse_item(item_val) {
            return Ok(QuickMessageMutationResult { item, version });
        }
    }
    if let Some(item) = parse_item(data) {
        return Ok(QuickMessageMutationResult { item, version });
    }

    let id = val_i64(wire.id.as_ref().or(wire.item_id.as_ref()))
        .or(fallback_id)
        .filter(|&v| v > 0)
        .ok_or_else(|| {
            TypedCoreError::with_reason(
                CoreErrorCode::Protocol,
                CoreErrorReason::QuickMessageResponseMissingId,
                "quick message mutation response missing valid id",
            )
        })?;

    let raw_json = if data.is_object() {
        data.to_string()
    } else {
        json!({
            "id": id,
            "keyword": fallback_keyword,
            "type": fallback_msg_type,
            "message": { "title": fallback_title, "params": "" },
        })
        .to_string()
    };

    Ok(QuickMessageMutationResult {
        item: QuickMessageItem {
            id,
            keyword: fallback_keyword.trim().to_string(),
            title: fallback_title.trim().to_string(),
            message_params: None,
            msg_type: fallback_msg_type,
            media_json: fallback_media_json,
            raw_json,
            created_ts: 0,
            updated_ts: 0,
        },
        version,
    })
}

pub fn parse_delete_response(
    resp: &Value,
    requested_ids: &[i64],
) -> Result<QuickMessageDeleteResult> {
    check_quick_message_error(resp, "Không thể xóa tin nhắn nhanh")?;
    let data = unwrap_data(resp);
    let wire = QuickMessageDeleteWireData::from_value(data);
    let version = val_i64(wire.version.as_ref().or(wire.ver.as_ref()));

    let mut deleted = Vec::new();
    if let Some(arr) = wire.item_ids.as_ref().and_then(Value::as_array) {
        for v in arr {
            if let Some(id) = val_i64(Some(v)).filter(|&id| id > 0) {
                if !deleted.contains(&id) {
                    deleted.push(id);
                }
            }
        }
    }
    if deleted.is_empty() {
        for &id in requested_ids {
            if id > 0 && !deleted.contains(&id) {
                deleted.push(id);
            }
        }
    }

    Ok(QuickMessageDeleteResult {
        item_ids: deleted,
        version,
    })
}
