#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]

use std::io::{Read, Write};
use std::net::TcpListener;

use serde_json::{json, Value};

use super::codec::{
    encode_create_params, encode_delete_params, encode_list_params, encode_update_params,
    parse_delete_response, parse_list_response, parse_mutation_response,
};
use super::constants::ERROR_CODE_QUOTA_EXCEEDED;
use super::rpc::{
    create_quick_message, delete_quick_messages, list_quick_messages, update_quick_message,
};
use super::types::{QuickMessageCreateDraft, QuickMessageListResult, QuickMessagesSnapshot};
use super::wire::is_item_not_found_error;
use crate::crypto::decode_aes;
use crate::session::{LoginInfo, Session, SessionError};
use alolite_common::data_dir::AppPaths;
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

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
    let parsed = reqwest::Url::parse(&format!("http://localhost{target}")).expect("parse target");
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
