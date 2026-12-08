use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::registry;
use crate::protocol::session::{Session, SessionError};
use crate::protocol::wire::{require_login, unwrap_data, val_i64, ErrorEnvelopeWireData, WireData};

pub const DEFAULT_QUICK_MESSAGE_LANG: i32 = 0;
pub const QUICK_MESSAGE_TYPE_TEXT: i32 = 0;
pub const QUICK_MESSAGE_TYPE_MEDIA: i32 = 1;
pub const ERROR_CODE_ITEM_NOT_FOUND: i64 = 212;
pub const ERROR_CODE_DATA_UP_TO_DATE: i64 = 265;
pub const ERROR_CODE_QUOTA_EXCEEDED: i64 = 821;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct QuickMessagesSnapshot {
    pub items: Vec<QuickMessageItem>,
    pub version: i64,
    #[serde(default)]
    pub cursor: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct QuickMessageCreateDraft {
    pub keyword: String,
    pub title: String,
    #[serde(default)]
    pub media_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "mode", content = "media_json", rename_all = "snake_case")]
pub enum QuickMessageMediaUpdate {
    #[default]
    PreserveExisting,
    Clear,
    Replace(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct QuickMessageItemWireData {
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
struct QuickMessageListWireData {
    version: Option<Value>,
    ver: Option<Value>,
    cursor: Option<Value>,
    items: Option<Value>,
    list: Option<Value>,
    #[serde(rename = "quickMessages")]
    quick_messages: Option<Value>,
}

impl QuickMessageListWireData {
    fn resolved_version(&self) -> Option<i64> {
        val_i64(self.version.as_ref().or(self.ver.as_ref()))
    }

    fn resolved_cursor(&self) -> Option<i64> {
        val_i64(self.cursor.as_ref())
    }

    fn resolved_items(&self) -> Option<&Value> {
        self.items
            .as_ref()
            .or(self.list.as_ref())
            .or(self.quick_messages.as_ref())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct QuickMessageMutationWireData {
    item: Option<Value>,
    version: Option<Value>,
    ver: Option<Value>,
    id: Option<Value>,
    #[serde(rename = "itemId", alias = "item_id")]
    item_id: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct QuickMessageDeleteWireData {
    #[serde(rename = "itemIds", alias = "item_ids")]
    item_ids: Option<Value>,
    version: Option<Value>,
    ver: Option<Value>,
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

fn validate_keyword(raw: &str) -> Result<String> {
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

fn validate_title(raw: &str) -> Result<String> {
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

fn validate_item_id(id: i64) -> Result<i64> {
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

fn validate_item_ids(ids: &[i64]) -> Result<Vec<i64>> {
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

fn parse_optional_media_json(raw: Option<&str>) -> Result<Option<Value>> {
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

fn check_quick_message_error(resp: &Value, default_msg: &str) -> Result<()> {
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

fn quick_message_session_error(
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

fn parse_item(raw: &Value) -> Option<QuickMessageItem> {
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

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;
    use crate::common::data_dir::AppPaths;
    use crate::protocol::crypto::decode_aes;
    use crate::protocol::session::LoginInfo;

    const TEST_KEY: &[u8] = b"1234567890123456";

    fn make_session(base_url: &str) -> (Session, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().to_path_buf());
        let mut s = Session::new(paths, false, false).unwrap();
        s.secret_key = Some(TEST_KEY.to_vec());
        s.zpw_sek = Some("mock-sek".into());
        s.imei = "test-imei-123".into();
        let mut login = LoginInfo::default();
        login.uin = "qm-user-1".into();
        s.login = Some(login);
        s.domains.skip_builtin_candidates = true;
        s.domains
            .service_map_candidates
            .insert("quick_message".into(), vec![base_url.to_string()]);
        (s, dir)
    }

    fn spawn_capture_server(response_body: String) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            stream.write_all(resp.as_bytes()).unwrap();
            stream.flush().unwrap();
            req
        });
        (format!("http://{addr}"), handle)
    }

    fn extract_decrypted_query_params(raw_http_req: &str) -> Value {
        let first_line = raw_http_req.lines().next().unwrap_or("");
        let target = first_line.split_whitespace().nth(1).unwrap_or("");
        let parsed =
            reqwest::Url::parse(&format!("http://localhost{target}")).expect("parse target");
        let enc = parsed
            .query_pairs()
            .find_map(|(k, v)| (k == "params").then(|| v.into_owned()))
            .expect("params query param must be present");
        let plain = decode_aes(TEST_KEY, &enc).expect("decrypt params");
        serde_json::from_str(&plain).expect("parse decrypted json")
    }

    #[test]
    fn encode_params_validate_inputs_and_build_wire_shape() {
        assert!(encode_list_params(-1, 0, "imei").is_err());
        let list = encode_list_params(5, 0, "imei-1").unwrap();
        assert_eq!(list, json!({"version": 5, "lang": 0, "imei": "imei-1"}));

        let create_text = encode_create_params(
            &QuickMessageCreateDraft {
                keyword: "  hi ".into(),
                title: " Xin chào ".into(),
                media_json: None,
            },
            "imei-1",
        )
        .unwrap();
        assert_eq!(
            create_text,
            json!({
                "keyword": "hi",
                "message": { "title": "Xin chào", "params": "" },
                "type": 0,
                "imei": "imei-1"
            })
        );

        let create_media = encode_create_params(
            &QuickMessageCreateDraft {
                keyword: "promo".into(),
                title: "Ảnh khuyến mãi".into(),
                media_json: Some(r#"{"items":[{"type":0,"photoId":42}]}"#.into()),
            },
            "imei-1",
        )
        .unwrap();
        assert_eq!(create_media["type"], 1);
        assert_eq!(create_media["media"]["items"][0]["photoId"], 42);

        let update = encode_update_params(
            10,
            "hi",
            "Updated",
            Some(r#"{"items":[{"photoId":7}]}"#),
            Some(1),
        )
        .unwrap();
        assert_eq!(update["itemId"], 10);
        assert_eq!(update["type"], 1);
        assert_eq!(update["media"]["items"][0]["photoId"], 7);

        let del = encode_delete_params(&[10, 10, 12]).unwrap();
        assert_eq!(del, json!({"itemIds": [10, 12]}));

        assert!(encode_delete_params(&[]).is_err());
        assert!(encode_delete_params(&[0]).is_err());
        assert!(encode_update_params(0, "k", "t", None, None).is_err());
        assert!(encode_create_params(
            &QuickMessageCreateDraft {
                keyword: "   ".into(),
                title: "ok".into(),
                media_json: None,
            },
            "imei",
        )
        .is_err());
        assert!(encode_create_params(
            &QuickMessageCreateDraft {
                keyword: "hi".into(),
                title: "  ".into(),
                media_json: None,
            },
            "imei",
        )
        .is_err());
        assert!(encode_create_params(
            &QuickMessageCreateDraft {
                keyword: "hi".into(),
                title: "ok".into(),
                media_json: Some("{bad-json".into()),
            },
            "imei",
        )
        .is_err());
    }

    #[test]
    fn parse_list_response_handles_three_reconciliation_states() {
        let initial = json!({
            "error_code": 0,
            "data": {
                "cursor": 1,
                "version": 12,
                "items": [
                    {
                        "id": "20",
                        "keyword": "zebra",
                        "type": 0,
                        "createdTime": 1000,
                        "lastModified": 2000,
                        "message": { "title": "Z text", "params": "" },
                        "media": null
                    },
                    {
                        "id": 10,
                        "keyword": "alpha",
                        "type": 1,
                        "createdTime": 500,
                        "lastModified": 1500,
                        "message": { "title": "A media", "params": null },
                        "media": { "items": [{ "type": 0, "photoId": 99 }] }
                    }
                ]
            }
        });
        let res = parse_list_response(&initial, 0).unwrap();
        match res {
            QuickMessageListResult::FullSnapshot(snap) => {
                assert_eq!(snap.version, 12);
                assert_eq!(snap.cursor, 1);
                assert_eq!(snap.items.len(), 2);
                assert_eq!(snap.items[0].id, 10);
                assert_eq!(snap.items[0].keyword, "alpha");
                assert_eq!(snap.items[0].msg_type, 1);
                assert!(snap.items[0].media_json.is_some());
                assert_eq!(snap.items[1].id, 20);
                assert_eq!(snap.items[1].title, "Z text");
            }
            other => panic!("expected FullSnapshot, got {other:?}"),
        }

        let unchanged = json!({
            "error_code": 0,
            "data": { "version": 12, "cursor": 1, "items": [] }
        });
        assert_eq!(
            parse_list_response(&unchanged, 12).unwrap(),
            QuickMessageListResult::NotModified {
                version: 12,
                cursor: 1
            }
        );

        let zero_ver_noop = json!({ "error_code": 0, "data": { "version": 0 } });
        assert_eq!(
            parse_list_response(&zero_ver_noop, 12).unwrap(),
            QuickMessageListResult::NotModified {
                version: 12,
                cursor: 0
            }
        );

        let deleted_last = json!({
            "error_code": 0,
            "data": { "version": 13, "cursor": 0, "items": [] }
        });
        assert_eq!(
            parse_list_response(&deleted_last, 12).unwrap(),
            QuickMessageListResult::FullSnapshot(QuickMessagesSnapshot {
                items: Vec::new(),
                version: 13,
                cursor: 0
            })
        );

        let missing_items_higher_ver = json!({ "error_code": 0, "data": { "version": 14 } });
        assert_eq!(
            parse_list_response(&missing_items_higher_ver, 12).unwrap(),
            QuickMessageListResult::AmbiguousOrRegressed { server_version: 14 }
        );

        let regressed = json!({ "error_code": 0, "data": { "version": 9, "items": [] } });
        assert_eq!(
            parse_list_response(&regressed, 12).unwrap(),
            QuickMessageListResult::AmbiguousOrRegressed { server_version: 9 }
        );

        let up_to_date_outer = json!({
            "error_code": 265,
            "error_message": "Your data is up to date",
            "data": null
        });
        assert_eq!(
            parse_list_response(&up_to_date_outer, 12).unwrap(),
            QuickMessageListResult::NotModified {
                version: 12,
                cursor: 0,
            }
        );

        let up_to_date_nested = json!({
            "error_code": 0,
            "data": {
                "error_code": 265,
                "error_message": "Your data is up to date",
                "data": null
            }
        });
        assert_eq!(
            parse_list_response(&up_to_date_nested, 12).unwrap(),
            QuickMessageListResult::NotModified {
                version: 12,
                cursor: 0,
            }
        );
    }

    #[test]
    fn parse_errors_surface_quota_and_not_found_codes() {
        let quota_err = json!({ "error_code": 821, "error_message": "" });
        let err = parse_mutation_response(&quota_err, None, "k", "t", None, 0, "fallback")
            .expect_err("821 must fail");
        let se = err.downcast_ref::<SessionError>().expect("SessionError");
        assert_eq!(se.code, ERROR_CODE_QUOTA_EXCEEDED);
        assert!(se.message.contains("giới hạn"));

        let missing_err = json!({ "error_code": 0, "data": { "error_code": 212 } });
        let err = parse_delete_response(&missing_err, &[77]).expect_err("212 must fail");
        assert!(is_item_not_found_error(&err));
    }

    #[test]
    fn parse_errors_prefer_localized_vi_for_live_821_response() {
        let live_821 = json!({
            "data": {
                "data": null,
                "error_code": 821,
                "error_message": "Item size not support",
                "error_message_localized": {
                    "en": "Maximum 1 quick message(s) exceeded",
                    "vi": "Đã tạo tối đa 1 tin nhắn nhanh"
                }
            },
            "error_code": 0,
            "error_message": "Successful."
        });
        let err = parse_mutation_response(&live_821, None, "k", "t", None, 0, "fallback")
            .expect_err("live 821 must fail");
        let se = err.downcast_ref::<SessionError>().expect("SessionError");
        assert_eq!(se.code, ERROR_CODE_QUOTA_EXCEEDED);
        assert_eq!(se.message, "Đã tạo tối đa 1 tin nhắn nhanh");
    }

    #[tokio::test]
    async fn list_and_create_encrypt_params_over_get_inv1() {
        // (INV-1)
        let list_body = json!({
            "error_code": 0,
            "data": { "version": 3, "cursor": 0, "items": [] }
        })
        .to_string();
        let (url, handle) = spawn_capture_server(list_body);
        let (session, _dir) = make_session(&url);
        let res = list_quick_messages(&session, 0, None).await.unwrap();
        assert!(matches!(res, QuickMessageListResult::FullSnapshot(_)));
        let raw_req = handle.join().unwrap();
        assert!(raw_req.starts_with("GET /api/quickmessage/list?"));
        let params = extract_decrypted_query_params(&raw_req);
        assert_eq!(params["version"], 0);
        assert_eq!(params["lang"], 0);
        assert_eq!(params["imei"], "test-imei-123");

        let create_body = json!({
            "error_code": 0,
            "data": {
                "version": 4,
                "item": {
                    "id": 55,
                    "keyword": "hello",
                    "type": 0,
                    "createdTime": 1700000000000i64,
                    "lastModified": 1700000000000i64,
                    "message": { "title": "Chào bạn", "params": "" },
                    "media": null
                }
            }
        })
        .to_string();
        let (url, handle) = spawn_capture_server(create_body);
        let (session, _dir) = make_session(&url);
        let created = create_quick_message(
            &session,
            &QuickMessageCreateDraft {
                keyword: "hello".into(),
                title: "Chào bạn".into(),
                media_json: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(created.item.id, 55);
        assert_eq!(created.version, Some(4));
        let raw_req = handle.join().unwrap();
        assert!(raw_req.starts_with("GET /api/quickmessage/create?"));
        let params = extract_decrypted_query_params(&raw_req);
        assert_eq!(params["keyword"], "hello");
        assert_eq!(params["message"]["title"], "Chào bạn");
        assert_eq!(params["type"], 0);

        let update_body = json!({
            "error_code": 0,
            "data": {
                "version": 5,
                "item": {
                    "id": 55,
                    "keyword": "hello2",
                    "type": 0,
                    "message": { "title": "Chào mới", "params": "" }
                }
            }
        })
        .to_string();
        let (url, handle) = spawn_capture_server(update_body);
        let (session, _dir) = make_session(&url);
        let updated = update_quick_message(&session, 55, "hello2", "Chào mới", None, None)
            .await
            .unwrap();
        assert_eq!(updated.item.keyword, "hello2");
        let raw_req = handle.join().unwrap();
        assert!(raw_req.starts_with("GET /api/quickmessage/update?"));
        let params = extract_decrypted_query_params(&raw_req);
        assert_eq!(params["itemId"], 55);
        assert_eq!(params["keyword"], "hello2");

        let delete_body = json!({
            "error_code": 0,
            "data": { "itemIds": [55], "version": 6 }
        })
        .to_string();
        let (url, handle) = spawn_capture_server(delete_body);
        let (session, _dir) = make_session(&url);
        let deleted = delete_quick_messages(&session, &[55]).await.unwrap();
        assert_eq!(deleted.item_ids, vec![55]);
        assert_eq!(deleted.version, Some(6));
        let raw_req = handle.join().unwrap();
        assert!(raw_req.starts_with("GET /api/quickmessage/delete?"));
        let params = extract_decrypted_query_params(&raw_req);
        assert_eq!(params["itemIds"], json!([55]));
    }

    #[test]
    fn validation_and_protocol_errors_emit_typed_core_reasons() {
        let bad_draft = QuickMessageCreateDraft {
            keyword: "hi".to_string(),
            title: "hello".to_string(),
            media_json: Some("{not-json".to_string()),
        };
        let err = encode_create_params(&bad_draft, "imei-1").expect_err("bad media_json must fail");
        let typed = err
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            typed.reason,
            Some(CoreErrorReason::InvalidQuickMessageMediaJson)
        );

        let err_ver = encode_list_params(-1, 0, "imei-1").expect_err("negative version must fail");
        let typed_ver = err_ver
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_ver.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            typed_ver.reason,
            Some(CoreErrorReason::InvalidQuickMessageSyncVersion)
        );

        let empty_resp = json!({ "error_code": 0, "data": {} });
        let err_proto =
            parse_mutation_response(&empty_resp, None, "hi", "hello", None, 0, "create failed")
                .expect_err("missing id must fail");
        let typed_proto = err_proto
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_proto.code, CoreErrorCode::Protocol);
        assert_eq!(
            typed_proto.reason,
            Some(CoreErrorReason::QuickMessageResponseMissingId)
        );
    }
}
