use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::message_time;
use crate::protocol::messaging::threads::ChatMessage;
use crate::protocol::registry;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    field_str, next_client_message_id, obj, require_login, strip_group_prefix, unwrap_data,
    ActionAck, WireData,
};

/// Accepts either a wrapped `conversations` array or a bare array root.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedConversationsWireData {
    #[serde(rename = "conversations")]
    pub conversations: Option<Vec<Value>>,
}

impl PinnedConversationsWireData {
    pub fn entries(&self, root: &Value) -> Vec<Value> {
        self.conversations
            .clone()
            .or_else(|| root.as_array().cloned())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedConversationWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "threadId")]
    pub thread_id_camel: Option<Value>,
    #[serde(rename = "thread_id")]
    pub thread_id_snake: Option<Value>,
}

impl PinnedConversationWireData {
    pub fn thread_id(&self) -> Option<String> {
        crate::protocol::wire::field_str(self.id.as_ref())
            .or_else(|| crate::protocol::wire::field_str(self.thread_id_camel.as_ref()))
            .or_else(|| crate::protocol::wire::field_str(self.thread_id_snake.as_ref()))
    }
}

pub async fn get_pinned(s: &Session) -> Result<Vec<String>> {
    require_login(s)?;
    let resp = s.api_get(registry::conv::PIN_LIST, None).await?;
    let data = unwrap_data(&resp);
    let wire = PinnedConversationsWireData::from_value(data);
    Ok(wire
        .entries(data)
        .into_iter()
        .filter_map(|item| {
            item.as_str()
                .map(str::to_string)
                .or_else(|| PinnedConversationWireData::from_value(&item).thread_id())
        })
        .collect())
}

