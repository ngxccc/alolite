use std::collections::HashSet;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    field_str, iter_control_items, obj, parse_control_data, require_login, strip_group_prefix,
    unwrap_data, val_bool, val_i64, val_u64, ActionAck, ErrorEnvelopeWireData, WireData,
};

pub const MIN_POLL_OPTIONS: usize = 2;
pub const MAX_POLL_OPTIONS: usize = 30;
pub const POLL_TYPE_STANDARD: i32 = 0;
pub const ERROR_CODE_INVALID_GROUP: i64 = 161;

pub fn is_poll_msg_type(msg_type: &str) -> bool {
    matches!(
        msg_type.to_ascii_lowercase().as_str(),
        "group.poll" | "chat.poll" | "poll" | "26"
    )
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PollOption {
    pub option_id: i64,
    pub content: String,
    pub votes: u32,
    pub voted: bool,
    pub voters: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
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

impl PollDetail {
    /// Disabled when no votes exist, poll is anonymous, or vote preview is hidden.
    pub fn can_view_voters(&self) -> bool {
        self.total_votes > 0 && !self.is_anonymous && !self.is_hide_vote_preview
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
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

impl CreatePollRequest {
    pub fn validate(&self) -> Result<()> {
        let group_id = strip_group_prefix(self.group_id.trim());
        if group_id.is_empty() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::InvalidPollGroupId,
                "invalid poll group id",
            )
            .into());
        }
        if self.question.trim().is_empty() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::InvalidPollQuestion,
                "invalid poll question",
            )
            .into());
        }
        let valid_options = self
            .options
            .iter()
            .filter(|opt| !opt.trim().is_empty())
            .count();
        if valid_options < MIN_POLL_OPTIONS {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::PollOptionsTooFew,
                format!("poll requires at least {MIN_POLL_OPTIONS} options"),
            )
            .with_param("min", MIN_POLL_OPTIONS)
            .into());
        }
        if valid_options > MAX_POLL_OPTIONS {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::PollOptionsTooMany,
                format!("poll allows at most {MAX_POLL_OPTIONS} options"),
            )
            .with_param("max", MAX_POLL_OPTIONS)
            .into());
        }
        if self.expired_time < 0 {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::InvalidPollExpiry,
                "invalid poll expiry",
            )
            .into());
        }
        Ok(())
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type,
)]
#[serde(rename_all = "snake_case")]
pub enum PollUpdateAction {
    Created,
    Voted,
    OptionAdded,
    Ended,
    #[default]
    Updated,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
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

impl PollOptionWireData {
    pub fn into_option(self) -> PollOption {
        let option_id = val_i64(self.option_id.as_ref()).unwrap_or(0);
        let content = field_str(self.content.as_ref()).unwrap_or_default();
        let voters: Vec<String> = self
            .voters
            .unwrap_or_default()
            .iter()
            .filter_map(|v| field_str(Some(v)))
            .collect();
        let votes = val_u64(self.votes.as_ref())
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or_else(|| voters.len().min(u32::MAX as usize) as u32);
        let voted = val_bool(self.voted.as_ref()).unwrap_or(false);
        PollOption {
            option_id,
            content,
            votes,
            voted,
            voters,
        }
    }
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

impl PollDetailWireData {
    pub fn into_detail(self) -> PollDetail {
        let poll_id = val_i64(self.poll_id.as_ref()).unwrap_or(0);
        let group_id = field_str(self.group_id.as_ref())
            .map(|g| strip_group_prefix(&g).to_string())
            .unwrap_or_default();
        let creator = field_str(self.creator.as_ref()).unwrap_or_default();
        let question = field_str(self.question.as_ref()).unwrap_or_default();
        let options: Vec<PollOption> = self
            .options
            .unwrap_or_default()
            .iter()
            .filter_map(|v| {
                if v.is_object() {
                    Some(PollOptionWireData::from_value(v).into_option())
                } else {
                    field_str(Some(v)).map(|text| PollOption {
                        content: text,
                        ..Default::default()
                    })
                }
            })
            .collect();
        let computed_votes: u32 = options
            .iter()
            .fold(0u32, |acc, opt| acc.saturating_add(opt.votes));
        let total_votes = val_u64(self.total_votes.as_ref())
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or(computed_votes);
        PollDetail {
            poll_id,
            group_id,
            creator,
            question,
            options,
            allow_multi_choices: val_bool(self.allow_multi_choices.as_ref()).unwrap_or(false),
            allow_add_new_option: val_bool(self.allow_add_new_option.as_ref()).unwrap_or(false),
            is_anonymous: val_bool(self.is_anonymous.as_ref()).unwrap_or(false),
            is_hide_vote_preview: val_bool(self.is_hide_vote_preview.as_ref()).unwrap_or(false),
            is_closed: val_bool(self.is_closed.as_ref()).unwrap_or(false),
            poll_type: val_i64(self.poll_type.as_ref())
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(POLL_TYPE_STANDARD),
            created_time: val_i64(self.created_time.as_ref()).unwrap_or(0),
            expired_time: val_i64(self.expired_time.as_ref()).unwrap_or(0),
            total_votes,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PollRealtimeEnvelopeWireData {
    #[serde(rename = "msgType", alias = "messageType", alias = "type")]
    msg_type: Option<Value>,
    #[serde(rename = "act", alias = "action", alias = "subType")]
    action: Option<Value>,
    #[serde(rename = "pollId", alias = "poll_id")]
    poll_id: Option<Value>,
    #[serde(rename = "group_id", alias = "groupId", alias = "grid")]
    group_id: Option<Value>,
    #[serde(rename = "idTo", alias = "toId")]
    id_to: Option<Value>,
    #[serde(rename = "question", alias = "title")]
    question: Option<Value>,
    #[serde(rename = "is_closed", alias = "isClosed", alias = "closed")]
    is_closed: Option<Value>,
    #[serde(rename = "params")]
    params: Option<Value>,
    #[serde(rename = "data")]
    data: Option<Value>,
    #[serde(rename = "content")]
    content: Option<Value>,
    #[serde(rename = "options")]
    options: Option<Vec<Value>>,
}

impl PollRealtimeEnvelopeWireData {
    fn poll_id_value(&self) -> Option<i64> {
        val_i64(self.poll_id.as_ref()).filter(|&id| id > 0)
    }

    fn group_id_value(&self) -> Option<String> {
        field_str(self.group_id.as_ref())
            .or_else(|| field_str(self.id_to.as_ref()))
            .map(|g| strip_group_prefix(&g).to_string())
            .filter(|g| !g.is_empty())
    }

    fn question_value(&self) -> Option<String> {
        field_str(self.question.as_ref())
    }

    fn action_value(&self) -> Option<String> {
        field_str(self.action.as_ref())
    }

    fn msg_type_value(&self) -> String {
        field_str(self.msg_type.as_ref())
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    fn has_options(&self) -> bool {
        self.options.as_ref().is_some_and(|arr| !arr.is_empty())
    }
}

pub fn extract_poll_id_from_message(raw_msg: &Value) -> Option<i64> {
    let outer = PollRealtimeEnvelopeWireData::from_value(raw_msg);
    if let Some(id) = outer.poll_id_value() {
        return Some(id);
    }
    for raw_nested in [&outer.params, &outer.content, &outer.data] {
        let parsed = parse_control_data(raw_nested.as_ref());
        if !parsed.is_object() {
            continue;
        }
        let inner = PollRealtimeEnvelopeWireData::from_value(&parsed);
        if let Some(id) = inner.poll_id_value() {
            return Some(id);
        }
        if inner.params.is_some() {
            let deeper_val = parse_control_data(inner.params.as_ref());
            if deeper_val.is_object() {
                let deeper = PollRealtimeEnvelopeWireData::from_value(&deeper_val);
                if let Some(id) = deeper.poll_id_value() {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn dedup_i64_preserve_order(ids: &[i64]) -> Vec<i64> {
    let mut seen = HashSet::with_capacity(ids.len());
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}

fn ensure_poll_ok_code(resp: &Value, context: &str, check_invalid_group: bool) -> Result<()> {
    let env = ErrorEnvelopeWireData::parse(resp);
    let code = val_i64(env.error_code.as_ref()).unwrap_or(0);
    if check_invalid_group && code == ERROR_CODE_INVALID_GROUP {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::PollGroupInaccessible,
            format!("poll group is invalid or inaccessible (error_code={code})"),
        )
        .with_param("code", code)
        .into());
    }
    if code != 0 {
        let msg = env.message();
        let detail = if msg.is_empty() { "unknown" } else { msg };
        bail!("{context}: error_code={code} ({detail})");
    }
    Ok(())
}

pub fn build_create_poll_params(req: &CreatePollRequest, imei: &str) -> Result<Value> {
    req.validate()?;
    let group_id = strip_group_prefix(req.group_id.trim());
    let options: Vec<String> = req
        .options
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let pin_act = i32::from(req.pin_to_board);
    let mut pairs = vec![
        ("group_id", json!(group_id)),
        ("question", json!(req.question.trim())),
        ("options", json!(options)),
        ("allow_multi_choices", json!(req.allow_multi_choices)),
        ("allow_add_new_option", json!(req.allow_add_new_option)),
        ("is_anonymous", json!(req.is_anonymous)),
        ("poll_type", json!(POLL_TYPE_STANDARD)),
        ("expired_time", json!(req.expired_time)),
        ("pinAct", json!(pin_act)),
        ("src", json!(1)),
        ("imei", json!(imei)),
    ];
    if req.is_hide_vote_preview {
        pairs.push(("is_hide_vote_preview", json!(true)));
    }
    Ok(obj(&pairs))
}

pub fn build_poll_detail_params(poll_id: i64, imei: &str) -> Result<Value> {
    if poll_id <= 0 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidPollId,
            "invalid poll id",
        )
        .into());
    }
    Ok(obj(&[("poll_id", json!(poll_id)), ("imei", json!(imei))]))
}

/// Empty `option_ids` clears all votes for the current user (unvote).
pub fn build_vote_poll_params(poll_id: i64, option_ids: &[i64], imei: &str) -> Result<Value> {
    if poll_id <= 0 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidPollId,
            "invalid poll id",
        )
        .into());
    }
    let unique_ids = dedup_i64_preserve_order(option_ids);
    Ok(obj(&[
        ("poll_id", json!(poll_id)),
        ("option_ids", json!(unique_ids)),
        ("imei", json!(imei)),
    ]))
}

pub fn build_add_poll_option_params(
    poll_id: i64,
    new_options: &[String],
    voted_option_ids: &[i64],
    imei: &str,
) -> Result<Value> {
    if poll_id <= 0 {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidPollId,
            "invalid poll id",
        )
        .into());
    }
    let cleaned: Vec<String> = new_options
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if cleaned.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidPollNewOption,
            "invalid new poll option",
        )
        .into());
    }
    let unique_voted = dedup_i64_preserve_order(voted_option_ids);
    Ok(obj(&[
        ("poll_id", json!(poll_id)),
        ("new_options", json!(cleaned)),
        ("voted_option_ids", json!(unique_voted)),
        ("imei", json!(imei)),
    ]))
}

