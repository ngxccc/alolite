use base64::{engine::general_purpose::STANDARD as B64, Engine};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::Mutex as StdMutex;

use super::super::codec::{decode_frame, encode_frame, encrypt_gcm_test_blob};
use super::queue::WsQueueState;
use super::wire::{encode_pull_frame, AuthDataWireData};
use super::{WsConfig, WsProtocolEngine};
use crate::messaging::polling::QueueCursor;
use crate::registry::ws;
use crate::wire::WireData;

fn make_encrypted_frame(
    cmd: u16,
    sub_cmd: u8,
    key: &[u8],
    encrypt: u8,
    inner_json: &Value,
    include_key_in_envelope: bool,
) -> Vec<u8> {
    let plain = serde_json::to_vec(inner_json).unwrap();
    let bytes = if encrypt == 2 {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&plain).unwrap();
        gz.finish().unwrap()
    } else {
        plain
    };
    let cipher_b64 = encrypt_gcm_test_blob(key, [0x01; 16], [0x02; 16], &bytes);
    let mut env = json!({
        "encrypt": encrypt,
        "error_code": 0,
        "data": cipher_b64,
    });
    if include_key_in_envelope {
        env["key"] = Value::String(B64.encode(key));
    }
    encode_frame(cmd, sub_cmd, 1, Some(&env))
}

#[test]
fn auth_queues_follow_server_lists_and_force_voip_flag_when_configured() {
    let auth = AuthDataWireData::from_value(&json!({
        "ctrl_qCmds": [
            { "cmd": 610, "subCmd": 1 },
            { "cmd": 610, "subCmd": 1 },
            { "cmd": 603, "subCmd": 1 }
        ],
        "qCmds": [{ "cmd": 511, "subCmd": 1 }]
    }));
    assert_eq!(auth.queues(false), vec![(610, 1), (603, 1), (511, 1)]);
    assert_eq!(
        auth.queues(true),
        vec![(610, 1), (603, 1), (511, 1), (ws::CTRL_PULL_VOIP, 0)]
    );

    let empty = AuthDataWireData::from_value(&json!({}));
    assert!(empty.queues(false).is_empty());
    assert_eq!(empty.queues(true), vec![(ws::CTRL_PULL_VOIP, 0)]);
}

#[test]
fn ws_queue_state_tracks_monotonic_cursors_and_caps_ids() {
    let mut st = WsQueueState::default();
    assert_eq!(st.cursor_for(510, 1), (json!(1), json!([])));

    let pull_510 = json!({
        "error_code": 0,
        "data": {
            "lastActionId": "8399086511016",
            "queueStatus": {
                "510_1": {
                    "lastId": "8399086511016",
                    "ids": ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"]
                }
            }
        }
    });
    assert!(st.update_from_payload(510, 1, &pull_510));
    assert!(!st.update_from_payload(510, 1, &pull_510));
    let (lid, pids) = st.cursor_for(510, 1);
    assert_eq!(lid, json!("8399086511016"));
    assert_eq!(
        pids,
        json!(["3", "4", "5", "6", "7", "8", "9", "10", "11", "12"])
    );

    let sentinel = json!({
        "error_code": 0,
        "data": {
            "lastActionId": "1",
            "queueStatus": { "510_1": { "lastId": "1", "ids": [] } }
        }
    });
    assert!(!st.update_from_payload(510, 1, &sentinel));
    assert_eq!(st.cursor_for(510, 1).0, json!("8399086511016"));

    let push_501 = json!({
        "error_code": 0,
        "data": {
            "lastActionId": "9999999999999",
            "queueStatus": {
                "510_0": { "lastId": "8399086511999", "ids": ["8399086511999"] },
                "510_1": { "lastId": "8399086511999", "ids": ["8399086511999"] }
            }
        }
    });
    assert!(st.update_from_payload(501, 0, &push_501));
    assert_eq!(st.cursor_for(510, 1).0, json!("8399086511999"));
    assert!(!st.queues.contains_key("501_0"));

    let frame = encode_pull_frame(
        510,
        1,
        true,
        "req_0",
        json!("8399086511999"),
        json!(["8399086511999"]),
    );
    let (_, cmd, sub, decoded) = decode_frame(&frame).unwrap();
    assert_eq!((cmd, sub), (510, 1));
    assert_eq!(decoded["first"], json!(true));
    assert_eq!(decoded["lastId"], json!("8399086511999"));
    assert_eq!(decoded["preIds"], json!(["8399086511999"]));
}

