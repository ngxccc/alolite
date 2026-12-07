use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::protocol::registry::group_board as gb_cmd;
use crate::protocol::session::Session;
use crate::protocol::wire::{obj, require_login, strip_group_prefix, unwrap_data};

use super::wire::{
    build_save_topic_payload, ensure_board_ok_code, parse_board_list_response,
    parse_group_reminders_response, parse_pin_list_entries, parse_reminder_responses,
    parse_topic_value,
};
use super::{
    BoardTopic, GroupBoardPage, ListGroupBoardRequest, PinnedTopicEntry, ReminderResponses,
    SaveGroupTopicRequest,
};

pub fn parse_group_pinned_topics_response(
    resp: &Value,
) -> Result<(Vec<PinnedTopicEntry>, i64, Vec<Value>)> {
    parse_pin_list_entries(resp)
}

pub async fn fetch_group_pinned_topics(
    s: &Session,
    group_id: &str,
    board_version: i64,
) -> Result<(Vec<PinnedTopicEntry>, i64, Vec<Value>)> {
    require_login(s)?;
    let clean_gid = strip_group_prefix(group_id.trim());
    if clean_gid.is_empty() {
        bail!("Invalid group ID");
    }
    let body = obj(&[
        ("groupId", json!(clean_gid)),
        ("boardVersion", json!(board_version)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s.api_get(gb_cmd::PIN_LIST, Some(&body)).await?;
    parse_group_pinned_topics_response(&resp)
}

pub async fn list_group_board(s: &Session, req: &ListGroupBoardRequest) -> Result<GroupBoardPage> {
    require_login(s)?;
    req.validate()?;
    let clean_gid = strip_group_prefix(req.group_id.trim());
    let body = obj(&[
        ("group_id", json!(clean_gid)),
        ("board_type", json!(req.board_type)),
        ("page", json!(req.page)),
        ("count", json!(req.count)),
        ("last_id", json!(0)),
        ("last_type", json!(0)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s.api_get(gb_cmd::LIST, Some(&body)).await?;
    let (mut topics, total_count) = parse_board_list_response(&resp, clean_gid)?;

    let (pinned_topics, board_version, _) = match fetch_group_pinned_topics(s, clean_gid, 0).await {
        Ok(res) => res,
        Err(err) => {
            crate::logger::log_error("protocol::group_board::pin_list", &err.to_string());
            (Vec::new(), 0, Vec::new())
        }
    };

    for topic in &mut topics {
        if pinned_topics.iter().any(|p| p.topic_id == topic.topic_id) {
            topic.is_pinned = true;
        }
    }

    Ok(GroupBoardPage {
        topics,
        pinned_topics,
        board_version,
        total_count,
    })
}

pub async fn list_group_reminders(
    s: &Session,
    req: &ListGroupBoardRequest,
) -> Result<Vec<BoardTopic>> {
    require_login(s)?;
    req.validate()?;
    let clean_gid = strip_group_prefix(req.group_id.trim());
    let object_data = json!({
        "group_id": clean_gid,
        "board_type": 1,
        "page": req.page,
        "count": req.count,
        "last_id": 0,
        "last_type": 0,
    })
    .to_string();
    let body = obj(&[("objectData", json!(object_data)), ("imei", json!(s.imei))]);
    let resp = s.api_get(gb_cmd::LIST_REMINDER, Some(&body)).await?;
    parse_group_reminders_response(&resp, clean_gid)
}

pub async fn save_group_topic(s: &Session, req: &SaveGroupTopicRequest) -> Result<BoardTopic> {
    require_login(s)?;
    req.validate()?;
    let payload = build_save_topic_payload(req, &s.imei);
    let spec = if req.topic_id.is_some() {
        gb_cmd::TOPIC_UPDATE_V2
    } else {
        gb_cmd::TOPIC_CREATE_V2
    };
    let resp = s.api_post(spec, Some(&payload)).await?;
    ensure_board_ok_code(&resp, "save_group_topic")?;
    let data = unwrap_data(&resp);
    let clean_gid = strip_group_prefix(req.group_id.trim());
    Ok(
        parse_topic_value(data, clean_gid, None).unwrap_or_else(|| BoardTopic {
            topic_id: req.topic_id.clone().unwrap_or_default(),
            group_id: clean_gid.to_string(),
            kind: req.kind,
            title: req.title.trim().to_string(),
            is_pinned: req.pin_to_board,
            only_me: req.only_me,
            repeat: req.repeat,
            ..Default::default()
        }),
    )
}

pub async fn remove_group_topic(s: &Session, group_id: &str, topic_id: &str) -> Result<()> {
    require_login(s)?;
    let clean_gid = strip_group_prefix(group_id.trim());
    let clean_tid = topic_id.trim();
    if clean_gid.is_empty() || clean_tid.is_empty() {
        bail!("Invalid group ID or board topic ID");
    }
    let body = obj(&[
        ("grid", json!(clean_gid)),
        ("topicId", json!(clean_tid)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s.api_post(gb_cmd::TOPIC_REMOVE, Some(&body)).await?;
    ensure_board_ok_code(&resp, "remove_group_topic")
}

pub async fn pin_group_topic(
    s: &Session,
    group_id: &str,
    topic_id: &str,
    topic_type: i32,
) -> Result<()> {
    require_login(s)?;
    let clean_gid = strip_group_prefix(group_id.trim());
    let clean_tid = topic_id.trim();
    if clean_gid.is_empty() || clean_tid.is_empty() {
        bail!("Invalid group ID or pinned topic ID");
    }
    let body = obj(&[
        ("grid", json!(clean_gid)),
        ("topicId", json!(clean_tid)),
        ("type", json!(topic_type)),
    ]);
    let resp = s.api_get(gb_cmd::PIN_V2, Some(&body)).await?;
    ensure_board_ok_code(&resp, "pin_group_topic")
}

pub async fn unpin_group_topic(
    s: &Session,
    group_id: &str,
    topic_id: &str,
    board_version: i64,
) -> Result<()> {
    require_login(s)?;
    let clean_gid = strip_group_prefix(group_id.trim());
    let clean_tid = topic_id.trim();
    if clean_gid.is_empty() || clean_tid.is_empty() {
        bail!("Invalid group ID or pinned topic ID");
    }
    let body = obj(&[
        ("grid", json!(clean_gid)),
        ("topic", json!(clean_tid)),
        ("boardVersion", json!(board_version)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s.api_get(gb_cmd::UNPIN_V2, Some(&body)).await?;
    ensure_board_ok_code(&resp, "unpin_group_topic")
}

pub async fn multi_unpin_group_topics(
    s: &Session,
    group_id: &str,
    topic_ids: &[String],
    board_version: i64,
) -> Result<()> {
    require_login(s)?;
    let clean_gid = strip_group_prefix(group_id.trim());
    if clean_gid.is_empty() || topic_ids.is_empty() {
        bail!("Invalid unpin topic list");
    }
    let body = obj(&[
        ("grid", json!(clean_gid)),
        ("topics", json!(topic_ids)),
        ("boardVersion", json!(board_version)),
    ]);
    let resp = s.api_get(gb_cmd::MULTI_UNPIN, Some(&body)).await?;
    ensure_board_ok_code(&resp, "multi_unpin_group_topics")
}

pub async fn reorder_group_pinned_topics(
    s: &Session,
    group_id: &str,
    topic_ids: &[String],
    board_version: i64,
) -> Result<()> {
    require_login(s)?;
    let clean_gid = strip_group_prefix(group_id.trim());
    if clean_gid.is_empty() || topic_ids.is_empty() {
        bail!("Invalid pin reorder list");
    }
    let body = obj(&[
        ("groupId", json!(clean_gid)),
        ("topics", json!(topic_ids)),
        ("boardVersion", json!(board_version)),
    ]);
    let resp = s.api_post(gb_cmd::PIN_UPDATE, Some(&body)).await?;
    ensure_board_ok_code(&resp, "reorder_group_pins")
}

pub async fn get_group_reminder(s: &Session, group_id: &str, event_id: &str) -> Result<BoardTopic> {
    require_login(s)?;
    let clean_eid = event_id.trim();
    if clean_eid.is_empty() {
        bail!("Invalid reminder ID");
    }
    let body = obj(&[("eventId", json!(clean_eid)), ("imei", json!(s.imei))]);
    let resp = s.api_get(gb_cmd::GET_REMINDER, Some(&body)).await?;
    ensure_board_ok_code(&resp, "get_group_reminder")?;
    let data = unwrap_data(&resp);
    parse_topic_value(data, group_id, Some(1))
        .ok_or_else(|| anyhow::anyhow!("Failed to parse reminder data"))
}

pub async fn list_reminder_responses(s: &Session, event_id: &str) -> Result<ReminderResponses> {
    require_login(s)?;
    let clean_eid = event_id.trim();
    if clean_eid.is_empty() {
        bail!("Invalid reminder ID");
    }
    let body = obj(&[("eventId", json!(clean_eid))]);
    let resp = s.api_get(gb_cmd::LIST_RESPONSE_EVENT, Some(&body)).await?;
    parse_reminder_responses(&resp, clean_eid)
}