pub fn build_share_poll_params(poll_id: i64, imei: &str) -> Result<Value> {
    build_poll_detail_params(poll_id, imei)
}

pub fn build_end_poll_params(poll_id: i64, imei: &str) -> Result<Value> {
    build_poll_detail_params(poll_id, imei)
}

fn parse_poll_detail_response_inner(
    resp: &Value,
    context: &str,
    check_invalid_group: bool,
) -> Result<PollDetail> {
    ensure_poll_ok_code(resp, context, check_invalid_group)?;
    let data = unwrap_data(resp);
    let detail = PollDetailWireData::from_value(data).into_detail();
    if detail.poll_id <= 0 {
        bail!("{context}: response missing valid poll_id");
    }
    Ok(detail)
}

pub fn parse_poll_detail_response(resp: &Value, context: &str) -> Result<PollDetail> {
    parse_poll_detail_response_inner(resp, context, false)
}

pub fn parse_create_poll_response(resp: &Value, context: &str) -> Result<PollDetail> {
    parse_poll_detail_response_inner(resp, context, true)
}

pub fn parse_poll_action_response(resp: &Value, context: &str) -> Result<Option<PollDetail>> {
    ensure_poll_ok_code(resp, context, false)?;
    let data = unwrap_data(resp);
    if !data.is_object() {
        return Ok(None);
    }
    let detail = PollDetailWireData::from_value(data).into_detail();
    if detail.poll_id > 0 && !detail.options.is_empty() {
        Ok(Some(detail))
    } else {
        Ok(None)
    }
}

