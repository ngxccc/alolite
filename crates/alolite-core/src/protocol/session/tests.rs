use super::*;

#[test]
fn session_new_initializes_zpw_sek_and_headers() {
    let s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    assert!(s.zpw_sek.is_none());
    assert!(s.login.is_none());
}

#[test]
fn apply_server_info_reads_trusted_device_qr_flag() {
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    assert!(!s.qr_format_trust_device);

    s.apply_server_info(&serde_json::json!({
        "setttings": { "authen": { "trusted_device": {
            "logo_qr": 0, "qr_format_trust_device": 0, "self_g": 0 } } }
    }));
    assert!(!s.qr_format_trust_device);

    s.apply_server_info(&serde_json::json!({
        "setttings": { "authen": { "trusted_device": { "qr_format_trust_device": 1 } } }
    }));
    assert!(s.qr_format_trust_device);

    s.apply_server_info(&serde_json::json!({ "setttings": { "authen": {} } }));
    assert!(s.qr_format_trust_device);
}

#[test]
fn session_set_zpw_sek_updates_fields() {
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(LoginInfo::default());
    s.set_zpw_sek("test_sek_value".into());
    assert_eq!(s.zpw_sek.as_deref(), Some("test_sek_value"));
    assert_eq!(s.login.as_ref().unwrap().zpw_sek, "test_sek_value");
}

#[test]
fn has_live_credentials_requires_login_cookie_and_secret_key() {
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    assert!(!s.has_live_credentials());

    s.login = Some(LoginInfo::default());
    assert!(!s.has_live_credentials(), "login alone is not enough");

    s.set_zpw_sek("test_sek_value".into());
    assert!(!s.has_live_credentials(), "AES key is still missing");

    s.secret_key = Some(vec![0u8; 32]);
    assert!(s.has_live_credentials());

    s.logout();
    assert!(!s.has_live_credentials(), "logout must clear credentials");
}

#[test]
fn apply_server_info_takes_long_polling_hosts_from_the_server() {
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.apply_server_info(&serde_json::json!({
        "zpw_chts_new": ["https://p7-msg-chat.zaloapp.com"],
        "zpw_ctrs_new": ["https://p7-ctl-chat.zaloapp.com"],
        "zpw_ws": ["wss://ws7-msg.chat.zalo.me"],
        "zpw_service_map_v3": {
            "friend": ["https://tt-friend-wpa.zaloapp.com"],
            "group_cloud_message": ["https://tt-group-cm.example.test"],
        },
    }));

    assert_eq!(s.domains.lp_chat, "https://p7-msg-chat.zaloapp.com");
    assert_eq!(s.domains.lp_control, "https://p7-ctl-chat.zaloapp.com");
    assert_eq!(s.domains.ws, vec!["wss://ws7-msg.chat.zalo.me"]);
    assert_eq!(s.domains.friend, "https://tt-friend-wpa.chat.zalo.me");
    assert_eq!(s.domains.cloud_msg, "https://tt-group-cm.example.test");
}

#[tokio::test]
async fn request_with_candidates_fails_over_on_404_and_remembers_winner() {
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.domains.apply_service_map(&serde_json::json!({
        "chat": [
            "https://tt-chat4-wpa.api.zaloapp.com",
            "https://tt-chat5-wpa.api.zaloapp.com"
        ]
    }));

    let tried = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let tried_c = tried.clone();
    let res = s
        .request_with_candidates("chat", "/api/message/sms?zpw_ver=694", move |url| {
            let tried_inner = tried_c.clone();
            async move {
                tried_inner.lock().unwrap().push(url.clone());
                if url.starts_with("https://tt-chat3-wpa.chat.zalo.me") {
                    anyhow::bail!("HTTP 404 Not Found from {url}: nginx")
                } else {
                    Ok(serde_json::json!({ "error_code": 0, "winner": url }))
                }
            }
        })
        .await
        .unwrap();

    assert_eq!(
        res["winner"],
        "https://tt-chat4-wpa.api.zaloapp.com/api/message/sms?zpw_ver=694"
    );

    let tried2 = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let tried2_c = tried2.clone();
    let _ = s
        .request_with_candidates("chat", "/api/message/sms?zpw_ver=694", move |url| {
            let tried_inner = tried2_c.clone();
            async move {
                tried_inner.lock().unwrap().push(url.clone());
                Ok(serde_json::json!({ "error_code": 0 }))
            }
        })
        .await
        .unwrap();
    assert_eq!(
        *tried2.lock().unwrap(),
        vec!["https://tt-chat4-wpa.api.zaloapp.com/api/message/sms?zpw_ver=694"]
    );
}

