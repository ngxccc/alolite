use serde_json::json;

use super::list::{
    check_friendship_status, format_last_online_status, parse_friendship_status_response,
    parse_thread,
};
use super::profile::{
    extract_biz_account_desc, extract_full_avatar_url, extract_profile_extra_photos,
    normalize_profile_dob, parse_user_profile_detail,
};
use super::requests::send_friend_request;
use super::types::{FriendshipStatus, LastOnlineWireData};
use crate::session::Session;

#[test]
fn parse_user_profile_detail_extracts_changed_profiles_fields() {
    let payload = json!({
        "error_code": 0,
        "data": {
            "changed_profiles": {
                "123456": {
                    "userId": "123456",
                    "displayName": "Trần Ánh",
                    "zaloName": "Trần Ánh",
                    "avatar": "https://s120.avatar.zdn.vn/a.jpg",
                    "cover": "https://cover.zdn.vn/c.jpg",
                    "gender": 1,
                    "sdob": "05/12/2010",
                    "status": "Hello",
                    "phoneNumber": "0901234567",
                    "isFr": 1,
                    "isBlocked": 0
                }
            }
        }
    });
    let detail = parse_user_profile_detail("123456", &payload).unwrap();
    assert_eq!(detail.display_name, "Trần Ánh");
    assert_eq!(detail.cover, "https://cover.zdn.vn/c.jpg");
    assert_eq!(detail.gender, 1);
    assert_eq!(detail.sdob, "05/12/2010");
    assert!(detail.is_friend);
    assert!(!detail.is_blocked);

    let biz_payload = json!({
        "error_code": 0,
        "data": {
            "biz": { "desc": "SG-VT 0964.362.980" },
            "pkgId": 1
        }
    });
    assert_eq!(
        extract_biz_account_desc(&biz_payload).as_deref(),
        Some("SG-VT 0964.362.980")
    );
}

#[test]
fn parse_friendship_status_response_maps_all_states() {
    for (flags, expected) in [
        ((1, 0, 0), FriendshipStatus::Friend),
        ((0, 0, 1), FriendshipStatus::IncomingPending),
        ((0, 1, 0), FriendshipStatus::OutgoingPending),
        ((0, 0, 0), FriendshipStatus::Stranger),
    ] {
        let r = json!({
            "error_code": 0,
            "data": { "is_friend": flags.0, "is_requested": flags.1, "is_requesting": flags.2 }
        });
        assert_eq!(parse_friendship_status_response(&r), expected);
    }
}

#[test]
fn parse_thread_handles_boolean_is_group_and_string_time() {
    let val = json!({
        "userId": "grp_test",
        "displayName": "Nhom Chem Gio",
        "isGroup": true,
        "lastActionTime": "1729505000000"
    });
    let thread = parse_thread(&val).unwrap();
    assert!(thread.is_group);
    assert_eq!(thread.name, "Nhom Chem Gio");
    assert!(!thread.time.is_empty());
}

#[tokio::test]
async fn friend_endpoints_fail_over_on_404_and_decrypt() {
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
    let status_inner = serde_json::json!({
        "error_code": 0,
        "data": { "is_friend": 1, "is_requesting": 0, "is_requested": 0 }
    });
    let status_enc = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(&key, &status_inner.to_string()).unwrap()
    })
    .to_string();
    let ack_enc = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{}}"#).unwrap()
    })
    .to_string();

    let (bad_friend, bad_fh) = spawn(vec![(404, "missing".into())]);
    let (good_friend, good_fh) = spawn(vec![(200, status_enc), (200, ack_enc)]);

    let mut s = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(crate::session::LoginInfo::default());
    s.secret_key = Some(key);
    s.domains.skip_builtin_candidates = true;
    s.domains.friend = bad_friend;
    s.domains
        .service_map_candidates
        .insert("friend".into(), vec![good_friend]);

    let st = check_friendship_status(&s, "u-1").await.unwrap();
    assert_eq!(st, FriendshipStatus::Friend);
    let ack = send_friend_request(&s, "u-1", "hi").await.unwrap();
    assert!(ack.is_ok());

    let _ = bad_fh.join().unwrap();
    let paths = good_fh.join().unwrap();
    assert_eq!(paths.len(), 2);
    assert!(paths[0].starts_with("/api/friend/reqstatus?"));
    assert!(paths[1].starts_with("/api/friend/sendreq?"));
}