fn classify_poll_action(raw: &str) -> PollUpdateAction {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("create") || lower.contains("new") {
        PollUpdateAction::Created
    } else if lower.contains("end") || lower.contains("lock") || lower.contains("close") {
        PollUpdateAction::Ended
    } else if lower.contains("add") && lower.contains("opt") {
        PollUpdateAction::OptionAdded
    } else if lower.contains("vote") {
        PollUpdateAction::Voted
    } else {
        PollUpdateAction::Updated
    }
}

fn parse_realtime_poll_candidate(item: &Value) -> Option<PollRealtimeUpdate> {
    let outer = PollRealtimeEnvelopeWireData::from_value(item);
    let msg_type = outer.msg_type_value();
    let outer_act = outer.action_value().unwrap_or_default();

    let params_val = parse_control_data(
        outer
            .params
            .as_ref()
            .or(outer.data.as_ref())
            .or(outer.content.as_ref()),
    );
    let inner = if params_val.is_object() {
        PollRealtimeEnvelopeWireData::from_value(&params_val)
    } else {
        PollRealtimeEnvelopeWireData::default()
    };
    let nested_val = if inner.params.is_some() {
        parse_control_data(inner.params.as_ref())
    } else {
        Value::Null
    };
    let nested = if nested_val.is_object() {
        PollRealtimeEnvelopeWireData::from_value(&nested_val)
    } else {
        PollRealtimeEnvelopeWireData::default()
    };

    let is_poll_type =
        is_poll_msg_type(&msg_type) || outer_act.to_ascii_lowercase().contains("poll");

    let (source_val, source_wire) = if nested.poll_id_value().is_some() {
        (&nested_val, &nested)
    } else if inner.poll_id_value().is_some() {
        (&params_val, &inner)
    } else if is_poll_type {
        if params_val.is_object() {
            (&params_val, &inner)
        } else {
            (item, &outer)
        }
    } else {
        return None;
    };

    let poll_id = source_wire
        .poll_id_value()
        .or_else(|| outer.poll_id_value())?;

    let group_id = source_wire
        .group_id_value()
        .or_else(|| outer.group_id_value())
        .unwrap_or_default();

    let question = source_wire
        .question_value()
        .or_else(|| inner.question_value());

    let action_hint = source_wire
        .action_value()
        .filter(|s| !s.is_empty())
        .unwrap_or(outer_act);
    let action = if !action_hint.is_empty() {
        classify_poll_action(&action_hint)
    } else if val_bool(source_wire.is_closed.as_ref()) == Some(true) {
        PollUpdateAction::Ended
    } else if is_poll_msg_type(&msg_type) {
        PollUpdateAction::Created
    } else {
        PollUpdateAction::Updated
    };

    let detail = source_wire.has_options().then(|| {
        let mut parsed = PollDetailWireData::from_value(source_val).into_detail();
        if parsed.poll_id <= 0 {
            parsed.poll_id = poll_id;
        }
        if parsed.group_id.is_empty() {
            parsed.group_id = group_id.clone();
        }
        if parsed.question.is_empty() {
            if let Some(ref q) = question {
                parsed.question = q.clone();
            }
        }
        parsed
    });

    Some(PollRealtimeUpdate {
        poll_id,
        group_id,
        question,
        action,
        detail,
    })
}

