//! Quick message HTTP RPC wrappers.

use anyhow::Result;
use serde_json::Value;

use super::codec::{
    encode_create_params, encode_delete_params, encode_list_params, encode_update_params,
    parse_delete_response, parse_list_response, parse_mutation_response,
};
use super::constants::{
    DEFAULT_QUICK_MESSAGE_LANG, ERROR_CODE_DATA_UP_TO_DATE, ERROR_CODE_ITEM_NOT_FOUND,
    QUICK_MESSAGE_TYPE_MEDIA, QUICK_MESSAGE_TYPE_TEXT,
};
use super::types::{
    QuickMessageCreateDraft, QuickMessageDeleteResult, QuickMessageListResult,
    QuickMessageMutationResult,
};
use super::wire::{quick_message_session_error, validate_item_ids};
use crate::registry;
use crate::session::{Session, SessionError};
use crate::wire::require_login;
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

fn map_quick_message_api_error(err: anyhow::Error, default_msg: &str) -> anyhow::Error {
    if let Some(se) = err.downcast_ref::<SessionError>() {
        let raw = se.message.trim();
        let is_generic = raw.is_empty() || raw.eq_ignore_ascii_case("unknown");
        if is_generic {
            return quick_message_session_error(se.code, None, default_msg);
        }
        if se.code == ERROR_CODE_ITEM_NOT_FOUND && !raw.to_ascii_lowercase().contains("not found") {
            return SessionError::new(
                se.code,
                format!("Không tìm thấy tin nhắn nhanh trên máy chủ ({raw})"),
            )
            .into();
        }
    }
    err
}

pub async fn list_quick_messages(
    s: &Session,
    local_version: i64,
    lang: Option<i32>,
) -> Result<QuickMessageListResult> {
    require_login(s)?;
    let params = encode_list_params(
        local_version,
        lang.unwrap_or(DEFAULT_QUICK_MESSAGE_LANG),
        &s.imei,
    )?;
    let resp = match s
        .api_get(registry::quick_message::LIST, Some(&params))
        .await
    {
        Ok(v) => v,
        Err(e) => {
            if local_version > 0
                && e.downcast_ref::<SessionError>()
                    .is_some_and(|se| se.code == ERROR_CODE_DATA_UP_TO_DATE)
            {
                return Ok(QuickMessageListResult::NotModified {
                    version: local_version,
                    cursor: 0,
                });
            }
            let mapped = map_quick_message_api_error(e, "failed to load quick messages");
            if mapped
                .downcast_ref::<SessionError>()
                .is_some_and(|se| se.message == "failed to load quick messages")
            {
                return Err(TypedCoreError::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::QuickMessagesLoadFailed,
                    "failed to load quick messages",
                )
                .into());
            }
            return Err(mapped);
        }
    };
    parse_list_response(&resp, local_version)
}

pub async fn create_quick_message(
    s: &Session,
    draft: &QuickMessageCreateDraft,
) -> Result<QuickMessageMutationResult> {
    require_login(s)?;
    let params = encode_create_params(draft, &s.imei)?;
    let resp = s
        .api_get(registry::quick_message::CREATE, Some(&params))
        .await
        .map_err(|e| map_quick_message_api_error(e, "Không thể tạo tin nhắn nhanh"))?;
    let fallback_media = params.get("media").map(Value::to_string);
    let msg_type = if fallback_media.is_some() {
        QUICK_MESSAGE_TYPE_MEDIA
    } else {
        QUICK_MESSAGE_TYPE_TEXT
    };
    parse_mutation_response(
        &resp,
        None,
        &draft.keyword,
        &draft.title,
        fallback_media,
        msg_type,
        "Không thể tạo tin nhắn nhanh",
    )
}

pub async fn update_quick_message(
    s: &Session,
    item_id: i64,
    keyword: &str,
    title: &str,
    resolved_media_json: Option<&str>,
    preserved_msg_type: Option<i32>,
) -> Result<QuickMessageMutationResult> {
    require_login(s)?;
    let params = encode_update_params(
        item_id,
        keyword,
        title,
        resolved_media_json,
        preserved_msg_type,
    )?;
    let resp = s
        .api_get(registry::quick_message::UPDATE, Some(&params))
        .await
        .map_err(|e| map_quick_message_api_error(e, "Không thể cập nhật tin nhắn nhanh"))?;
    let fallback_media = params.get("media").map(Value::to_string);
    let msg_type = if fallback_media.is_some() {
        preserved_msg_type.unwrap_or(QUICK_MESSAGE_TYPE_MEDIA)
    } else {
        QUICK_MESSAGE_TYPE_TEXT
    };
    parse_mutation_response(
        &resp,
        Some(item_id),
        keyword,
        title,
        fallback_media,
        msg_type,
        "Không thể cập nhật tin nhắn nhanh",
    )
}

pub async fn delete_quick_messages(
    s: &Session,
    item_ids: &[i64],
) -> Result<QuickMessageDeleteResult> {
    require_login(s)?;
    let valid_ids = validate_item_ids(item_ids)?;
    let params = encode_delete_params(&valid_ids)?;
    let resp = s
        .api_get(registry::quick_message::DELETE, Some(&params))
        .await
        .map_err(|e| map_quick_message_api_error(e, "Không thể xóa tin nhắn nhanh"))?;
    parse_delete_response(&resp, &valid_ids)
}
