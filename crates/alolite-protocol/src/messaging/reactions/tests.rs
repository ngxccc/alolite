use serde_json::json;

use super::icons::{reaction_code_and_type, simple_hash};
use super::ledger::apply_reaction_event;
use super::parse::{parse_reaction_events, parse_reactions};
use super::types::{ReactionEvent, ReactionSummary};

#[test]
fn heart_count_is_not_unique_user_count() {
    let r = parse_reactions(&json!({"reacts":{"reactions":{"other":{"5":2},"0":{"5":1,"3":1}}}}));
    assert_eq!(r[0].emoji, "❤️");
    assert_eq!(r[0].count, 3);
    assert_eq!(r[0].reactor_ids.len(), 2);
    assert_eq!(r[1].count, 1);
}

#[test]
fn snapshot_and_cache_defaults() {
    let r: ReactionSummary = serde_json::from_str("{}").unwrap();
    assert_eq!(r, ReactionSummary::default());
    let r =
        parse_reactions(&json!({"reactions":{"user":{"5":"2","3":"9k+","-1":1,"20":0,"2":-1}}}));
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].count, 9001);
    assert!(r[0].count_is_lower_bound);
    assert_eq!(
        serde_json::from_str::<Vec<ReactionSummary>>(&serde_json::to_string(&r).unwrap()).unwrap(),
        r
    );
}

#[test]
fn unknown_is_not_heart() {
    let r = parse_reactions(&json!({"reactions":{"user":{"999":2}}}));
    assert_eq!(r[0].r_type, Some(999));
    assert_ne!(r[0].emoji, "❤️");
}

#[test]
fn legacy_shapes() {
    assert_eq!(parse_reactions(&json!({"reactions":["❤️","👍"]})).len(), 2);
    assert_eq!(
        parse_reactions(&json!({"reacts":{"reactions":[{"rIcon":"/-heart","count":2}]}}))[0].count,
        2
    );
    assert!(parse_reactions(&json!({"reacts":null})).is_empty());
}

#[test]
fn event_ids_remain_lossless_and_multitarget() {
    let r = parse_reaction_events(
        &json!({"uidFrom":"other","idTo":"0","msgId":"18446744073709551614","ts":"100", "content":r#"{"rType":5,"rIcon":"/-heart","rMsg":[{"gMsgID":18446744073709551613,"cMsgID":100},{"gMsgID":"0","cMsgID":"101"}]}"#}),
    );
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].message_id, "18446744073709551613");
    assert_eq!(r[0].thread_id, "other");
    assert_eq!(r[1].client_message_id, "101");
    assert!(r[1].message_id.is_empty());
}

#[test]
fn removal_resets_all_types_for_sender_only() {
    let mut r = parse_reactions(&json!({"reactions":{"a":{"5":2,"3":1},"b":{"5":1}}}));
    apply_reaction_event(
        &mut r,
        &ReactionEvent {
            sender_id: "a".into(),
            r_type: -1,
            ..Default::default()
        },
    );
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].count, 1);
    assert_eq!(r[0].reactor_ids, vec!["b"]);
    apply_reaction_event(
        &mut r,
        &ReactionEvent {
            sender_id: "b".into(),
            r_type: 5,
            emoji: "❤️".into(),
            ..Default::default()
        },
    );
    assert_eq!(r[0].count, 2);
}

#[test]
fn polling_single_message_normalization() {
    let r = parse_reaction_events(
        &json!({"messages":[{"msgType":"chat.reaction","msgKey":"peer","uidFrom":"peer","cliMsgId":"12","content":{"params":"{\"rType\":5,\"rMsg\":[{\"gMsgID\":\"42\"}]}"}}]}),
    );
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].thread_id, "peer");
    assert_eq!(r[0].client_event_id, "12");
    let r = parse_reaction_events(
        &json!({"reactions":[{"uidFrom":"peer","idTo":"0","content":{"rType":5,"rMsg":[{"gMsgID":"42"}]}}]}),
    );
    assert_eq!(r.len(), 1);
}