pub fn extract_poll_realtime_updates(data_node: &Value) -> Vec<PollRealtimeUpdate> {
    let mut updates: Vec<PollRealtimeUpdate> = Vec::new();

    let mut push_if_new = |candidate: &Value| {
        if let Some(update) = parse_realtime_poll_candidate(candidate) {
            if !updates.contains(&update) {
                updates.push(update);
            }
        }
    };

    for item in iter_control_items(data_node) {
        push_if_new(item);
    }
    for bucket in ["groupMsgs", "msgs", "messages"] {
        if let Some(arr) = data_node.get(bucket).and_then(Value::as_array) {
            for item in arr {
                push_if_new(item);
            }
        }
    }
    updates
}

/// Create a group poll via `POST /api/poll/create` (`12080`, `INV-1`).
pub async fn create_poll(s: &Session, req: &CreatePollRequest) -> Result<PollDetail> {
    require_login(s)?;
    let params = build_create_poll_params(req, &s.imei)?;
    let resp = s
        .api_post(registry::group_poll::CREATE, Some(&params))
        .await?;
    parse_create_poll_response(&resp, "polls::create_poll")
}

/// Fetch poll state and voter lists via `GET /api/poll/detail` (`12081`, `INV-1`).
pub async fn get_poll_detail(s: &Session, poll_id: i64) -> Result<PollDetail> {
    require_login(s)?;
    let params = build_poll_detail_params(poll_id, &s.imei)?;
    let resp = s
        .api_get(registry::group_poll::DETAIL, Some(&params))
        .await?;
    parse_poll_detail_response(&resp, "polls::get_poll_detail")
}

