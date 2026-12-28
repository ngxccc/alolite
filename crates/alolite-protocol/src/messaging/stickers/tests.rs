use super::*;

fn spawn_mock_http(
    responses: Vec<(u16, String)>,
) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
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
    (host, handle)
}

#[test]
fn strip_vn_and_canonical_queries_cover_diacritics_and_slang() {
    assert_eq!(strip_vn_for_sticker_kw("Xin chào"), "xin chao");
    assert_eq!(strip_vn_for_sticker_kw("Cảm ơn nhiều"), "cam on nhieu");
    assert_eq!(strip_vn_for_sticker_kw("Nguyễn Văn An"), "nguyen van an");
    assert_eq!(
        normalize_sticker_keyword("  iu\u{a0}that\u{a0}  "),
        "iu that"
    );

    let q1 = canonical_vn_sticker_queries("Mệt quá");
    assert!(q1.contains(&"mệt quá".to_string()));
    assert!(q1.contains(&"met qua".to_string()));

    let q2 = canonical_vn_sticker_queries("khoc");
    assert!(q2.contains(&"khoc".to_string()));
    assert!(q2.contains(&"khóc".to_string()));
}

#[test]
fn personalized_wire_data_parses_order_version_removed_and_fallback() {
    let parsed = PersonalizedStickerListWireData::from_value(&json!({
        "sticker_cates": [61900, 12815, 0],
        "version": 42,
        "expired_time": 3600,
        "removeSticker": [{"sticker_id": 1001}, {"sticker_id": 1002}]
    }));
    assert_eq!(parsed.cate_ids(), vec![61900, 12815, 0]);
    assert_eq!(parsed.version(), 42);
    assert_eq!(parsed.expired_time_secs(), 3600);
    assert!(parsed.removed_sticker_ids().contains(&1001));
    assert!(parsed.removed_sticker_ids().contains(&1002));

    let empty = PersonalizedStickerListWireData::from_value(&json!({}));
    assert_eq!(empty.cate_ids(), vec![0]);
}

#[test]
fn keywords_wire_data_parses_word_search_and_defaults() {
    let with_ws = StickerKeywordsWireData::from_value(&json!({
        "keywords": ["chào", "cảm ơn"],
        "word_search": 5
    }));
    assert_eq!(with_ws.max_words(), 5);
    assert_eq!(with_ws.keyword_strings(), vec!["chào", "cảm ơn"]);

    let missing = StickerKeywordsWireData::from_value(&json!({
        "keywords": ["ok"]
    }));
    assert_eq!(missing.max_words(), DEFAULT_SUGGEST_MAX_WORDS);
}

#[test]
fn match_sticker_suggest_keyword_follows_v2_rules() {
    let kws: HashSet<String> = ["xin chào", "xin chao", "cảm ơn", "cam on", "haha"]
        .into_iter()
        .map(String::from)
        .collect();

    assert_eq!(
        match_sticker_suggest_keyword("  Xin Chào  ", &kws, 4).as_deref(),
        Some("xin chào")
    );
    assert_eq!(
        match_sticker_suggest_keyword("Cảm Ơn", &kws, 4).as_deref(),
        Some("cảm ơn")
    );
    assert_eq!(
        match_sticker_suggest_keyword("cam on", &kws, 4).as_deref(),
        Some("cam on")
    );
    assert_eq!(match_sticker_suggest_keyword("#haha", &kws, 4), None);
    assert_eq!(match_sticker_suggest_keyword("haha\nline2", &kws, 4), None);
    assert_eq!(
        match_sticker_suggest_keyword("https://example.com", &kws, 4),
        None
    );
    assert_eq!(
        match_sticker_suggest_keyword("xin chào bạn rất nhiều", &kws, 4),
        None
    );
    assert_eq!(match_sticker_suggest_keyword("không khớp", &kws, 4), None);
}

