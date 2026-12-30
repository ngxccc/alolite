use serde_json::json;

use super::archived::{
    extract_archived_chat_controls, parse_archived_chat_list_response,
    parse_archived_chat_update_response,
};
use super::pinned::{
    extract_pinned_controls, parse_pin_topic_item, parse_pinned_conversations_response,
};
use super::types::{
    ArchivedChatControlEvent, ArchivedThreadRef, DeleteConversationAnchor, PinnedControlEvent,
    PinnedThreadRef,
};
use crate::messaging::model::MessageKind;

#[test]
fn parse_pinned_conversations_response_normalizes_prefixes_skips_m1_and_handles_212() {
    let payload = json!({
        "error_code": 0,
        "data": {
            "version": 4,
            "conversations": ["m1", "M1", "u10001", "g20002", "GROUP_30003", "u10001", 40004]
        }
    });
    let refs = parse_pinned_conversations_response(&payload).unwrap();
    assert_eq!(
        refs,
        vec![
            PinnedThreadRef {
                thread_id: "10001".into(),
                is_group: false,
            },
            PinnedThreadRef {
                thread_id: "20002".into(),
                is_group: true,
            },
            PinnedThreadRef {
                thread_id: "30003".into(),
                is_group: true,
            },
            PinnedThreadRef {
                thread_id: "40004".into(),
                is_group: false,
            },
        ]
    );

    let empty_212 = json!({ "error_code": 212, "error_message": "empty" });
    assert!(parse_pinned_conversations_response(&empty_212)
        .unwrap()
        .is_empty());

    let err_112 = json!({ "error_code": 112, "error_message": "rate limit" });
    assert!(parse_pinned_conversations_response(&err_112).is_err());
}

#[test]
fn extract_pinned_controls_parses_pin_and_unpin_events() {
    let payload = json!({
        "controls": [
            {
                "content": {
                    "act_type": "pinned_convers",
                    "act": "update",
                    "data": "{\"pinIds\":[\"u1001\",\"g2002\",\"m1\"],\"action\":1,\"ts\":1731215400000}"
                }
            },
            {
                "content": {
                    "act_type": "pinned_convers",
                    "act": "update",
                    "data": {
                        "pinIds": ["u1001"],
                        "action": 2,
                        "ts": 1_731_215_401_000_i64
                    }
                }
            },
            {
                "content": {
                    "act_type": "pinned_convers",
                    "act": "update",
                    "data": {
                        "pinIds": ["u9999"],
                        "action": 3,
                        "ts": 1_731_215_402_000_i64
                    }
                }
            },
            {
                "content": {
                    "act_type": "pinned_convers",
                    "act": "update",
                    "data": {
                        "pinIds": ["u8888"]
                    }
                }
            }
        ]
    });
    let events = extract_pinned_controls(&payload);
    assert_eq!(
        events,
        vec![
            PinnedControlEvent {
                items: vec![
                    PinnedThreadRef {
                        thread_id: "1001".into(),
                        is_group: false,
                    },
                    PinnedThreadRef {
                        thread_id: "2002".into(),
                        is_group: true,
                    },
                ],
                pin: true,
                ts: 1_731_215_400_000,
            },
            PinnedControlEvent {
                items: vec![PinnedThreadRef {
                    thread_id: "1001".into(),
                    is_group: false,
                }],
                pin: false,
                ts: 1_731_215_401_000,
            },
        ]
    );
}

#[test]
fn delete_conversation_anchor_validates_fields_and_normalizes_self_owner() {
    let self_shorthand = DeleteConversationAnchor {
        owner_id: "0".into(),
        cli_msg_id: " 1796304718676 ".into(),
        global_msg_id: " 8558233949971 ".into(),
    };
    assert!(!self_shorthand.is_valid());

    let normalized = self_shorthand.normalized_with_self("100001");
    assert!(normalized.is_valid());
    assert_eq!(
        normalized.to_wire_json(),
        json!({
            "ownerId": "100001",
            "cliMsgId": "1796304718676",
            "globalMsgId": "8558233949971"
        })
    );

    let synthetic_cli = DeleteConversationAnchor {
        owner_id: "100001".into(),
        cli_msg_id: "local_123".into(),
        global_msg_id: "8558233949971".into(),
    };
    assert!(!synthetic_cli.is_valid());

    let synthetic_global = DeleteConversationAnchor {
        owner_id: "100001".into(),
        cli_msg_id: "1796304718676".into(),
        global_msg_id: "out_456".into(),
    };
    assert!(!synthetic_global.is_valid());

    let zero_global = DeleteConversationAnchor {
        owner_id: "100001".into(),
        cli_msg_id: "1796304718676".into(),
        global_msg_id: "0".into(),
    };
    assert!(!zero_global.is_valid());
}

