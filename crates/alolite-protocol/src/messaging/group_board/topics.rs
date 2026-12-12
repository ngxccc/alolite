use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::messaging::model::MessageKind;
use crate::messaging::threads::ChatMessage;
use crate::registry::{friend_board as fb_cmd, group_board as gb_cmd};
use crate::session::Session;
use crate::wire::{obj, require_login, strip_group_prefix, unwrap_data};

use super::wire::{
    build_group_pin_message_payload, build_one_on_one_pin_message_payload,
    build_pin_message_params, build_save_topic_payload, ensure_board_ok_code,
    find_matching_pinned_topic_ref, parse_board_list_response, parse_group_reminders_response,
    parse_pin_list_entries, parse_reminder_responses, parse_topic_value,
};
use super::{
    BoardTopic, GroupBoardPage, ListGroupBoardRequest, PinnedTopicEntry, ReminderResponses,
    SaveGroupTopicRequest, GROUP_TOPIC_TYPE_MESSAGE, GROUP_TOPIC_TYPE_POLL,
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

    let reminder_req = ListGroupBoardRequest {
        group_id: clean_gid.to_string(),
        board_type: 1,
        page: 1,
        count: 50,
    };
    match list_group_reminders(s, &reminder_req).await {
        Ok(reminders) => {
            for rem in reminders {
                if let Some(existing) = topics.iter_mut().find(|t| t.topic_id == rem.topic_id) {
                    *existing = rem;
                } else {
                    topics.push(rem);
                }
            }
        }
        Err(err) => {
            alolite_common::logger::log_error(
                "protocol::group_board::list_reminders",
                &err.to_string(),
            );
        }
    }

    let (pinned_topics, board_version, _) = match fetch_group_pinned_topics(s, clean_gid, 0).await {
        Ok(res) => res,
        Err(err) => {
            alolite_common::logger::log_error("protocol::group_board::pin_list", &err.to_string());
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
            repeat_days: req.repeat_days.clone(),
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

pub async fn fetch_friend_pinned_topics(
    s: &Session,
    uid: &str,
    version: i64,
) -> Result<(Vec<PinnedTopicEntry>, i64, Vec<Value>)> {
    require_login(s)?;
    let clean_uid = strip_group_prefix(uid.trim()).trim_start_matches('u');
    if clean_uid.is_empty() {
        bail!("Invalid conversation ID");
    }
    let body = obj(&[
        ("conversationId", json!(clean_uid)),
        ("version", json!(version)),
    ]);
    let resp = s.api_get(fb_cmd::LIST, Some(&body)).await?;
    parse_pin_list_entries(&resp)
}

pub async fn unpin_group_topic_with_type(
    s: &Session,
    group_id: &str,
    topic_id: &str,
    topic_type: i32,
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
        (
            "topic",
            json!({
                "topicId": clean_tid,
                "topicType": topic_type,
            }),
        ),
        ("boardVersion", json!(board_version)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s.api_get(gb_cmd::UNPIN_V2, Some(&body)).await?;
    ensure_board_ok_code(&resp, "unpin_group_topic")
}

pub async fn unpin_group_topic(
    s: &Session,
    group_id: &str,
    topic_id: &str,
    board_version: i64,
) -> Result<()> {
    unpin_group_topic_with_type(s, group_id, topic_id, 0, board_version).await
}

pub async fn pin_chat_message(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    msg: &ChatMessage,
    self_uin: &str,
) -> Result<()> {
    require_login(s)?;
    let clean_id = strip_group_prefix(thread_id.trim()).trim_start_matches('u');
    if clean_id.is_empty() {
        bail!("Invalid conversation ID");
    }
    if is_group {
        if msg.kind == MessageKind::Poll {
            if let Some(poll_id) = msg.poll_id {
                return pin_group_topic(s, clean_id, &poll_id.to_string(), GROUP_TOPIC_TYPE_POLL)
                    .await;
            }
        }
        let params = build_pin_message_params(msg, self_uin)?;
        let payload = build_group_pin_message_payload(clean_id, &params, &s.imei);
        let resp = s.api_post(gb_cmd::TOPIC_CREATE_V2, Some(&payload)).await?;
        return ensure_board_ok_code(&resp, "pin_chat_message");
    }

    let topic_type = if msg.kind == MessageKind::Poll {
        GROUP_TOPIC_TYPE_POLL
    } else {
        GROUP_TOPIC_TYPE_MESSAGE
    };
    let params = build_pin_message_params(msg, self_uin)?;
    let (_, version, _) = fetch_friend_pinned_topics(s, clean_id, 0).await?;
    let payload = build_one_on_one_pin_message_payload(clean_id, &params, version, topic_type);
    let resp = s.api_get(fb_cmd::CREATE, Some(&payload)).await?;
    if ensure_board_ok_code(&resp, "pin_chat_message").is_ok() {
        return Ok(());
    }
    let (_, retry_version, _) = fetch_friend_pinned_topics(s, clean_id, 0).await?;
    if retry_version != version {
        let retry_payload =
            build_one_on_one_pin_message_payload(clean_id, &params, retry_version, topic_type);
        let retry_resp = s.api_get(fb_cmd::CREATE, Some(&retry_payload)).await?;
        return ensure_board_ok_code(&retry_resp, "pin_chat_message");
    }
    ensure_board_ok_code(&resp, "pin_chat_message")
}

pub async fn unpin_chat_message(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    msg: &ChatMessage,
) -> Result<()> {
    require_login(s)?;
    let clean_id = strip_group_prefix(thread_id.trim()).trim_start_matches('u');
    if clean_id.is_empty() {
        bail!("Invalid conversation ID");
    }
    let (entries, version, raw_items) = if is_group {
        fetch_group_pinned_topics(s, clean_id, 0).await?
    } else {
        fetch_friend_pinned_topics(s, clean_id, 0).await?
    };
    let Some((topic_id, topic_type)) = find_matching_pinned_topic_ref(&raw_items, &entries, msg)
    else {
        return Ok(());
    };
    if is_group {
        return unpin_group_topic_with_type(s, clean_id, &topic_id, topic_type, version).await;
    }
    let body = obj(&[
        ("conversationId", json!(clean_id)),
        (
            "topics",
            json!([{
                "topicId": topic_id,
                "topicType": topic_type,
            }]),
        ),
        ("version", json!(version)),
        ("lang", json!("vi")),
    ]);
    let resp = s.api_get(fb_cmd::MULTI_UNPIN, Some(&body)).await?;
    ensure_board_ok_code(&resp, "unpin_chat_message")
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

pub async fn respond_to_reminder(
    s: &Session,
    group_id: &str,
    event_id: &str,
    response_type: i32,
) -> Result<()> {
    require_login(s)?;
    let clean_gid = strip_group_prefix(group_id.trim());
    let clean_eid = event_id.trim();
    if clean_gid.is_empty() || clean_eid.is_empty() {
        bail!("Invalid group ID or reminder ID");
    }
    if response_type != 1 && response_type != 2 {
        bail!("Invalid reminder response type");
    }
    let body = obj(&[
        ("grid", json!(clean_gid)),
        ("type", json!(response_type)),
        ("eventId", json!(clean_eid)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s
        .api_post(gb_cmd::UPDATE_EVENT_RESPONSE, Some(&body))
        .await?;
    ensure_board_ok_code(&resp, "respond_to_reminder")
}