#[test]
fn control_reaction_arrays_preserve_group_thread() {
    let r = parse_reaction_events(
        &json!({"reacts":[{"uidFrom":"peer","idTo":"0","content":{"rType":5,"rMsg":[{"gMsgID":"1"}]}}],"reactGroups":[{"uidFrom":"peer","idTo":"99","content":{"rType":3,"rMsg":[{"gMsgID":"2"}]}}]}),
    );
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].thread_id, "peer");
    assert_eq!(r[1].thread_id, "g99");
}

#[test]
fn control_reaction_arrays_resolve_one_to_one_peer_when_id_to_is_self_uin() {
    let r = parse_reaction_events(&json!({
        "reacts": [
            {"uidFrom": "peer_42", "idTo": "my_uin_999", "msgId": "7001", "content": r#"{"rType":5,"rIcon":"/-heart","rMsg":[{"gMsgID":"100","cMsgID":"101"}]}"#},
            {"uidFrom": "0", "idTo": "peer_42", "msgId": "7002", "content": r#"{"rType":3,"rIcon":"/-strong","rMsg":[{"gMsgID":"100","cMsgID":"101"}]}"#}
        ]
    }));
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].thread_id, "peer_42");
    assert_eq!(r[0].sender_id, "peer_42");
    assert_eq!(r[1].thread_id, "peer_42");
    assert_eq!(r[1].sender_id, "0");
}

#[test]
fn malformed_events_do_not_create_reactions() {
    for v in [
        json!({"content":"bad"}),
        json!({"uidFrom":"a","content":{"rType":5,"rMsg":[{}]}}),
        json!({"uidFrom":"a","idTo":"b","content":{"rType":-2,"rMsg":[{"gMsgID":"1"}]}}),
    ] {
        assert!(parse_reaction_events(&v).is_empty());
    }
}

#[test]
fn simple_hash_matches_zalo_reaction_spec() {
    assert_eq!(simple_hash("👏"), 1772466);
    assert_eq!(simple_hash("🎉"), 1773261);
    assert_eq!(simple_hash("🔥"), 1772680);
    assert_eq!(simple_hash("👍"), 1772464);
    assert_eq!(simple_hash("hello"), 99162322);
    assert_eq!(simple_hash("xin chào Việt Nam"), 1766506019);
    assert_eq!(simple_hash("❤️"), 377643);
}

#[test]
fn reaction_code_and_type_maps_canonical_and_custom() {
    assert_eq!(
        reaction_code_and_type("👍"),
        (std::borrow::Cow::Borrowed("/-strong"), 3)
    );
    assert_eq!(
        reaction_code_and_type("❤️"),
        (std::borrow::Cow::Borrowed("/-heart"), 5)
    );
    assert_eq!(
        reaction_code_and_type("👏"),
        (std::borrow::Cow::Borrowed(":handclap"), 46)
    );
    assert_eq!(
        reaction_code_and_type(":handclap"),
        (std::borrow::Cow::Borrowed(":handclap"), 46)
    );
    assert_eq!(
        reaction_code_and_type("🎉"),
        (std::borrow::Cow::Borrowed("🎉"), 101)
    );
    let fire_hash = simple_hash("🔥");
    assert_eq!(
        reaction_code_and_type("🔥"),
        (std::borrow::Cow::Owned("🔥".into()), fire_hash)
    );
}

#[test]
fn custom_and_extended_ricon_preserved_in_reaction_events() {
    let r = parse_reaction_events(&json!({
        "uidFrom": "peer",
        "idTo": "0",
        "content": {
            "rType": 1772680,
            "rIcon": "🔥",
            "rMsg": [{"gMsgID": "42", "cMsgID": 100}]
        }
    }));
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].emoji, "🔥");
    assert_eq!(r[0].r_type, 1772680);

    let r_clap = parse_reaction_events(&json!({
        "uidFrom": "peer",
        "idTo": "0",
        "content": {
            "rType": 46,
            "rIcon": ":handclap",
            "rMsg": [{"gMsgID": "42", "cMsgID": 100}]
        }
    }));
    assert_eq!(r_clap.len(), 1);
    assert_eq!(r_clap[0].emoji, "👏");
    assert_eq!(r_clap[0].r_type, 46);
}