#[test]
fn authen_installs_cipher_key_and_fans_out_pull_frames_when_ok() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());
    {
        let mut st = store.lock().unwrap();
        st.queues.insert(
            "510_1".into(),
            QueueCursor {
                last_id: "9001".into(),
                ids: vec!["9000".into(), "9001".into()],
            },
        );
    }

    let key = [0x5Au8; 32];
    let auth_body = json!({
        "error_code": 0,
        "data": {
            "ctrl_qCmds": [{ "cmd": 603, "subCmd": 1 }],
            "qCmds": [{ "cmd": 510, "subCmd": 1 }]
        }
    });
    let raw = make_encrypted_frame(ws::AUTHEN, 1, &key, 2, &auth_body, true);
    let outcome = engine.on_binary_frame(&raw, &store).unwrap();

    assert!(engine.is_authed());
    assert!(outcome.emit_before_sends);
    assert_eq!(outcome.event.as_ref().unwrap().cmd, ws::AUTHEN);
    assert_eq!(outcome.sends.len(), 2);
    assert!(outcome.sends.iter().all(|s| s.fatal_on_error));

    let (_, c0, s0, b0) = decode_frame(&outcome.sends[0].frame).unwrap();
    assert_eq!((c0, s0), (603, 1));
    assert_eq!(b0["reqId"], json!("req_0"));
    assert_eq!(b0["first"], json!(true));
    assert_eq!(b0["lastId"], json!(1));

    let (_, c1, s1, b1) = decode_frame(&outcome.sends[1].frame).unwrap();
    assert_eq!((c1, s1), (510, 1));
    assert_eq!(b1["reqId"], json!("req_1"));
    assert_eq!(b1["first"], json!(true));
    assert_eq!(b1["lastId"], json!("9001"));
    assert_eq!(b1["preIds"], json!(["9000", "9001"]));

    let dbg_str = format!("{engine:?}");
    assert!(dbg_str.contains("<redacted>"));
    assert!(!dbg_str.contains("90, 90, 90"));
}

#[test]
fn authen_fails_closed_without_leaking_body_when_error_or_missing_code() {
    let store = StdMutex::new(WsQueueState::default());

    for body in [
        json!({ "error_code": 600, "error_message": "expired", "secret_token": "DO_NOT_LEAK" }),
        json!({ "secret_token": "DO_NOT_LEAK" }),
    ] {
        let mut engine = WsProtocolEngine::new(WsConfig::default());
        let env = json!({ "encrypt": 0, "data": body.to_string() });
        let raw = encode_frame(ws::AUTHEN, 1, 1, Some(&env));
        let err = engine
            .on_binary_frame(&raw, &store)
            .unwrap_err()
            .to_string();
        assert!(!engine.is_authed());
        assert!(!err.contains("DO_NOT_LEAK"), "leaked raw auth body: {err}");
    }
}

#[test]
fn ping_and_outbound_frames_are_suppressed_before_authen() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());

    assert!(engine.on_ping_tick(12345).is_none());
    assert!(engine.on_outbound_frame(vec![1, 2, 3, 4]).is_none());

    let auth_env = json!({
        "encrypt": 0,
        "data": json!({ "error_code": 0, "data": {} }).to_string()
    });
    let raw = encode_frame(ws::AUTHEN, 1, 1, Some(&auth_env));
    engine.on_binary_frame(&raw, &store).unwrap();

    let ping = engine.on_ping_tick(12345).expect("ping after auth");
    let (_, cmd, sub, body) = decode_frame(&ping).unwrap();
    assert_eq!((cmd, sub), (ws::PING, ws::SUB_KEEP_CONNECTION));
    assert_eq!(body["eventId"], json!(12345));
    assert_eq!(
        engine.on_outbound_frame(vec![1, 2, 3, 4]),
        Some(vec![1, 2, 3, 4])
    );
}

#[test]
fn has_msg_emits_nonfatal_get_msg_followup_before_event() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());

    let frame = encode_frame(
        ws::HAS_MSG,
        0,
        1,
        Some(&json!({
            "encrypt": 0,
            "data": { "queueId": "q-1", "ids": ["m1", "m2"] }
        })),
    );
    let outcome = engine.on_binary_frame(&frame, &store).unwrap();
    assert!(!outcome.emit_before_sends);
    assert_eq!(outcome.event.as_ref().unwrap().cmd, ws::HAS_MSG);
    assert_eq!(outcome.sends.len(), 1);
    assert!(!outcome.sends[0].fatal_on_error);

    let (_, cmd, sub, body) = decode_frame(&outcome.sends[0].frame).unwrap();
    assert_eq!((cmd, sub), (ws::GET_MSG, 0));
    assert_eq!(body["queueId"], json!("q-1"));
    assert_eq!(body["ids"], json!(["m1", "m2"]));
    assert_eq!(body["lastId"], json!("1"));
    assert_eq!(body["reqId"], json!("req_0"));
}

#[test]
fn has_msg_skips_get_msg_when_fields_missing() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());

    let frame = encode_frame(
        ws::HAS_MSG,
        0,
        1,
        Some(&json!({ "encrypt": 0, "data": { "queueId": "q-1" } })),
    );
    let outcome = engine.on_binary_frame(&frame, &store).unwrap();
    assert!(outcome.sends.is_empty());
    assert_eq!(outcome.event.as_ref().unwrap().cmd, ws::HAS_MSG);
}