/// Submit or clear poll votes via `GET /api/poll/vote` (`12084`, `INV-1`).
pub async fn vote_poll(
    s: &Session,
    poll_id: i64,
    option_ids: &[i64],
) -> Result<Option<PollDetail>> {
    require_login(s)?;
    let params = build_vote_poll_params(poll_id, option_ids, &s.imei)?;
    let resp = s.api_get(registry::group_poll::VOTE, Some(&params)).await?;
    parse_poll_action_response(&resp, "polls::vote_poll")
}

/// Append poll options and preserve selected votes via `GET /api/poll/option/add` (`12083`, `INV-1`).
pub async fn add_poll_option(
    s: &Session,
    poll_id: i64,
    new_options: &[String],
    voted_option_ids: &[i64],
) -> Result<Option<PollDetail>> {
    require_login(s)?;
    let params = build_add_poll_option_params(poll_id, new_options, voted_option_ids, &s.imei)?;
    let resp = s
        .api_get(registry::group_poll::OPTION_ADD, Some(&params))
        .await?;
    parse_poll_action_response(&resp, "polls::add_poll_option")
}

/// Share a poll into the group via `POST /api/poll/share` (`12085`, `INV-1`).
pub async fn share_poll(s: &Session, poll_id: i64) -> Result<ActionAck> {
    require_login(s)?;
    let params = build_share_poll_params(poll_id, &s.imei)?;
    let resp = s
        .api_post(registry::group_poll::SHARE, Some(&params))
        .await?;
    ensure_poll_ok_code(&resp, "polls::share_poll", false)?;
    Ok(ActionAck::from_wire(&resp))
}

