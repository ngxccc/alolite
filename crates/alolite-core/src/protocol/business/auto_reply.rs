use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    check_envelope_error, field_str, obj, require_login, unwrap_data, val_i64, WireData,
};

const DEFAULT_CLI_LANG: &str = "vi";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ServerAutoReplyScope {
    #[default]
    Everyone,
    Strangers,
    SpecificFriends,
    ExceptFriends,
    Other(i32),
}

impl ServerAutoReplyScope {
    pub fn from_wire_code(code: i32) -> Self {
        match code {
            0 => Self::Everyone,
            1 => Self::Strangers,
            2 => Self::SpecificFriends,
            3 => Self::ExceptFriends,
            other => Self::Other(other),
        }
    }

    pub fn to_wire_code(self) -> i32 {
        match self {
            Self::Everyone => 0,
            Self::Strangers => 1,
            Self::SpecificFriends => 2,
            Self::ExceptFriends => 3,
            Self::Other(code) => code,
        }
    }

    pub fn requires_uids(self) -> bool {
        matches!(self, Self::SpecificFriends | Self::ExceptFriends)
    }

    pub fn forbids_uids(self) -> bool {
        matches!(self, Self::Everyone | Self::Strangers)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ServerAutoReplyRule {
    pub id: i64,
    pub enable: bool,
    pub content: String,
    pub start_time: i64,
    pub end_time: i64,
    pub recurrence: Vec<String>,
    pub scope: ServerAutoReplyScope,
    pub uids: Vec<String>,
    pub weight: i32,
    pub created_time: i64,
    pub modified_time: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ServerAutoReplyDraft {
    pub enable: bool,
    pub content: String,
    pub start_time: i64,
    pub end_time: i64,
    #[serde(default)]
    pub recurrence: Vec<String>,
    #[serde(default)]
    pub scope: ServerAutoReplyScope,
    #[serde(default)]
    pub uids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ServerAutoReplySnapshot {
    pub rules: Vec<ServerAutoReplyRule>,
    pub version: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ServerAutoReplyRuleWireData {
    #[serde(alias = "ruleId", alias = "itemId")]
    id: Option<Value>,
    #[serde(alias = "isEnable", alias = "enabled")]
    enable: Option<Value>,
    #[serde(alias = "message")]
    content: Option<Value>,
    #[serde(rename = "startTime", alias = "start_time")]
    start_time: Option<Value>,
    #[serde(rename = "endTime", alias = "end_time")]
    end_time: Option<Value>,
    recurrence: Option<Value>,
    scope: Option<Value>,
    uids: Option<Value>,
    weight: Option<Value>,
    #[serde(rename = "createdTime", alias = "created_time", alias = "createTime")]
    created_time: Option<Value>,
    #[serde(rename = "modifiedTime", alias = "modified_time", alias = "updateTime")]
    modified_time: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ServerAutoReplyListWireData {
    version: Option<Value>,
    ver: Option<Value>,
    #[serde(rename = "lastUpdateTime")]
    last_update_time: Option<Value>,
    items: Option<Value>,
    list: Option<Value>,
    #[serde(rename = "autoReplies")]
    auto_replies: Option<Value>,
    rules: Option<Value>,
}

impl ServerAutoReplyListWireData {
    fn resolved_version(&self) -> i64 {
        val_i64(
            self.version
                .as_ref()
                .or(self.ver.as_ref())
                .or(self.last_update_time.as_ref()),
        )
        .unwrap_or(0)
    }

    fn resolved_items(&self) -> Option<&Value> {
        self.items
            .as_ref()
            .or(self.list.as_ref())
            .or(self.auto_replies.as_ref())
            .or(self.rules.as_ref())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ServerAutoReplyMutationWireData {
    item: Option<Value>,
    rule: Option<Value>,
    id: Option<Value>,
}

struct ValidatedDraft {
    enable: bool,
    content: String,
    start_time: i64,
    end_time: i64,
    recurrence: Vec<String>,
    scope: ServerAutoReplyScope,
    uids: Vec<String>,
}

impl ValidatedDraft {
    fn into_rule(
        self,
        id: i64,
        weight: i32,
        created_time: i64,
        modified_time: i64,
    ) -> ServerAutoReplyRule {
        ServerAutoReplyRule {
            id,
            enable: self.enable,
            content: self.content,
            start_time: self.start_time,
            end_time: self.end_time,
            recurrence: self.recurrence,
            scope: self.scope,
            uids: self.uids,
            weight,
            created_time,
            modified_time,
        }
    }
}

fn normalize_cli_lang(cli_lang: Option<&str>) -> &str {
    cli_lang
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_CLI_LANG)
}

fn validate_rule_id(id: i64) -> Result<i64> {
    if id <= 0 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidAutoReplyRuleId,
            "invalid auto-reply rule id",
        )
        .into());
    }
    Ok(id)
}

fn validate_draft(draft: &ServerAutoReplyDraft) -> Result<ValidatedDraft> {
    let content = draft.content.trim().to_string();
    if content.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::AutoReplyContentEmpty,
            "auto-reply content must not be empty",
        )
        .into());
    }

    if draft.start_time < 0 || draft.end_time < 0 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::AutoReplyTimeNegative,
            "auto-reply start_time and end_time must not be negative",
        )
        .into());
    }
    match (draft.start_time, draft.end_time) {
        (0, 0) => {}
        (start, end) if start > 0 && end > 0 && start < end => {}
        _ => {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::AutoReplyTimeRangeInvalid,
                "auto-reply time range must be 0/0 or start_time < end_time",
            )
            .into());
        }
    }

    if let ServerAutoReplyScope::Other(code) = draft.scope {
        if code < 0 {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::InvalidAutoReplyScope,
                "invalid auto-reply scope",
            )
            .into());
        }
    }

    let mut recurrence = Vec::with_capacity(draft.recurrence.len());
    for entry in &draft.recurrence {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::AutoReplyRecurrenceEntryEmpty,
                "auto-reply recurrence must not contain empty entries",
            )
            .into());
        }
        recurrence.push(trimmed.to_string());
    }

    let mut uids = Vec::with_capacity(draft.uids.len());
    for raw_uid in &draft.uids {
        let trimmed = raw_uid.trim();
        if trimmed.is_empty() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::AutoReplyUidEmpty,
                "auto-reply uids must not contain empty IDs",
            )
            .into());
        }
        if !uids.iter().any(|existing| existing == trimmed) {
            uids.push(trimmed.to_string());
        }
    }

    if draft.scope.requires_uids() && uids.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::AutoReplyScopeRequiresUids,
            "selected auto-reply scope requires at least one UID",
        )
        .into());
    }
    if draft.scope.forbids_uids() && !uids.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::AutoReplyScopeForbidsUids,
            "selected auto-reply scope does not allow specific UIDs",
        )
        .into());
    }

    Ok(ValidatedDraft {
        enable: draft.enable,
        content,
        start_time: draft.start_time,
        end_time: draft.end_time,
        recurrence,
        scope: draft.scope,
        uids,
    })
}