#[tokio::test]
async fn request_with_candidates_does_not_failover_on_auth_errors() {
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.domains.apply_service_map(&serde_json::json!({
        "friend": ["https://tt-friend2-wpa.chat.zalo.me"]
    }));

    for code in [600_i64, -102_i64] {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_c = calls.clone();
        let err = s
            .request_with_candidates("friend", "/api/social/friend/getfriends", move |url| {
                let calls_inner = calls_c.clone();
                async move {
                    calls_inner.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Err(SessionError::new(code, "session expired").at(url).into())
                }
            })
            .await
            .unwrap_err();
        assert_eq!(SessionStatus::from_error(&err), SessionStatus::Expired);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
#[tokio::test]
async fn maybe_decrypt_unwraps_inner_decrypted_envelope() {
    let s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let key = b"1234567890123456";
    let inner_json = serde_json::json!({
        "error_code": 0,
        "error_message": "Successful.",
        "data": { "foo": "bar", "count": 42 }
    });
    let enc = crate::crypto::encode_aes(key, &inner_json.to_string()).unwrap();
    let raw_resp = serde_json::json!({
        "error_code": 0,
        "error_message": "Successful.",
        "data": enc
    });

    let dec = s.maybe_decrypt(raw_resp, key).await;
    assert_eq!(
        dec.get("error_code").and_then(serde_json::Value::as_i64),
        Some(0)
    );
    assert_eq!(
        dec.get("error_message").and_then(serde_json::Value::as_str),
        Some("Successful.")
    );
    assert_eq!(
        dec.get("data"),
        Some(&serde_json::json!({ "foo": "bar", "count": 42 }))
    );
}

#[test]
fn set_zpw_sek_reaches_every_chat_subdomain() {
    use reqwest::cookie::CookieStore;
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.set_zpw_sek("sek123".into());
    for host in [
        "https://tt-profile-wpa.chat.zalo.me",
        "https://tt-convers-wpa.chat.zalo.me",
        "https://tt-group-wpa.chat.zalo.me",
        "https://tt-group-cm.chat.zalo.me",
        "https://tt-files-wpa.chat.zalo.me",
        "https://lp9-msg.chat.zalo.me",
        "https://wpa.chat.zalo.me",
        "https://wpa.zaloapp.com",
    ] {
        let url = reqwest::Url::parse(host).unwrap();
        let header = s
            .jar
            .cookies(&url)
            .map(|v| v.to_str().unwrap_or_default().to_string())
            .unwrap_or_default();
        assert!(header.contains("zpw_sek=sek123"), "{host} -> {header:?}");
        assert!(header.contains("_zlang=vi"), "{host} -> {header:?}");
        assert_eq!(
            header.matches("zpw_sek=").count(),
            1,
            "{host} received duplicate cookies: {header:?}"
        );
    }
}

#[test]
fn rotated_cookie_replaces_the_seeded_wildcard() {
    use reqwest::cookie::CookieStore;
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.set_zpw_sek("old".into());
    s.seed_wildcard_cookie("zpw_sek", "new");
    let url = reqwest::Url::parse("https://tt-group-cm.chat.zalo.me").unwrap();
    let header = s
        .jar
        .cookies(&url)
        .map(|v| v.to_str().unwrap_or_default().to_string())
        .unwrap_or_default();
    assert!(header.contains("zpw_sek=new"), "{header:?}");
    assert!(!header.contains("zpw_sek=old"), "{header:?}");
    assert_eq!(header.matches("zpw_sek=").count(), 1, "{header:?}");
}

#[test]
fn extract_set_cookie_sek_ignores_other_cookies_and_attributes() {
    use reqwest::header::{HeaderMap, HeaderValue, SET_COOKIE};
    let mut headers = HeaderMap::new();
    headers.append(SET_COOKIE, HeaderValue::from_static("_zlang=vi; Path=/"));
    headers.append(
        SET_COOKIE,
        HeaderValue::from_static("zpw_sek=abc.def; Path=/; HttpOnly; Secure"),
    );
    assert_eq!(
        super::cookies::extract_set_cookie_sek(&headers).as_deref(),
        Some("abc.def")
    );

    let mut none = HeaderMap::new();
    none.append(SET_COOKIE, HeaderValue::from_static("zpw_sek=; Path=/"));
    assert!(super::cookies::extract_set_cookie_sek(&none).is_none());
}

fn spawn_loopback_http_sequence(
    responses: Vec<(u16, String)>,
) -> (String, std::thread::JoinHandle<Vec<(String, String)>>) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let mut recorded = Vec::with_capacity(responses.len());
        for (status, resp_body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut raw_head = Vec::new();
            while !raw_head.ends_with(b"\r\n\r\n") {
                let mut byte = [0u8];
                stream.read_exact(&mut byte).unwrap();
                raw_head.push(byte[0]);
                assert!(raw_head.len() < 16_384);
            }
            let head = String::from_utf8(raw_head).unwrap();
            let request_target = head
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .to_string();
            let content_len: usize = head
                .lines()
                .find_map(|line| {
                    let (name, val) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| val.trim().parse().unwrap())
                })
                .unwrap_or(0);
            let mut body_bytes = vec![0u8; content_len];
            if content_len > 0 {
                stream.read_exact(&mut body_bytes).unwrap();
            }
            let body = String::from_utf8(body_bytes).unwrap();
            recorded.push((request_target, body));

            let reason = if status == 404 { "Not Found" } else { "OK" };
            write!(
                stream,
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                resp_body.len(),
                resp_body
            )
            .unwrap();
        }
        recorded
    });
    (base_url, handle)
}