fn parse_pin_topic_item(item: &Value) -> Option<ChatMessage> {
    let params_val = match item.get("params") {
        Some(Value::String(raw)) => serde_json::from_str::<Value>(raw).unwrap_or(Value::Null),
        Some(v) if v.is_object() => v.clone(),
        _ => Value::Null,
    };
    let lookup = |keys: &[&str]| -> Option<String> {
        for k in keys {
            if let Some(s) = field_str(params_val.get(*k)).or_else(|| field_str(item.get(*k))) {
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    };

    let id = lookup(&["globalMsgId", "msgId", "msg_id", "id"]).unwrap_or_default();
    let client_message_id =
        lookup(&["cliMsgId", "client_msg_id", "clientMsgId"]).unwrap_or_default();
    let text = lookup(&["title", "content", "msg", "message", "description"])
        .unwrap_or_else(|| "[Tin nhắn ghim]".to_string());
    let sender = lookup(&["sender_name", "senderName", "dName", "creatorName"])
        .unwrap_or_else(|| "Tin nhắn ghim".to_string());
    let sender_id = lookup(&["sender_uid", "senderId", "creatorId", "fromUid"]);
    let ts = params_val
        .get("ts")
        .or_else(|| params_val.get("time"))
        .or_else(|| item.get("createTime"))
        .or_else(|| item.get("ts"))
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .unwrap_or(0);
    let time = if ts > 0 {
        message_time(ts)
    } else {
        String::new()
    };

    if id.is_empty() && text == "[Tin nhắn ghim]" {
        return None;
    }

    Some(ChatMessage {
        id,
        client_message_id,
        sender,
        sender_id,
        text,
        time,
        ts,
        is_pinned: true,
        link_thumb: lookup(&["thumb"]),
        link_url: lookup(&["href"]),
        ..Default::default()
    })
}

pub async fn fetch_pinned_topics(
    s: &Session,
    thread_id: &str,
    is_group: bool,
) -> Result<Vec<ChatMessage>> {
    require_login(s)?;
    let (cmd_id, body) = if is_group {
        let clean_gid = strip_group_prefix(thread_id);
        (
            12001,
            obj(&[
                ("groupId", json!(clean_gid)),
                ("boardVersion", json!(0)),
                ("imei", json!(s.imei)),
            ]),
        )
    } else {
        (
            12065,
            obj(&[("conversationId", json!(thread_id)), ("version", json!(0))]),
        )
    };
    let resp = s.api_get_id(cmd_id, Some(&body)).await?;
    let data = unwrap_data(&resp);
    let arr = data
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| data.get("topics").and_then(Value::as_array))
        .or_else(|| data.get("data").and_then(Value::as_array))
        .or_else(|| data.as_array())
        .cloned()
        .unwrap_or_default();

    Ok(arr.iter().filter_map(parse_pin_topic_item).collect())
}

pub async fn update_pinned_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    pin: bool,
) -> Result<ActionAck> {
    require_login(s)?;
    let clean = strip_group_prefix(thread_id).trim_start_matches('u').trim();
    let prefixed = if is_group {
        format!("g{clean}")
    } else {
        format!("u{clean}")
    };
    let body = json!({
        "actionType": if pin { 1 } else { 2 },
        "conversations": [prefixed],
        "tab": 0
    });
    let dec = s
        .api_post(registry::conv::PIN_UPDATE_V2, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn set_hidden_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    hide: bool,
) -> Result<ActionAck> {
    require_login(s)?;
    let clean = strip_group_prefix(thread_id).trim();
    let entry = json!([{
        "thread_id": clean,
        "is_group": if is_group { 1 } else { 0 }
    }]);
    let (add_str, del_str) = if hide {
        (entry.to_string(), "[]".to_string())
    } else {
        ("[]".to_string(), entry.to_string())
    };
    let body = json!({
        "del_threads": del_str,
        "add_threads": add_str,
        "imei": s.imei
    });
    let dec = s
        .api_post(registry::conv::HIDDEN_ADD_REMOVE, Some(&body))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteConversationAnchor {
    pub owner_id: String,
    pub cli_msg_id: String,
    pub global_msg_id: String,
}

impl DeleteConversationAnchor {
    pub fn is_valid(&self) -> bool {
        !self.owner_id.trim().is_empty()
            && !self.cli_msg_id.trim().is_empty()
            && !self.global_msg_id.trim().is_empty()
    }
}

pub async fn update_hidden_pin(s: &Session, pin: &str) -> Result<ActionAck> {
    require_login(s)?;
    let params = json!({
        "new_pin": pin,
        "imei": s.imei,
    });
    let dec = s
        .api_get(registry::conv::HIDDEN_UPDATE_PIN, Some(&params))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn reset_hidden_pin(s: &Session) -> Result<ActionAck> {
    require_login(s)?;
    let params = json!({
        "imei": s.imei,
    });
    let dec = s
        .api_get(registry::conv::HIDDEN_RESET_PIN, Some(&params))
        .await?;
    Ok(ActionAck::from_wire(&dec))
}

pub async fn get_hidden_conversations(s: &Session) -> Result<(Option<String>, Vec<String>)> {
    require_login(s)?;
    let params = json!({
        "imei": s.imei,
    });
    let dec = s
        .api_get(registry::conv::HIDDEN_GET_ALL, Some(&params))
        .await?;
    let data = dec.get("data").unwrap_or(&dec);
    let pin = data
        .get("pin")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let threads = data
        .get("threads")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("thread_id")
                        .or_else(|| item.get("id"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .or_else(|| item.as_str().map(str::to_string))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((pin, threads))
}

pub async fn delete_conversation(
    s: &Session,
    thread_id: &str,
    is_group: bool,
    anchor: &DeleteConversationAnchor,
) -> Result<ActionAck> {
    require_login(s)?;
    if !anchor.is_valid() {
        anyhow::bail!("Xóa hội thoại yêu cầu ownerId, cliMsgId và globalMsgId hợp lệ");
    }
    let clean = strip_group_prefix(thread_id).trim();
    let req_cli_msg_id = next_client_message_id().to_string();
    let conver = json!({
        "ownerId": anchor.owner_id.trim(),
        "cliMsgId": anchor.cli_msg_id.trim(),
        "globalMsgId": anchor.global_msg_id.trim()
    });
    crate::logger::log_tag(
        "threads",
        crate::logger::LogLevel::Debug,
        &format!(
            "delete_conversation target={clean} is_group={is_group} req_cli={req_cli_msg_id} conver={conver}"
        ),
    );
    if is_group {
        let body = json!({
            "grid": clean,
            "cliMsgId": req_cli_msg_id,
            "conver": conver,
            "onlyMe": 1,
            "imei": s.imei
        });
        let dec = s
            .api_post(registry::group::DELETE_CONVER, Some(&body))
            .await?;
        Ok(ActionAck::from_wire(&dec))
    } else {
        let body = json!({
            "toid": clean,
            "cliMsgId": req_cli_msg_id,
            "conver": conver,
            "onlyMe": 1,
            "imei": s.imei
        });
        let dec = s
            .api_post(registry::message::DELETE_CONVER, Some(&body))
            .await?;
        Ok(ActionAck::from_wire(&dec))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn thread_mutations_fail_over_on_404_and_decrypt() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let spawn = |responses: Vec<(u16, String)>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let h = std::thread::spawn(move || {
                let mut paths = Vec::new();
                for (status, body) in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut raw = Vec::new();
                    while !raw.ends_with(b"\r\n\r\n") {
                        let mut b = [0u8];
                        stream.read_exact(&mut b).unwrap();
                        raw.push(b[0]);
                    }
                    let head = String::from_utf8(raw).unwrap();
                    let target = head
                        .lines()
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .to_string();
                    let clen: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    if clen > 0 {
                        let mut buf = vec![0u8; clen];
                        stream.read_exact(&mut buf).unwrap();
                    }
                    paths.push(target);
                    let reason = if status == 404 { "Not Found" } else { "OK" };
                    write!(
                        stream,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
                paths
            });
            (host, h)
        };

        let key = b"1234567890123456".to_vec();
        let pinned_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(
                &key,
                r#"{"error_code":0,"data":{"conversations":["u1"]}}"#
            ).unwrap()
        })
        .to_string();
        let ack_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{}}"#).unwrap()
        })
        .to_string();

        let (bad_conv, bad_ch) = spawn(vec![(404, "missing".into())]);
        let (good_conv, good_ch) = spawn(vec![
            (200, pinned_enc),
            (200, ack_enc.clone()),
            (200, ack_enc.clone()),
        ]);
        let (bad_chat, bad_chat_h) = spawn(vec![(404, "missing".into())]);
        let (good_chat, good_chat_h) = spawn(vec![(200, ack_enc)]);

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.convers_api = bad_conv.clone();
        s.domains.conversation = bad_conv;
        s.domains
            .service_map_candidates
            .insert("conversation".into(), vec![good_conv]);
        s.domains.chat = bad_chat;
        s.domains
            .service_map_candidates
            .insert("chat".into(), vec![good_chat]);

        assert_eq!(get_pinned(&s).await.unwrap(), vec!["u1".to_string()]);
        assert!(update_pinned_conversation(&s, "u1", false, true)
            .await
            .unwrap()
            .is_ok());
        assert!(set_hidden_conversation(&s, "u1", false, true)
            .await
            .unwrap()
            .is_ok());
        let anchor = DeleteConversationAnchor {
            owner_id: "u1".into(),
            cli_msg_id: "1".into(),
            global_msg_id: "9001".into(),
        };
        assert!(delete_conversation(&s, "u1", false, &anchor)
            .await
            .unwrap()
            .is_ok());

        let _ = bad_ch.join().unwrap();
        let _ = bad_chat_h.join().unwrap();
        assert_eq!(good_ch.join().unwrap().len(), 3);
        assert_eq!(good_chat_h.join().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn delete_conversation_rejects_empty_anchor() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(dir.path()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        let empty = DeleteConversationAnchor::default();
        let err = delete_conversation(&s, "u1", false, &empty)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("ownerId"));
    }
}