fn parse_bool_value(v: Option<&Value>) -> Option<bool> {
    let val = v?;
    if let Some(b) = val.as_bool() {
        return Some(b);
    }
    if let Some(n) = val_i64(Some(val)) {
        return Some(n != 0);
    }
    val.as_str()
        .and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" => Some(true),
            "false" | "no" => Some(false),
            _ => None,
        })
}

fn parse_string_list(v: Option<&Value>) -> Vec<String> {
    let Some(val) = v else {
        return Vec::new();
    };
    let parsed_string;
    let list_val = match val {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Vec::new();
            }
            parsed_string = serde_json::from_str::<Value>(trimmed).unwrap_or(Value::Null);
            &parsed_string
        }
        other => other,
    };
    let Some(arr) = list_val.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let s = field_str(Some(item))?;
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        })
        .collect()
}

fn parse_rule_value(v: &Value) -> Option<ServerAutoReplyRule> {
    let wire = ServerAutoReplyRuleWireData::from_value(v);
    let id = val_i64(wire.id.as_ref()).filter(|&n| n > 0)?;
    let enable = parse_bool_value(wire.enable.as_ref()).unwrap_or(false);
    let content = field_str(wire.content.as_ref()).unwrap_or_default();
    let start_time = val_i64(wire.start_time.as_ref()).unwrap_or(0);
    let end_time = val_i64(wire.end_time.as_ref()).unwrap_or(0);
    let recurrence = parse_string_list(wire.recurrence.as_ref());
    let scope_code = val_i64(wire.scope.as_ref())
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0);
    let uids = parse_string_list(wire.uids.as_ref());
    let weight = val_i64(wire.weight.as_ref())
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0);
    let created_time = val_i64(wire.created_time.as_ref()).unwrap_or(0);
    let modified_time = val_i64(wire.modified_time.as_ref()).unwrap_or(0);

    Some(ServerAutoReplyRule {
        id,
        enable,
        content,
        start_time,
        end_time,
        recurrence,
        scope: ServerAutoReplyScope::from_wire_code(scope_code),
        uids,
        weight,
        created_time,
        modified_time,
    })
}