#[test]
fn candidates_include_reaction_and_sticker_legacy_fallbacks() {
    let domains = Domains::default();
    let reaction_cands = domains.candidates("reaction");
    assert!(
        reaction_cands.contains(&crate::endpoints::REACTION_API.to_string()),
        "reaction candidates missing REACTION_API: {reaction_cands:?}"
    );
    let sticker_cands = domains.candidates("sticker");
    assert!(
        sticker_cands.contains(&crate::endpoints::STICKER_LEGACY_HOST.to_string()),
        "sticker candidates missing STICKER_LEGACY_HOST: {sticker_cands:?}"
    );
}

#[tokio::test]
async fn api_get_with_query_fails_over_on_404_appends_query_and_decrypts() {
    let key = b"1234567890123456".to_vec();
    let inner = serde_json::json!({
        "error_code": 0,
        "data": { "profile": { "userId": "42", "displayName": "Alice" } }
    });
    let enc_resp = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(&key, &inner.to_string()).unwrap()
    });
    let (bad_host, bad_h) = spawn_loopback_http_sequence(vec![(404, "missing".into())]);
    let (good_host, good_h) = spawn_loopback_http_sequence(vec![(200, enc_resp.to_string())]);

    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.secret_key = Some(key.clone());
    s.domains.skip_builtin_candidates = true;
    s.domains.profile = bad_host;
    s.domains
        .service_map_candidates
        .insert("profile".into(), vec![good_host]);

    let body = serde_json::json!({ "avatar_size": 160, "imei": "test-imei" });
    let dec = s
        .api_get_with_query(
            crate::protocol::registry::social::PROFILE_ME_V2,
            Some(&body),
            "os=8",
        )
        .await
        .unwrap();

    assert_eq!(dec["data"]["profile"]["userId"], "42");
    let bad_reqs = bad_h.join().unwrap();
    let good_reqs = good_h.join().unwrap();
    assert_eq!(bad_reqs.len(), 1);
    assert_eq!(good_reqs.len(), 1);
    let req_url =
        reqwest::Url::parse(&format!("http://fixture.invalid{}", good_reqs[0].0)).unwrap();
    assert_eq!(req_url.path(), "/api/social/profile/me-v2");
    let pairs: std::collections::HashMap<_, _> = req_url.query_pairs().into_owned().collect();
    assert_eq!(pairs.get("os").map(String::as_str), Some("8"));
    let decoded_params = crate::crypto::decode_aes(&key, pairs.get("params").unwrap()).unwrap(); // (INV-1)
    let parsed: serde_json::Value = serde_json::from_str(&decoded_params).unwrap();
    assert_eq!(parsed["imei"], "test-imei");
}