#[test]
fn parse_archived_chat_list_and_update_responses_accept_need_sync_and_need_resync() {
    let list_resp = json!({
        "error_code": 0,
        "data": {
            "version": 12,
            "items": [
                { "id": "1001", "type": 0 },
                { "id": "g2002", "type": 1 },
                { "id": "2002", "type": 1 },
                { "id": "0", "type": 0 }
            ]
        }
    });
    let snap = parse_archived_chat_list_response(&list_resp).unwrap();
    assert_eq!(snap.version, 12);
    assert_eq!(
        snap.items,
        vec![
            ArchivedThreadRef {
                thread_id: "1001".into(),
                is_group: false,
            },
            ArchivedThreadRef {
                thread_id: "2002".into(),
                is_group: true,
            },
        ]
    );

    let update_sync = parse_archived_chat_update_response(&json!({
        "error_code": 0,
        "data": { "version": 13, "needSync": true }
    }));
    assert!(update_sync.is_ok());
    assert_eq!(update_sync.version, 13);
    assert!(update_sync.need_resync);

    let update_resync = parse_archived_chat_update_response(&json!({
        "error_code": 0,
        "data": { "version": 14, "needResync": true }
    }));
    assert!(update_resync.is_ok());
    assert_eq!(update_resync.version, 14);
    assert!(update_resync.need_resync);

    let update_clean = parse_archived_chat_update_response(&json!({
        "error_code": 0,
        "data": { "version": 15, "needResync": false }
    }));
    assert!(update_clean.is_ok());
    assert!(!update_clean.need_resync);
}

#[test]
fn extract_archived_chat_controls_parses_version_and_items() {
    let payload = json!({
        "controls": [
            {
                "content": {
                    "act_type": "archived_chat",
                    "act": "update",
                    "data": {
                        "version": 42,
                        "ts": 1_731_215_500_000_i64,
                        "items": [
                            { "id": "1001", "type": 0 },
                            { "id": "3003", "type": 1 }
                        ]
                    }
                }
            },
            {
                "content": {
                    "act_type": "archived_chat",
                    "act": "other",
                    "data": { "version": 99 }
                }
            }
        ]
    });
    let events = extract_archived_chat_controls(&payload);
    assert_eq!(
        events,
        vec![ArchivedChatControlEvent {
            version: 42,
            ts: 1_731_215_500_000,
            items: vec![
                ArchivedThreadRef {
                    thread_id: "1001".into(),
                    is_group: false,
                },
                ArchivedThreadRef {
                    thread_id: "3003".into(),
                    is_group: true,
                },
            ],
        }]
    );
}

#[test]
fn parse_pin_topic_item_extracts_global_and_client_msg_ids() {
    let raw = json!({
        "id": "topic-888",
        "type": 2,
        "createTime": 1_765_000_000_000i64,
        "params": "{\"client_msg_id\":\"1765000000123\",\"global_msg_id\":\"777888999\",\"senderUid\":\"1001\",\"senderName\":\"Ngọc\",\"msg_type\":1,\"title\":\"Pin me\"}"
    });
    let msg = parse_pin_topic_item(&raw).unwrap();
    assert_eq!(msg.id, "777888999");
    assert_eq!(msg.client_message_id, "1765000000123");
    assert_eq!(msg.sender_id.as_deref(), Some("1001"));
    assert_eq!(msg.sender, "Ngọc");
    assert_eq!(msg.text, "Pin me");
    assert_eq!(msg.wire_ref.original_type, Some(json!("board.message")));
    assert!(msg.is_pinned);

    let note = json!({
        "id": "note-1",
        "type": 0,
        "startTime": -1,
        "params": "{\"title\":\"Nội quy\"}"
    });
    let parsed_note = parse_pin_topic_item(&note).unwrap();
    assert_eq!(parsed_note.id, "note-1");
    assert_eq!(parsed_note.kind, MessageKind::System);
    assert_eq!(
        parsed_note.wire_ref.original_type,
        Some(json!("board.note"))
    );

    let poll = json!({
        "id": "4455",
        "type": 3,
        "params": "{\"title\":\"Ăn trưa?\",\"pollId\":4455}"
    });
    let parsed_poll = parse_pin_topic_item(&poll).unwrap();
    assert_eq!(parsed_poll.kind, MessageKind::Poll);
    assert_eq!(parsed_poll.poll_id, Some(4455));
    assert_eq!(
        parsed_poll.wire_ref.original_type,
        Some(json!("board.poll"))
    );
}