fn parse_rules_array(val: &Value) -> Vec<ServerAutoReplyRule> {
    let parsed_string;
    let node = match val {
        Value::String(s) => {
            parsed_string = serde_json::from_str::<Value>(s.trim()).unwrap_or(Value::Null);
            &parsed_string
        }
        other => other,
    };
    node.as_array()
        .map(|items| items.iter().filter_map(parse_rule_value).collect())
        .unwrap_or_default()
}

fn encode_draft_params(
    id: Option<i64>,
    draft: &ServerAutoReplyDraft,
    cli_lang: Option<&str>,
) -> Result<Value> {
    let valid = validate_draft(draft)?;
    let mut body = obj(&[
        ("cliLang", json!(normalize_cli_lang(cli_lang))),
        ("enable", json!(valid.enable)),
        ("content", json!(valid.content)),
        ("startTime", json!(valid.start_time)),
        ("endTime", json!(valid.end_time)),
        ("recurrence", json!(valid.recurrence)),
        ("scope", json!(valid.scope.to_wire_code())),
        ("uids", json!(valid.uids)),
    ]);
    if let Some(rule_id) = id {
        if let Some(map) = body.as_object_mut() {
            map.insert("id".into(), json!(rule_id));
        }
    }
    Ok(body)
}

pub fn encode_list_params(version: i64, cli_lang: Option<&str>) -> Value {
    obj(&[
        ("version", json!(version.max(0))),
        ("cliLang", json!(normalize_cli_lang(cli_lang))),
    ])
}

pub fn encode_create_params(draft: &ServerAutoReplyDraft, cli_lang: Option<&str>) -> Result<Value> {
    encode_draft_params(None, draft, cli_lang)
}

pub fn encode_update_params(
    id: i64,
    draft: &ServerAutoReplyDraft,
    cli_lang: Option<&str>,
) -> Result<Value> {
    let id = validate_rule_id(id)?;
    encode_draft_params(Some(id), draft, cli_lang)
}

pub fn encode_delete_params(id: i64, cli_lang: Option<&str>) -> Result<Value> {
    let id = validate_rule_id(id)?;
    Ok(obj(&[
        ("cliLang", json!(normalize_cli_lang(cli_lang))),
        ("id", json!(id)),
    ]))
}

pub fn parse_list_response(resp: &Value) -> Result<ServerAutoReplySnapshot> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    if data.is_null() {
        return Ok(ServerAutoReplySnapshot::default());
    }
    if data.is_array() {
        return Ok(ServerAutoReplySnapshot {
            rules: parse_rules_array(data),
            version: 0,
        });
    }
    let wire = ServerAutoReplyListWireData::from_value(data);
    let rules = wire
        .resolved_items()
        .map(parse_rules_array)
        .unwrap_or_default();
    Ok(ServerAutoReplySnapshot {
        rules,
        version: wire.resolved_version(),
    })
}

pub fn parse_mutation_response(
    resp: &Value,
    fallback_id: Option<i64>,
    draft: &ServerAutoReplyDraft,
) -> Result<ServerAutoReplyRule> {
    check_envelope_error(resp)?;
    let valid = validate_draft(draft)?;

    let data = unwrap_data(resp);
    if !data.is_null() {
        let wrapper = ServerAutoReplyMutationWireData::from_value(data);
        if let Some(candidate) = wrapper.item.as_ref().or(wrapper.rule.as_ref()) {
            if let Some(rule) = parse_rule_value(candidate) {
                return Ok(rule);
            }
        }
        if let Some(rule) = parse_rule_value(data) {
            // Merge submitted draft fields when server returns only `{ "id": ... }`.
            if rule.content.is_empty() {
                return Ok(valid.into_rule(
                    rule.id,
                    rule.weight,
                    rule.created_time,
                    rule.modified_time,
                ));
            }
            return Ok(rule);
        }
    }

    if let Some(id) = fallback_id.filter(|&n| n > 0) {
        return Ok(valid.into_rule(id, 0, 0, 0));
    }

    Err(TypedCoreError::with_reason(
        CoreErrorCode::Protocol,
        CoreErrorReason::AutoReplyResponseMissingId,
        "auto-reply mutation response missing valid rule id",
    )
    .into())
}

