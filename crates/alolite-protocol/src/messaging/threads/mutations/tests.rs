use serde_json::json;

use super::hidden::{
    delete_conversation, extract_hidden_chat_controls, parse_hidden_conversations_response,
    set_hidden_conversation,
};
use super::pinned::{get_pinned, update_pinned_conversation};
use super::types::{DeleteConversationAnchor, HiddenChatControlEvent, HiddenChatThreadRef};
use crate::session::Session;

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
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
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
        alolite_common::data_dir::AppPaths::new(dir.path()),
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

#[test]
fn parse_hidden_conversations_response_handles_nested_data_and_types() {
    let payload = json!({
        "error_code": 0,
        "data": {
            "pin": "81dc9bdb52d04dc20036dbd8313ed055",
            "threads": [
                { "thread_id": "10001", "is_group": 0 },
                { "thread_id": 20002, "is_group": 1 },
                { "thread_id": "group_30003", "is_group": true },
                { "thread_id": "0", "is_group": 0 }
            ]
        }
    });
    let snap = parse_hidden_conversations_response(&payload).unwrap();
    assert_eq!(
        snap.pin_hash.as_deref(),
        Some("81dc9bdb52d04dc20036dbd8313ed055")
    );
    assert_eq!(
        snap.threads,
        vec![
            HiddenChatThreadRef {
                thread_id: "10001".into(),
                is_group: false,
            },
            HiddenChatThreadRef {
                thread_id: "20002".into(),
                is_group: true,
            },
            HiddenChatThreadRef {
                thread_id: "30003".into(),
                is_group: true,
            },
        ]
    );

    let err_payload = json!({
        "error_code": 112,
        "error_message": "rate limit"
    });
    assert!(parse_hidden_conversations_response(&err_payload).is_err());
}

#[test]
fn extract_hidden_chat_controls_parses_add_remove_change_pin_and_reset() {
    let payload = json!({
        "controls": [
            {
                "content": {
                    "act_type": "mute",
                    "act": "set",
                    "data": "{}"
                }
            },
            {
                "content": {
                    "act_type": "hidden_chat",
                    "act": "add_remove",
                    "data": "{\"add_items\":[{\"thread_id\":\"1001\",\"is_group\":0},{\"thread_id\":\"2002\",\"is_group\":1}],\"del_items\":[{\"thread_id\":\"3003\",\"is_group\":0}]}"
                }
            },
            {
                "content": {
                    "act_type": "hidden_chat",
                    "act": "change_pin",
                    "data": { "pin": "d93591bdf7860e1e4ee2fca799911215" }
                }
            },
            {
                "content": {
                    "act_type": "hidden_chat",
                    "act": "reset",
                    "data": ""
                }
            }
        ]
    });
    let events = extract_hidden_chat_controls(&payload);
    assert_eq!(
        events,
        vec![
            HiddenChatControlEvent::AddRemove {
                add_items: vec![
                    HiddenChatThreadRef {
                        thread_id: "1001".into(),
                        is_group: false,
                    },
                    HiddenChatThreadRef {
                        thread_id: "2002".into(),
                        is_group: true,
                    },
                ],
                del_items: vec![HiddenChatThreadRef {
                    thread_id: "3003".into(),
                    is_group: false,
                }],
            },
            HiddenChatControlEvent::ChangePin {
                pin_hash: "d93591bdf7860e1e4ee2fca799911215".into(),
            },
            HiddenChatControlEvent::Reset,
        ]
    );
}
