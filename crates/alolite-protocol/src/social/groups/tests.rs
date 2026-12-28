use serde_json::json;

use super::fetch::{get_group_history, get_mini_profiles};
use super::mutations::{
    build_create_group_params, build_invite_members_params, build_update_group_settings_params,
};
use super::wire::GroupProfilesWireData;
use crate::session::Session;

#[test]
fn typed_info_map_decodes_when_avt_and_full_avt_coexist() {
    let payload = json!({
        "gridInfoMap": {
            "1234567890": {
                "name": "Team AloLite",
                "groupName": "Team AloLite",
                "avt": "https://s120-ava-grp-talk.zadn.vn/small.jpg",
                "fullAvt": "https://s120-ava-grp-talk.zadn.vn/full.jpg",
                "totalMember": 12,
                "memVerList": ["1001_0", "1002_0"]
            }
        },
        "removedsGroup": []
    });
    let wire: GroupProfilesWireData = serde_json::from_value(payload).unwrap();
    let map = wire.typed_info_map();
    let info = map.get("1234567890").unwrap();
    assert_eq!(info.display_name().as_deref(), Some("Team AloLite"));
    assert_eq!(
        info.avatar().as_deref(),
        Some("https://s120-ava-grp-talk.zadn.vn/full.jpg")
    );
    assert_eq!(info.total_member(), 12);
}

#[tokio::test]
async fn group_history_and_mini_profiles_fail_over_on_404_and_decrypt() {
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
    let hist_enc = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{"msgs":[]}}"#).unwrap()
    })
    .to_string();
    let members_enc = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(
            &key,
            r#"{"error_code":0,"data":{"profiles":{"101":{"zaloName":"Alice"}}}}"#
        ).unwrap()
    })
    .to_string();

    let (bad_group, bad_gh) = spawn(vec![(404, "missing".into())]);
    let (good_group, good_gh) = spawn(vec![(200, hist_enc)]);
    let (bad_prof, bad_ph) = spawn(vec![(404, "missing".into())]);
    let (good_prof, good_ph) = spawn(vec![(200, members_enc)]);

    let mut s = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(crate::session::LoginInfo::default());
    s.secret_key = Some(key);
    s.domains.skip_builtin_candidates = true;
    s.domains.group = bad_group;
    s.domains
        .service_map_candidates
        .insert("group".into(), vec![good_group]);
    s.domains.profile = bad_prof;
    s.domains
        .service_map_candidates
        .insert("profile".into(), vec![good_prof]);

    let hist = get_group_history(&s, "g99", 20).await.unwrap();
    assert_eq!(hist["error_code"], 0);
    let profiles = get_mini_profiles(&s, &["101".into()]).await.unwrap();
    assert_eq!(profiles["101"].display_name().as_deref(), Some("Alice"));

    let _ = bad_gh.join().unwrap();
    let _ = bad_ph.join().unwrap();
    assert_eq!(good_gh.join().unwrap().len(), 1);
    assert_eq!(good_ph.join().unwrap().len(), 1);
}

#[test]
fn build_create_group_params_matches_v2_wire_shape() {
    let params = build_create_group_params(12345, "Test 2 người", &["2001".to_string()], "imei-1");
    assert_eq!(params["clientId"], 12345);
    assert_eq!(params["gname"], "Test 2 người");
    assert_eq!(params["members"], json!(["2001"]));
    assert_eq!(params["memberTypes"], json!([-1]));
    assert_eq!(params["nameChanged"], 1);
    assert_eq!(params["createLink"], 1);
    assert_eq!(params["groupType"], 1);
}

#[test]
fn build_invite_and_settings_params_match_wire_shape() {
    let inv = build_invite_members_params("g123", &["u1".into(), "u2".into()], "imei-1");
    assert_eq!(inv["grid"], "123");
    assert_eq!(inv["members"], json!(["u1", "u2"]));
    assert_eq!(inv["memberTypes"], json!([-1, -1]));

    let settings = crate::messaging::threads::GroupSettings {
        block_name: true,
        sign_admin_msg: true,
        enable_msg_history: true,
        ..Default::default()
    };
    let upd = build_update_group_settings_params("g123", &settings, "imei-1");
    assert_eq!(upd["grid"], "123");
    assert_eq!(upd["blockName"], 1);
    assert_eq!(upd["lockSendMsg"], 0);
    assert_eq!(upd["signAdminMsg"], 1);
    assert_eq!(upd["enableMsgHistory"], 1);
}

#[test]
fn group_profiles_wire_data_extracts_string_and_numeric_removed_ids() {
    let wire: GroupProfilesWireData = serde_json::from_value(json!({
        "gridInfoMap": {},
        "removedsGroup": ["2793687419260627140", 123456, "g999"]
    }))
    .unwrap();
    let removed = wire.removed_ids();
    assert!(removed.contains("2793687419260627140"));
    assert!(removed.contains("123456"));
    assert!(removed.contains("999"));
}