pub fn parse_delete_response(resp: &Value, requested_id: i64) -> Result<i64> {
    let requested_id = validate_rule_id(requested_id)?;
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    if !data.is_null() {
        let wrapper = ServerAutoReplyMutationWireData::from_value(data);
        if let Some(id) = val_i64(wrapper.id.as_ref()).filter(|&n| n > 0) {
            return Ok(id);
        }
    }
    Ok(requested_id)
}

pub async fn list_server_auto_replies(
    s: &Session,
    version: i64,
    cli_lang: Option<&str>,
) -> Result<ServerAutoReplySnapshot> {
    require_login(s)?;
    let params = encode_list_params(version, cli_lang);
    let resp = s.api_get(registry::auto_reply::LIST, Some(&params)).await?;
    parse_list_response(&resp)
}

pub async fn create_server_auto_reply(
    s: &Session,
    draft: &ServerAutoReplyDraft,
    cli_lang: Option<&str>,
) -> Result<ServerAutoReplyRule> {
    require_login(s)?;
    let params = encode_create_params(draft, cli_lang)?;
    let resp = s
        .api_post_query(registry::auto_reply::CREATE, Some(&params))
        .await?;
    parse_mutation_response(&resp, None, draft)
}

pub async fn update_server_auto_reply(
    s: &Session,
    id: i64,
    draft: &ServerAutoReplyDraft,
    cli_lang: Option<&str>,
) -> Result<ServerAutoReplyRule> {
    require_login(s)?;
    let params = encode_update_params(id, draft, cli_lang)?;
    let resp = s
        .api_post_query(registry::auto_reply::UPDATE, Some(&params))
        .await?;
    parse_mutation_response(&resp, Some(id), draft)
}