#[tokio::test]
async fn fetch_owned_sticker_packs_preserves_order_and_resolves_private_pack() {
    let key = b"1234567890123456".to_vec();
    let enc = |inner: &str| {
        json!({
            "error_code": 0,
            "data": encode_aes(&key, inner).unwrap()
        })
        .to_string()
    };

    let personalized_resp = enc(
        r#"{"error_code":0,"data":{"sticker_cates":[99999,61900,0],"version":7,"expired_time":1800}}"#,
    );
    let catalog_v2_resp = enc(
        r#"{"error_code":0,"data":{"exCateIds":[],"data":[{"id":61900,"name":"Zapy","totalImage":12,"iconUrl":"http://cdn.test/61900.png"}]}}"#,
    );
    let private_detail_resp = enc(
        r#"{"error_code":0,"data":{"id":99999,"name":"Private Pack","totalImage":8,"iconUrl":"http://cdn.test/99999.png","is_hidden":6}}"#,
    );

    let (host, h) = spawn_mock_http(vec![
        (200, personalized_resp),
        (200, catalog_v2_resp),
        (200, private_detail_resp),
    ]);

    let tmp = std::env::temp_dir().join(format!("alolite_owned_packs_test_{}", std::process::id()));
    drop(std::fs::remove_dir_all(&tmp));
    let mut s = Session::new(
        alolite_common::data_dir::AppPaths::new(tmp.clone()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(crate::session::LoginInfo::default());
    s.secret_key = Some(key);
    s.domains.skip_builtin_candidates = true;
    s.domains.sticker = host;

    let packs = fetch_owned_sticker_packs(&s).await.unwrap();
    let ids: Vec<u64> = packs.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![99999, 61900, 0]);
    assert_eq!(packs[0].name, "Private Pack");
    assert_eq!(packs[0].icon_url, "https://cdn.test/99999.png");
    assert_eq!(packs[1].name, "Zapy");
    assert_eq!(packs[2].name, "Củ hành");

    let paths = h.join().unwrap();
    assert!(paths[0].starts_with("/api/message/sticker/personalized/list"));
    assert!(paths[1].starts_with("/api/message/sticker/category/list/v2"));
    assert!(paths[2].starts_with("/api/message/sticker/category/detail"));
    drop(std::fs::remove_dir_all(&tmp));
}

#[tokio::test]
async fn send_sticker_fails_over_on_404_and_decrypts() {
    let key = b"1234567890123456".to_vec();
    let ok_enc = serde_json::json!({
        "error_code": 0,
        "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{"msgId":"s-1"}}"#).unwrap()
    })
    .to_string();

    let (bad_host, bad_h) = spawn_mock_http(vec![(404, "missing".into())]);
    let (good_host, good_h) = spawn_mock_http(vec![(200, ok_enc)]);

    let mut s = Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(crate::session::LoginInfo::default());
    s.secret_key = Some(key);
    s.domains.skip_builtin_candidates = true;
    s.domains.chat = bad_host;
    s.domains
        .service_map_candidates
        .insert("chat".into(), vec![good_host]);

    let rec = send_sticker_with_client_id(&s, "u-1", 1, 2, 7, false, 12345)
        .await
        .unwrap();
    assert_eq!(rec.msg_id, "s-1");
    let _ = bad_h.join().unwrap();
    assert_eq!(good_h.join().unwrap().len(), 1);
}

#[test]
fn parses_sprite_sheet_metadata_and_clamps_fkey() {
    let wire = StickerItemWireData::from_value(&serde_json::json!({
        "id": 101001,
        "cateId": 12815,
        "type": 7,
        "stickerSpriteUrl": "http://stc-stick.zdn.vn/sprites/101001.png",
        "stickerWebpUrl": "http://stc-stick.zdn.vn/webp/101001.webp",
        "stickerUrl": "http://stc-stick.zdn.vn/png/101001.png",
        "totalFrames": "12",
        "duration": 80,
        "fkey": 99,
        "ext": 1
    }));
    let item = wire.to_sticker_item(101001, 12815, "Bé Hai #1".into());
    assert_eq!(
        item.sprite_url.as_deref(),
        Some("https://stc-stick.zdn.vn/sprites/101001.png")
    );
    assert_eq!(
        item.thumb_url.as_deref(),
        Some("https://stc-stick.zdn.vn/webp/101001.webp")
    );
    assert_eq!(item.total_frames, 12);
    assert_eq!(item.duration_ms, 80);
    assert_eq!(item.fkey, 11);
    assert_eq!(item.ext, 1);

    let legacy: StickerItem = serde_json::from_str(
        r#"{"sticker_id":98930,"cate_id":61900,"sticker_type":7,"label":"Zapy #1"}"#,
    )
    .unwrap();
    assert_eq!(legacy.sprite_url, None);
    assert_eq!(legacy.total_frames, 0);
    assert_eq!(legacy.duration_ms, 0);

    let snake_wire = StickerItemWireData::from_value(&json!({
        "sticker_id": "9001",
        "cate_id": "44",
        "sticker_sprite_url": "http://zalo-api.zadn.vn/sprite.webp",
        "sticker_url": "javascript:alert(1)",
        "total_frames": "12",
        "duration": "100",
        "fkey": "2",
        "ext": "2"
    }));
    let snake_item = snake_wire.to_sticker_item(
        snake_wire.sticker_id().unwrap(),
        snake_wire.cate_id_snake(),
        "Snake".into(),
    );
    assert_eq!(
        snake_item.sprite_url.as_deref(),
        Some("https://zalo-api.zadn.vn/sprite.webp")
    );
    assert_eq!(snake_item.thumb_url, None);
    assert_eq!(snake_item.total_frames, 12);
    assert_eq!(snake_item.duration_ms, 100);
    assert_eq!(snake_item.fkey, 2);
    assert_eq!(snake_item.ext, 2);
}

#[tokio::test]
async fn fetch_sticker_detail_rejects_error_code_without_poisoning_cache() {
    let dir = tempfile::tempdir().unwrap();
    let err_body = json!({
        "error_code": 114,
        "error_message": "invalid parameter",
        "data": ""
    })
    .to_string();
    let (host, handle) = spawn_mock_http(vec![(200, err_body)]);
    let mut s = Session::new(
        alolite_common::data_dir::AppPaths::new(dir.path().to_path_buf()),
        false,
        false,
    )
    .unwrap();
    s.login = Some(crate::session::LoginInfo::default());
    s.secret_key = Some(b"1234567890123456".to_vec());
    s.domains.skip_builtin_candidates = true;
    s.domains.sticker = host.clone();
    s.domains
        .service_map_candidates
        .insert("sticker".into(), vec![host]);

    let err = fetch_sticker_detail(&s, 77701).await.unwrap_err();
    let se = err.downcast_ref::<SessionError>().unwrap();
    assert_eq!(se.code, 114);
    assert!(!s
        .paths
        .stickers_cache_dir()
        .join("detail_77701.json")
        .exists());
    assert_eq!(handle.join().unwrap().len(), 1);
}