#[tokio::test]
async fn api_get_with_plain_fallback_uses_plain_when_key_missing_and_encrypts_when_present() {
    let key = b"1234567890123456".to_vec();
    let (bad_host, bad_h) = spawn_loopback_http_sequence(vec![(404, "missing".into())]);
    let (good_host, good_h) = spawn_loopback_http_sequence(vec![
        (200, r#"{"error_code":0,"data":{"mode":"plain"}}"#.into()),
        (
            200,
            serde_json::json!({
                "error_code": 0,
                "data": crate::crypto::encode_aes(
                    &key,
                    &serde_json::json!({"error_code": 0, "data": {"mode": "enc"}}).to_string()
                ).unwrap()
            })
            .to_string(),
        ),
    ]);

    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.domains.skip_builtin_candidates = true;
    s.domains.group = bad_host;
    s.domains
        .service_map_candidates
        .insert("group".into(), vec![good_host]);

    let body = serde_json::json!({ "grid": "99", "count": 10 });
    let plain_res = s
        .api_get_with_plain_fallback(
            crate::protocol::registry::group::HISTORY,
            Some(&body),
            "test::plain",
        )
        .await
        .unwrap();
    assert_eq!(plain_res["data"]["mode"], "plain");

    s.secret_key = Some(key.clone());
    let enc_res = s
        .api_get_with_plain_fallback(
            crate::protocol::registry::group::HISTORY,
            Some(&body),
            "test::enc",
        )
        .await
        .unwrap();
    assert_eq!(enc_res["data"]["mode"], "enc");

    let _ = bad_h.join().unwrap();
    let good_reqs = good_h.join().unwrap();
    assert_eq!(good_reqs.len(), 2);

    let url1 = reqwest::Url::parse(&format!("http://fixture.invalid{}", good_reqs[0].0)).unwrap();
    let p1: std::collections::HashMap<_, _> = url1.query_pairs().into_owned().collect();
    let plain_json: serde_json::Value = serde_json::from_str(p1.get("params").unwrap()).unwrap();
    assert_eq!(plain_json["grid"], "99");

    let url2 = reqwest::Url::parse(&format!("http://fixture.invalid{}", good_reqs[1].0)).unwrap();
    let p2: std::collections::HashMap<_, _> = url2.query_pairs().into_owned().collect();
    let dec_json: serde_json::Value = serde_json::from_str(
        &crate::crypto::decode_aes(&key, p2.get("params").unwrap()).unwrap(), // (INV-1)
    )
    .unwrap();
    assert_eq!(dec_json["grid"], "99");
}

#[tokio::test]
async fn api_post_fails_over_on_404_and_decrypts_form_response() {
    let key = b"1234567890123456".to_vec();
    let inner = serde_json::json!({ "error_code": 0, "data": { "msgId": "m-99" } });
    let enc_resp = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(&key, &inner.to_string()).unwrap()
    });
    let (bad_host, bad_h) = spawn_loopback_http_sequence(vec![(404, "missing".into())]);
    let (good_host, good_h) = spawn_loopback_http_sequence(vec![(200, enc_resp.to_string())]);

    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.secret_key = Some(key.clone());
    s.domains.skip_builtin_candidates = true;
    s.domains.chat = bad_host;
    s.domains
        .service_map_candidates
        .insert("chat".into(), vec![good_host]);

    let body = serde_json::json!({ "toid": "u-1", "message": "hi" });
    let dec = s
        .api_post(crate::protocol::registry::message::SMS, Some(&body))
        .await
        .unwrap();

    assert_eq!(dec["data"]["msgId"], "m-99");
    let _ = bad_h.join().unwrap();
    let good_reqs = good_h.join().unwrap();
    assert_eq!(good_reqs.len(), 1);
    let form_url =
        reqwest::Url::parse(&format!("http://fixture.invalid/?{}", good_reqs[0].1)).unwrap();
    let enc_param = form_url
        .query_pairs()
        .find(|(k, _)| k == "params")
        .unwrap()
        .1
        .into_owned();
    let dec_body: serde_json::Value =
        serde_json::from_str(&crate::crypto::decode_aes(&key, &enc_param).unwrap()).unwrap(); // (INV-1)
    assert_eq!(dec_body["toid"], "u-1");
}