pub async fn delete_server_auto_reply(s: &Session, id: i64, cli_lang: Option<&str>) -> Result<i64> {
    require_login(s)?;
    let params = encode_delete_params(id, cli_lang)?;
    let resp = s
        .api_post_query(registry::auto_reply::DELETE, Some(&params))
        .await?;
    parse_delete_response(&resp, id)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::common::data_dir::AppPaths;
    use crate::protocol::session::LoginInfo;
    use crate::protocol::session::SessionError;

    const TEST_KEY: &[u8] = b"1234567890123456";

    fn make_session(base_url: String) -> (Session, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut s = Session::new(AppPaths::new(dir.path().to_path_buf()), false, false)
            .expect("create session");
        s.secret_key = Some(TEST_KEY.to_vec());
        let mut login = LoginInfo::default();
        login.uin = "100001".into();
        login.display_name = "Biz Account".into();
        s.login = Some(login);
        s.domains.skip_builtin_candidates = true;
        s.domains
            .service_map_candidates
            .insert("auto_reply".into(), vec![base_url]);
        (s, dir)
    }

    struct CapturedRequest {
        method: String,
        target: String,
        body: String,
    }

    fn spawn_mock_http(response_body: String) -> (String, Arc<Mutex<Vec<CapturedRequest>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let captured = Arc::new(Mutex::new(Vec::new()));
        let cap_clone = Arc::clone(&captured);

        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let raw = String::from_utf8_lossy(&buf[..n]);
                let mut lines = raw.lines();
                let req_line = lines.next().unwrap_or("");
                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let target = parts.next().unwrap_or("").to_string();
                let body = raw
                    .split_once("\r\n\r\n")
                    .map(|(_, b)| b.to_string())
                    .unwrap_or_default();

                if let Ok(mut guard) = cap_clone.lock() {
                    guard.push(CapturedRequest {
                        method,
                        target,
                        body,
                    });
                }

                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_body.len(),
                    response_body
                );
                stream
                    .write_all(http_resp.as_bytes())
                    .expect("write mock response");
                stream.flush().expect("flush mock response");
            }
        });

        (format!("http://{addr}"), captured)
    }

    fn decode_query_params(target: &str) -> Value {
        let full = format!("http://localhost{target}");
        let parsed = reqwest::Url::parse(&full).expect("parse target url");
        let decoded = parsed
            .query_pairs()
            .find_map(|(k, v)| (k == "params").then(|| v.into_owned()))
            .expect("params= in query string");
        let plaintext = crate::crypto::decode_aes(TEST_KEY, &decoded).expect("decrypt params");
        serde_json::from_str(&plaintext).expect("parse decrypted JSON")
    }

    fn sample_draft() -> ServerAutoReplyDraft {
        ServerAutoReplyDraft {
            enable: true,
            content: "  Xin chào, shop sẽ phản hồi sớm!  ".into(),
            start_time: 1_700_000_000,
            end_time: 1_700_003_600,
            recurrence: vec!["RRULE:FREQ=DAILY;".into()],
            scope: ServerAutoReplyScope::SpecificFriends,
            uids: vec!["user-1".into(), " user-2 ".into(), "user-1".into()],
        }
    }

    #[test]
    fn encode_list_params_defaults_lang_and_clamps_negative_version() {
        let encoded = encode_list_params(-5, None);
        assert_eq!(encoded, json!({"version": 0, "cliLang": "vi"}));

        let custom = encode_list_params(12, Some(" en "));
        assert_eq!(custom, json!({"version": 12, "cliLang": "en"}));
    }

    #[test]
    fn encode_create_and_update_params_serialize_typed_fields_and_dedupe_uids() {
        let draft = sample_draft();
        let created = encode_create_params(&draft, Some("vi")).expect("encode create");
        assert_eq!(
            created,
            json!({
                "cliLang": "vi",
                "enable": true,
                "content": "Xin chào, shop sẽ phản hồi sớm!",
                "startTime": 1_700_000_000,
                "endTime": 1_700_003_600,
                "recurrence": ["RRULE:FREQ=DAILY;"],
                "scope": 2,
                "uids": ["user-1", "user-2"],
            })
        );

        let updated = encode_update_params(99, &draft, None).expect("encode update");
        assert_eq!(updated["id"], json!(99));
        assert_eq!(updated["scope"], json!(2));
        assert_eq!(updated["uids"], json!(["user-1", "user-2"]));
    }

    #[test]
    fn validation_rejects_invalid_schedule_bounds() {
        let mut reversed = sample_draft();
        reversed.start_time = 200;
        reversed.end_time = 100;
        assert!(encode_create_params(&reversed, None).is_err());

        let mut equal = sample_draft();
        equal.start_time = 500;
        equal.end_time = 500;
        assert!(encode_create_params(&equal, None).is_err());

        let mut half_bounded = sample_draft();
        half_bounded.start_time = 500;
        half_bounded.end_time = 0;
        assert!(encode_create_params(&half_bounded, None).is_err());

        let mut negative = sample_draft();
        negative.start_time = -1;
        assert!(encode_create_params(&negative, None).is_err());
    }

    #[test]
    fn validation_rejects_invalid_scope_uids_content_recurrence_and_id() {
        let mut blank_content = sample_draft();
        blank_content.content = "   ".into();
        assert!(encode_create_params(&blank_content, None).is_err());

        let mut missing_uids = sample_draft();
        missing_uids.scope = ServerAutoReplyScope::ExceptFriends;
        missing_uids.uids.clear();
        assert!(encode_create_params(&missing_uids, None).is_err());

        let mut stray_uids = sample_draft();
        stray_uids.scope = ServerAutoReplyScope::Everyone;
        assert!(encode_create_params(&stray_uids, None).is_err());

        let mut negative_scope = sample_draft();
        negative_scope.scope = ServerAutoReplyScope::Other(-1);
        assert!(encode_create_params(&negative_scope, None).is_err());

        let mut blank_uid = sample_draft();
        blank_uid.uids = vec!["user-1".into(), "  ".into()];
        assert!(encode_create_params(&blank_uid, None).is_err());

        let mut blank_recurrence = sample_draft();
        blank_recurrence.recurrence = vec!["".into()];
        assert!(encode_create_params(&blank_recurrence, None).is_err());

        assert!(encode_update_params(0, &sample_draft(), None).is_err());
        assert!(encode_delete_params(-3, None).is_err());
    }

    #[test]
    fn validation_accepts_always_on_schedule_and_everyone_scope() {
        let draft = ServerAutoReplyDraft {
            enable: true,
            content: "Ngoài giờ làm việc".into(),
            start_time: 0,
            end_time: 0,
            recurrence: Vec::new(),
            scope: ServerAutoReplyScope::Everyone,
            uids: Vec::new(),
        };
        let encoded = encode_create_params(&draft, None).expect("always-on draft valid");
        assert_eq!(encoded["startTime"], json!(0));
        assert_eq!(encoded["endTime"], json!(0));
        assert_eq!(encoded["scope"], json!(0));
        assert_eq!(encoded["uids"], json!([]));
    }

    #[test]
    fn parse_list_response_handles_nested_data_aliases_and_stringified_numbers() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "version": "42",
                "items": [
                    {
                        "id": "101",
                        "isEnable": 1,
                        "content": "Chào khách hàng",
                        "startTime": "1700000000",
                        "endTime": 1700003600,
                        "recurrence": ["RRULE:FREQ=DAILY;"],
                        "scope": "2",
                        "uids": [1001, "1002"],
                        "weight": 5,
                        "createdTime": 1699990000,
                        "modifiedTime": 1699995000
                    }
                ]
            }
        });

        let snapshot = parse_list_response(&resp).expect("parse list");
        assert_eq!(snapshot.version, 42);
        assert_eq!(snapshot.rules.len(), 1);
        let rule = &snapshot.rules[0];
        assert_eq!(rule.id, 101);
        assert!(rule.enable);
        assert_eq!(rule.content, "Chào khách hàng");
        assert_eq!(rule.start_time, 1_700_000_000);
        assert_eq!(rule.end_time, 1_700_003_600);
        assert_eq!(rule.recurrence, vec!["RRULE:FREQ=DAILY;"]);
        assert_eq!(rule.scope, ServerAutoReplyScope::SpecificFriends);
        assert_eq!(rule.uids, vec!["1001", "1002"]);
        assert_eq!(rule.weight, 5);
    }

    #[test]
    fn parse_list_response_surfaces_nested_error_envelope() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "error_code": 403,
                "error_message": "zBusiness required"
            }
        });
        let err = parse_list_response(&resp).expect_err("must fail on nested error_code");
        let se = err.downcast_ref::<SessionError>().expect("SessionError");
        assert_eq!(se.code, 403);
        assert_eq!(se.message, "zBusiness required");
    }

    #[test]
    fn parse_mutation_response_merges_draft_and_errors_when_create_omits_id() {
        let resp = json!({
            "error_code": 0,
            "data": { "id": 777 }
        });
        let rule = parse_mutation_response(&resp, None, &sample_draft()).expect("parse create");
        assert_eq!(rule.id, 777);
        assert_eq!(rule.content, "Xin chào, shop sẽ phản hồi sớm!");
        assert_eq!(rule.scope, ServerAutoReplyScope::SpecificFriends);
        assert_eq!(rule.uids, vec!["user-1", "user-2"]);

        let missing_id = json!({ "error_code": 0, "data": {} });
        assert!(parse_mutation_response(&missing_id, None, &sample_draft()).is_err());
    }

    #[test]
    fn parse_delete_response_falls_back_to_requested_id_when_data_is_null() {
        let resp = json!({ "error_code": 0, "data": null });
        assert_eq!(parse_delete_response(&resp, 88).expect("delete ack"), 88);
    }

    #[tokio::test]
    async fn list_endpoint_uses_get_with_encrypted_query_params() {
        // (INV-1)
        let resp_body = json!({
            "error_code": 0,
            "data": {
                "version": 3,
                "items": [
                    {
                        "id": 10,
                        "enable": true,
                        "content": "Auto reply",
                        "startTime": 0,
                        "endTime": 0,
                        "recurrence": [],
                        "scope": 0,
                        "uids": []
                    }
                ]
            }
        })
        .to_string();
        let (base_url, captured) = spawn_mock_http(resp_body);
        let (session, _dir) = make_session(base_url);

        let snapshot = list_server_auto_replies(&session, 0, Some("vi"))
            .await
            .expect("list succeeds");
        assert_eq!(snapshot.version, 3);
        assert_eq!(snapshot.rules.len(), 1);
        assert_eq!(snapshot.rules[0].id, 10);

        let reqs = captured.lock().expect("lock captured");
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].method, "GET");
        assert!(reqs[0].target.starts_with("/api/autoreply/list?"));
        let decoded = decode_query_params(&reqs[0].target);
        assert_eq!(decoded, json!({"version": 0, "cliLang": "vi"}));
    }

    #[tokio::test]
    async fn create_update_delete_endpoints_use_post_with_encrypted_query_params() {
        // (INV-1)
        let create_resp = json!({
            "error_code": 0,
            "data": {
                "item": {
                    "id": 55,
                    "enable": true,
                    "content": "Xin chào, shop sẽ phản hồi sớm!",
                    "startTime": 1_700_000_000,
                    "endTime": 1_700_003_600,
                    "recurrence": ["RRULE:FREQ=DAILY;"],
                    "scope": 2,
                    "uids": ["user-1", "user-2"]
                }
            }
        })
        .to_string();
        let (create_url, create_cap) = spawn_mock_http(create_resp);
        let (s_create, _d1) = make_session(create_url);
        let created = create_server_auto_reply(&s_create, &sample_draft(), Some("vi"))
            .await
            .expect("create succeeds");
        assert_eq!(created.id, 55);
        {
            let reqs = create_cap.lock().expect("lock create");
            assert_eq!(reqs[0].method, "POST");
            assert!(reqs[0].target.starts_with("/api/autoreply/create?"));
            assert!(reqs[0].body.is_empty());
            let decoded = decode_query_params(&reqs[0].target);
            assert_eq!(decoded["scope"], json!(2));
            assert_eq!(decoded["uids"], json!(["user-1", "user-2"]));
        }

        let update_resp = json!({ "error_code": 0, "data": { "id": 55 } }).to_string();
        let (update_url, update_cap) = spawn_mock_http(update_resp);
        let (s_update, _d2) = make_session(update_url);
        let updated = update_server_auto_reply(&s_update, 55, &sample_draft(), Some("vi"))
            .await
            .expect("update succeeds");
        assert_eq!(updated.id, 55);
        {
            let reqs = update_cap.lock().expect("lock update");
            assert_eq!(reqs[0].method, "POST");
            assert!(reqs[0].target.starts_with("/api/autoreply/update?"));
            assert!(reqs[0].body.is_empty());
            let decoded = decode_query_params(&reqs[0].target);
            assert_eq!(decoded["id"], json!(55));
        }

        let delete_resp = json!({ "error_code": 0, "data": { "id": 55 } }).to_string();
        let (delete_url, delete_cap) = spawn_mock_http(delete_resp);
        let (s_delete, _d3) = make_session(delete_url);
        let deleted_id = delete_server_auto_reply(&s_delete, 55, Some("vi"))
            .await
            .expect("delete succeeds");
        assert_eq!(deleted_id, 55);
        {
            let reqs = delete_cap.lock().expect("lock delete");
            assert_eq!(reqs[0].method, "POST");
            assert!(reqs[0].target.starts_with("/api/autoreply/delete?"));
            assert!(reqs[0].body.is_empty());
            let decoded = decode_query_params(&reqs[0].target);
            assert_eq!(decoded, json!({"cliLang": "vi", "id": 55}));
        }
    }

    #[test]
    fn validation_and_protocol_errors_emit_typed_core_reasons() {
        let mut bad_time = sample_draft();
        bad_time.start_time = 200;
        bad_time.end_time = 100;
        let err = encode_create_params(&bad_time, None).expect_err("bad range must fail");
        let typed = err
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            typed.reason,
            Some(CoreErrorReason::AutoReplyTimeRangeInvalid)
        );

        let err_id = encode_delete_params(0, None).expect_err("zero id must fail");
        let typed_id = err_id
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_id.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            typed_id.reason,
            Some(CoreErrorReason::InvalidAutoReplyRuleId)
        );

        let empty_resp = json!({ "error_code": 0, "data": {} });
        let err_proto = parse_mutation_response(&empty_resp, None, &sample_draft())
            .expect_err("missing id must fail");
        let typed_proto = err_proto
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_proto.code, CoreErrorCode::Protocol);
        assert_eq!(
            typed_proto.reason,
            Some(CoreErrorReason::AutoReplyResponseMissingId)
        );
    }
}