#[test]
fn pull_response_with_more_one_emits_next_page_using_queue_status_fallback() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());

    let frame = encode_frame(
        ws::PULL_MSG_1_1,
        1,
        1,
        Some(&json!({
            "encrypt": 0,
            "data": {
                "more": 1,
                "queueStatus": {
                    "510_1": {
                        "lastId": "777",
                        "ids": ["775", "776", "777"]
                    }
                }
            }
        })),
    );
    let outcome = engine.on_binary_frame(&frame, &store).unwrap();
    assert!(!outcome.emit_before_sends);
    assert_eq!(outcome.sends.len(), 1);
    assert!(!outcome.sends[0].fatal_on_error);

    let (_, cmd, sub, body) = decode_frame(&outcome.sends[0].frame).unwrap();
    assert_eq!((cmd, sub), (ws::PULL_MSG_1_1, 1));
    assert_eq!(body["first"], json!(false));
    assert_eq!(body["lastId"], json!("777"));
    assert_eq!(body["preIds"], json!(["775", "776", "777"]));

    let snap = outcome.event.unwrap().ws_cursor_snapshot.unwrap();
    assert_eq!(snap.cursor_for(510, 1).0, json!("777"));
}

#[test]
fn encrypted_push_frame_decrypts_with_installed_key_and_falls_back_on_corrupt_data() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());
    let key = [0xABu8; 32];

    let auth_raw = make_encrypted_frame(
        ws::AUTHEN,
        1,
        &key,
        2,
        &json!({ "error_code": 0, "data": {} }),
        true,
    );
    engine.on_binary_frame(&auth_raw, &store).unwrap();

    let push_raw = make_encrypted_frame(
        ws::PUSH_MSG_1_1,
        0,
        &key,
        3,
        &json!({ "error_code": 0, "data": { "msgs": [{ "msgId": "m-42" }] } }),
        false,
    );
    let ok_outcome = engine.on_binary_frame(&push_raw, &store).unwrap();
    assert_eq!(
        ok_outcome.event.unwrap().payload["data"]["msgs"][0]["msgId"],
        json!("m-42")
    );

    let corrupt = encode_frame(
        ws::PUSH_MSG_1_1,
        0,
        1,
        Some(&json!({ "encrypt": 2, "data": "not-valid-base64!!!" })),
    );
    let fb_outcome = engine.on_binary_frame(&corrupt, &store).unwrap();
    assert_eq!(fb_outcome.event.unwrap().payload["encrypt"], json!(2));
}

#[test]
fn undecodable_binary_frame_is_skipped_without_error() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());

    let outcome = engine.on_binary_frame(&[1, 2], &store).unwrap();
    assert!(outcome.event.is_none());
    assert!(outcome.sends.is_empty());
}

#[test]
fn queue_state_reset_last_action_id_clears_pre_ids_and_emits_snapshot() {
    let mut engine = WsProtocolEngine::new(WsConfig::default());
    let store = StdMutex::new(WsQueueState::default());
    {
        let mut st = store.lock().unwrap();
        st.queues.insert(
            "510_1".into(),
            QueueCursor {
                last_id: "500".into(),
                ids: vec!["499".into(), "500".into()],
            },
        );
    }

    let frame = encode_frame(
        ws::PULL_MSG_1_1,
        1,
        1,
        Some(&json!({
            "encrypt": 0,
            "data": { "resetLastActionId": "800" }
        })),
    );
    let outcome = engine.on_binary_frame(&frame, &store).unwrap();
    let snap = outcome.event.unwrap().ws_cursor_snapshot.unwrap();
    assert_eq!(snap.cursor_for(510, 1), (json!("800"), json!([])));
}

#[test]
fn build_ws_url_inserts_root_slash_and_honors_override_and_rotation() {
    let engine = WsProtocolEngine::new(WsConfig::default());
    let domains = vec![
        "wss://ws1.example.test".to_string(),
        "wss://ws2.example.test/ws?foo=bar".to_string(),
    ];
    assert_eq!(
        engine.build_ws_url(&domains, "zpw_ver=694&zpw_type=30", 0, 100),
        "wss://ws1.example.test/?zpw_ver=694&zpw_type=30&t=100"
    );
    assert_eq!(
        engine.build_ws_url(&domains, "zpw_ver=694&zpw_type=30", 1, 200),
        "wss://ws2.example.test/ws?foo=bar&zpw_ver=694&zpw_type=30&t=200"
    );

    let override_engine = WsProtocolEngine::new(WsConfig {
        ws_url_override: Some("wss://override.example.test".into()),
        ..WsConfig::default()
    });
    assert_eq!(
        override_engine.build_ws_url(&domains, "zpw_ver=694", 1, 300),
        "wss://override.example.test/?zpw_ver=694&t=300"
    );
}