#[test]
fn format_last_online_hides_status_when_peer_disables_show_online_status() {
    let now = 1_731_215_500i64;
    for disabled_val in [json!(false), json!(0), json!("0"), json!("false")] {
        let wire: LastOnlineWireData = serde_json::from_value(json!({
            "lastOnline": (now - 10) * 1000,
            "settings": { "show_online_status": disabled_val }
        }))
        .unwrap();
        assert_eq!(
            format_last_online_status(&wire, now),
            (false, String::new())
        );
    }

    // Empty settings object must fail closed.
    let empty_settings: LastOnlineWireData = serde_json::from_value(json!({
        "lastOnline": (now - 10) * 1000,
        "settings": {}
    }))
    .unwrap();
    assert_eq!(
        format_last_online_status(&empty_settings, now),
        (false, String::new())
    );
}

#[test]
fn format_last_online_returns_online_and_relative_labels_when_visible() {
    let now = 1_731_215_500i64;
    for enabled_val in [json!(true), json!(1), json!("1"), json!("true")] {
        let wire: LastOnlineWireData = serde_json::from_value(json!({
            "lastOnline": (now - 60) * 1000,
            "settings": { "show_online_status": enabled_val }
        }))
        .unwrap();
        assert_eq!(
            format_last_online_status(&wire, now),
            (true, "Vừa mới truy cập".to_string())
        );
    }

    let mins_ago: LastOnlineWireData = serde_json::from_value(json!({
        "lastOnline": (now - 15 * 60) * 1000,
        "settings": { "show_online_status": true }
    }))
    .unwrap();
    assert_eq!(
        format_last_online_status(&mins_ago, now),
        (false, "Truy cập 15 phút trước".to_string())
    );

    let missing_ts: LastOnlineWireData = serde_json::from_value(json!({
        "lastOnline": 0,
        "settings": { "show_online_status": true }
    }))
    .unwrap();
    assert_eq!(
        format_last_online_status(&missing_ts, now),
        (false, String::new())
    );
}

#[test]
fn extract_full_avatar_url_reads_primary_and_backup_fields() {
    let primary = json!({
        "data": {
            "full_avatar": " https://f10-zpg-r.zdn.vn/full.jpg ",
            "bk_full_avatar": "https://f10-zpg-r.zdn.vn/bk.jpg"
        }
    });
    assert_eq!(
        extract_full_avatar_url(&primary).as_deref(),
        Some("https://f10-zpg-r.zdn.vn/full.jpg")
    );

    let fallback = json!({
        "data": {
            "full_avatar": "  ",
            "bk_full_avatar": "https://f10-zpg-r.zdn.vn/bk.jpg"
        }
    });
    assert_eq!(
        extract_full_avatar_url(&fallback).as_deref(),
        Some("https://f10-zpg-r.zdn.vn/bk.jpg")
    );
}

#[test]
fn extract_profile_extra_photos_handles_strings_and_double_encoded_data() {
    let wrapped = json!({
        "error_code": 0,
        "data": "{\"photos\":[\"https://f10-zpg-r.zdn.vn/a.jpg\",\" \",\"https://f10-zpg-r.zdn.vn/b.jpg\"],\"groupIds\":[\"123\"]}"
    });
    assert_eq!(
        extract_profile_extra_photos(&wrapped),
        vec![
            "https://f10-zpg-r.zdn.vn/a.jpg".to_string(),
            "https://f10-zpg-r.zdn.vn/b.jpg".to_string(),
        ]
    );
}

#[test]
fn normalize_profile_dob_accepts_dd_mm_yyyy_and_iso() {
    assert_eq!(normalize_profile_dob("05/12/2000").unwrap(), "2000-12-05");
    assert_eq!(normalize_profile_dob("2000-12-05").unwrap(), "2000-12-05");
    assert!(normalize_profile_dob("••/••/••••").is_err());
    assert!(normalize_profile_dob("99/99/2000").is_err());
}