/// Permanently lock a poll via `POST /api/poll/end` (`12089`, `INV-1`).
pub async fn lock_poll(s: &Session, poll_id: i64) -> Result<ActionAck> {
    require_login(s)?;
    let params = build_end_poll_params(poll_id, &s.imei)?;
    let resp = s.api_post(registry::group_poll::END, Some(&params)).await?;
    ensure_poll_ok_code(&resp, "polls::lock_poll", false)?;
    Ok(ActionAck::from_wire(&resp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_create_request() -> CreatePollRequest {
        CreatePollRequest {
            group_id: "group_987654".into(),
            question: "Lunch spot today?".into(),
            options: vec!["Pho".into(), "Banh mi".into()],
            allow_multi_choices: true,
            allow_add_new_option: true,
            is_anonymous: false,
            is_hide_vote_preview: false,
            expired_time: 1_760_000_000_000,
            pin_to_board: true,
        }
    }

    #[test]
    fn build_create_poll_params_strips_group_prefix_and_matches_spec_schema() {
        let req = sample_create_request();
        let params = build_create_poll_params(&req, "test-imei-1").unwrap();
        assert_eq!(params["group_id"], "987654");
        assert_eq!(params["question"], "Lunch spot today?");
        assert_eq!(params["options"], json!(["Pho", "Banh mi"]));
        assert_eq!(params["allow_multi_choices"], true);
        assert_eq!(params["allow_add_new_option"], true);
        assert_eq!(params["is_anonymous"], false);
        assert!(params.get("is_hide_vote_preview").is_none());
        assert_eq!(params["poll_type"], 0);
        assert_eq!(params["expired_time"], 1_760_000_000_000_i64);
        assert_eq!(params["pinAct"], 1);
        assert_eq!(params["src"], 1);
        assert_eq!(params["imei"], "test-imei-1");

        let mut hidden = sample_create_request();
        hidden.is_hide_vote_preview = true;
        let hidden_params = build_create_poll_params(&hidden, "test-imei-1").unwrap();
        assert_eq!(hidden_params["is_hide_vote_preview"], true);
    }

    #[test]
    fn build_create_poll_params_rejects_fewer_than_two_or_more_than_thirty_options() {
        let mut too_few = sample_create_request();
        too_few.options = vec!["Only one".into(), "   ".into()];
        assert!(build_create_poll_params(&too_few, "imei").is_err());

        let mut too_many = sample_create_request();
        too_many.options = (1..=31).map(|i| format!("Option {i}")).collect();
        assert!(build_create_poll_params(&too_many, "imei").is_err());

        let mut empty_question = sample_create_request();
        empty_question.question = "   ".into();
        assert!(build_create_poll_params(&empty_question, "imei").is_err());

        let mut empty_group = sample_create_request();
        empty_group.group_id = "group_".into();
        assert!(build_create_poll_params(&empty_group, "imei").is_err());
    }

    #[test]
    fn build_vote_poll_params_supports_unvote_and_deduplicates_option_ids() {
        let voted = build_vote_poll_params(42, &[10, 20, 10, 30], "imei-1").unwrap();
        assert_eq!(voted["poll_id"], 42);
        assert_eq!(voted["option_ids"], json!([10, 20, 30]));
        assert_eq!(voted["imei"], "imei-1");

        let unvoted = build_vote_poll_params(42, &[], "imei-1").unwrap();
        assert_eq!(unvoted["option_ids"], json!([]));

        assert!(build_vote_poll_params(0, &[10], "imei-1").is_err());
    }

    #[test]
    fn build_add_poll_option_params_trims_and_preserves_voted_ids() {
        let params = build_add_poll_option_params(
            77,
            &["  Bun cha  ".into(), "".into(), "Com tam".into()],
            &[1, 2, 1],
            "imei-1",
        )
        .unwrap();
        assert_eq!(params["poll_id"], 77);
        assert_eq!(params["new_options"], json!(["Bun cha", "Com tam"]));
        assert_eq!(params["voted_option_ids"], json!([1, 2]));
        assert_eq!(params["imei"], "imei-1");

        assert!(build_add_poll_option_params(77, &["  ".into()], &[], "imei-1").is_err());
    }

    #[test]
    fn parse_poll_detail_response_handles_mixed_wire_types_null_arrays_and_voters() {
        let resp = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": {
                "poll_id": "5501",
                "group_id": "g12345",
                "creatorUid": 9001,
                "question": "Team outing?",
                "allow_multi_choices": 1,
                "allow_add_new_option": "true",
                "is_anonymous": 0,
                "is_hide_vote_preview": false,
                "is_closed": false,
                "poll_type": 0,
                "created_time": "1760000000000",
                "expired_time": 0,
                "options": [
                    {
                        "option_id": 101,
                        "content": "Beach",
                        "votes": 2,
                        "voted": true,
                        "voters": ["user-1", 2002]
                    },
                    {
                        "optionId": "102",
                        "title": "Mountain",
                        "votes": 0,
                        "voters": null
                    }
                ]
            }
        });

        let detail = parse_poll_detail_response(&resp, "test").unwrap();
        assert_eq!(detail.poll_id, 5501);
        assert_eq!(detail.group_id, "12345");
        assert_eq!(detail.creator, "9001");
        assert_eq!(detail.question, "Team outing?");
        assert!(detail.allow_multi_choices);
        assert!(detail.allow_add_new_option);
        assert!(!detail.is_anonymous);
        assert!(!detail.is_hide_vote_preview);
        assert!(!detail.is_closed);
        assert_eq!(detail.created_time, 1_760_000_000_000);
        assert_eq!(detail.total_votes, 2);
        assert!(detail.can_view_voters());

        assert_eq!(detail.options.len(), 2);
        assert_eq!(detail.options[0].option_id, 101);
        assert_eq!(detail.options[0].content, "Beach");
        assert_eq!(detail.options[0].votes, 2);
        assert!(detail.options[0].voted);
        assert_eq!(detail.options[0].voters, vec!["user-1", "2002"]);

        assert_eq!(detail.options[1].option_id, 102);
        assert_eq!(detail.options[1].content, "Mountain");
        assert_eq!(detail.options[1].votes, 0);
        assert!(detail.options[1].voters.is_empty());

        let null_options = json!({
            "error_code": 0,
            "data": {
                "poll_id": 5502,
                "question": "Null options test",
                "options": null
            }
        });
        let detail_null = parse_poll_detail_response(&null_options, "test").unwrap();
        assert_eq!(detail_null.poll_id, 5502);
        assert_eq!(detail_null.question, "Null options test");
        assert!(detail_null.options.is_empty());
    }

    #[test]
    fn parse_poll_action_response_returns_none_for_minimal_ack_without_options() {
        let minimal_ack = json!({
            "error_code": 0,
            "data": { "poll_id": 42 }
        });
        assert_eq!(
            parse_poll_action_response(&minimal_ack, "polls::vote_poll").unwrap(),
            None
        );

        let full_detail = json!({
            "error_code": 0,
            "data": {
                "poll_id": 42,
                "question": "Snacks?",
                "options": [{ "option_id": 1, "content": "Chips", "votes": 1, "voted": true }]
            }
        });
        let parsed = parse_poll_action_response(&full_detail, "polls::vote_poll")
            .unwrap()
            .expect("full detail");
        assert_eq!(parsed.poll_id, 42);
        assert_eq!(parsed.total_votes, 1);
    }

    #[test]
    fn can_view_voters_is_false_when_empty_anonymous_or_hidden_preview() {
        let mut poll = PollDetail {
            poll_id: 1,
            total_votes: 0,
            ..Default::default()
        };
        assert!(!poll.can_view_voters());

        poll.total_votes = 4;
        assert!(poll.can_view_voters());

        poll.is_anonymous = true;
        assert!(!poll.can_view_voters());

        poll.is_anonymous = false;
        poll.is_hide_vote_preview = true;
        assert!(!poll.can_view_voters());
    }

    #[test]
    fn parse_create_poll_response_handles_numeric_and_stringified_error_code_161() {
        for raw_code in [json!(161), json!("161")] {
            let resp = json!({
                "error_code": raw_code,
                "error_message": "Invalid group"
            });
            let err = parse_create_poll_response(&resp, "polls::create_poll").unwrap_err();
            let msg = err.to_string();
            assert!(msg.contains("161"));
            let typed = err
                .downcast_ref::<TypedCoreError>()
                .expect("must return TypedCoreError");
            assert_eq!(typed.code, CoreErrorCode::InvalidInput);
            assert_eq!(typed.reason, Some(CoreErrorReason::PollGroupInaccessible));
            assert_eq!(
                typed
                    .params
                    .as_ref()
                    .and_then(|p| p.get("code"))
                    .map(String::as_str),
                Some("161")
            );
        }
    }

    #[test]
    fn extract_poll_id_from_message_reads_nested_params() {
        let msg = json!({
            "msgType": "group.poll",
            "idTo": "group_4455",
            "params": "{\"pollId\": 8801, \"title\": \"Friday dinner?\"}"
        });
        assert_eq!(extract_poll_id_from_message(&msg), Some(8801));
    }

    #[test]
    fn extract_poll_realtime_updates_parses_group_poll_msg_and_control_events() {
        let data_node = json!({
            "groupMsgs": [
                {
                    "msgType": "group.poll",
                    "idTo": "group_4455",
                    "params": "{\"pollId\": 8801, \"title\": \"Friday dinner?\"}"
                }
            ],
            "controls": [
                {
                    "content": {
                        "act": "poll_vote",
                        "data": "{\"poll_id\": 8801, \"group_id\": \"4455\", \"question\": \"Friday dinner?\", \"options\": [{\"option_id\": 1, \"content\": \"Sushi\", \"votes\": 3, \"voted\": true}]}"
                    }
                },
                {
                    "content": {
                        "act": "poll_end",
                        "data": "{\"poll_id\": 8802, \"group_id\": \"4455\", \"is_closed\": true}"
                    }
                }
            ]
        });

        let updates = extract_poll_realtime_updates(&data_node);
        assert_eq!(updates.len(), 3);

        let vote = updates
            .iter()
            .find(|u| u.action == PollUpdateAction::Voted)
            .expect("vote update");
        assert_eq!(vote.poll_id, 8801);
        assert_eq!(vote.group_id, "4455");
        let detail = vote.detail.as_ref().expect("embedded detail");
        assert_eq!(detail.total_votes, 3);
        assert_eq!(detail.options[0].content, "Sushi");

        let ended = updates
            .iter()
            .find(|u| u.action == PollUpdateAction::Ended)
            .expect("ended update");
        assert_eq!(ended.poll_id, 8802);

        let created = updates
            .iter()
            .find(|u| u.action == PollUpdateAction::Created)
            .expect("created update");
        assert_eq!(created.poll_id, 8801);
        assert_eq!(created.group_id, "4455");
        assert_eq!(created.question.as_deref(), Some("Friday dinner?"));
    }
}