#[test]
fn dump_exchange_writes_into_injected_app_paths_dump_dir() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("alolite-dump-test-{}-{nonce}", std::process::id()));
    let paths = crate::common::data_dir::AppPaths::new(&root);
    let s = Session::new(paths.clone(), true, false).unwrap();

    s.dump_exchange(
        "GET",
        "https://example.invalid/api/social/profile/me",
        200,
        r#"{"error_code":0}"#,
    );

    let session_dump_dir = s.dump_session_dir();
    assert!(session_dump_dir.starts_with(paths.dump_dir()));
    assert_ne!(session_dump_dir, paths.dump_dir());
    let dump_file = session_dump_dir.join("01-social-profile-me.json");
    assert!(dump_file.exists());
    let raw = std::fs::read_to_string(&dump_file).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert!(parsed["timestamp"].as_str().is_some_and(|t| !t.is_empty()));
    assert_eq!(parsed["status"], 200);
    drop(std::fs::remove_dir_all(&root));
}

#[test]
fn login_info_redacts_secrets_in_debug_when_populated() {
    let login = LoginInfo {
        uin: "10001".into(),
        zpw_enk: "super_secret_enk".into(),
        zpw_sek: "super_secret_sek".into(),
        display_name: "Test User".into(),
        send2me_id: String::new(),
        avatar: String::new(),
    };
    let dbg = format!("{login:?}");
    assert!(!dbg.contains("super_secret_enk"));
    assert!(!dbg.contains("super_secret_sek"));
    assert!(dbg.contains("[REDACTED]"));
}

#[test]
fn saved_session_redacts_secrets_in_debug_when_populated() {
    let saved = SavedSession {
        imei: "device-imei".into(),
        computer_name: "host".into(),
        secret_key_b64: Some("secret_b64".into()),
        session_key: Some("secret_sess".into()),
        zpw_sek: Some("secret_sek".into()),
        login: None,
        domains: Domains::default(),
        expired_at: None,
        companion_ik: Some("secret_ik".into()),
        companion_priv: Some("secret_priv".into()),
        companion_master_id: Some("secret_master".into()),
        companion_link_id: None,
        known_uids: Vec::new(),
        encrypted_secrets: None,
    };
    let dbg = format!("{saved:?}");
    for secret in [
        "device-imei",
        "secret_b64",
        "secret_sess",
        "secret_sek",
        "secret_ik",
        "secret_priv",
        "secret_master",
    ] {
        assert!(!dbg.contains(secret), "debug leaked {secret}");
    }
    assert!(dbg.contains("[REDACTED]"));
}

#[test]
fn login_info_clears_secrets_when_zeroized() {
    use zeroize::Zeroize;

    let mut login = LoginInfo {
        uin: "10001".into(),
        zpw_enk: "super_secret_enk".into(),
        zpw_sek: "super_secret_sek".into(),
        display_name: String::new(),
        send2me_id: String::new(),
        avatar: String::new(),
    };
    login.zeroize();
    assert!(login.zpw_enk.is_empty());
    assert!(login.zpw_sek.is_empty());
}

#[test]
fn session_zeroizes_credentials_when_logged_out() {
    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.secret_key = Some(vec![7u8; 32]);
    s.session_key = Some("secret_session_key".into());
    s.companion_priv = Some(vec![9u8; 32]);
    s.stash_server_zpw_sek("stashed_sek".into());
    s.logout();

    assert!(s.secret_key.is_none());
    assert!(s.session_key.is_none());
    assert!(s.companion_priv.is_none());
    assert!(s.take_server_zpw_sek().is_none());
}

#[test]
fn load_from_file_clears_partial_credentials_when_zpw_sek_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing_sek.json");
    let raw = serde_json::json!({
        "imei": "device-imei",
        "computer_name": "host",
        "secret_key_b64": "AQEBAQEBAQEBAQEBAQEBAQ==",
        "session_key": "partial_session_key",
        "zpw_sek": null,
        "login": null,
        "domains": {}
    });
    std::fs::write(&path, raw.to_string()).unwrap();

    let mut s = Session::new(
        crate::common::data_dir::AppPaths::new(dir.path().to_path_buf()),
        false,
        false,
    )
    .unwrap();
    let err = s.load_from_file(&path);
    assert!(err.is_err());
    assert!(s.login.is_none());
    assert!(s.session_key.is_none());
    assert!(s.secret_key.is_none());
    assert!(s.zpw_sek.is_none());
}

#[test]
fn device_identity_redacts_imei_in_debug_when_populated() {
    let ident = DeviceIdentity {
        imei: "sensitive-device-imei".into(),
        computer_name: "host".into(),
        known_uids: vec!["10001".into()],
    };
    let dbg = format!("{ident:?}");
    assert!(!dbg.contains("sensitive-device-imei"));
    assert!(dbg.contains("[REDACTED]"));
}
