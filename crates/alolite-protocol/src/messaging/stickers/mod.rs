mod suggest;
pub mod types;
mod wire_impl;

pub use suggest::{
    canonical_accented_vn_for_sticker, canonical_vn_sticker_queries,
    fetch_sticker_suggest_keyword_set, match_sticker_suggest_keyword, normalize_sticker_keyword,
    search_stickers_by_keyword, strip_vn_for_sticker_kw,
};
pub use types::*;

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::Read;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::crypto::encode_aes;
use crate::registry;
use crate::session::{urlencode, Session, SessionError};
use crate::wire::{
    error_text, next_client_message_id, obj, require_login, strip_group_prefix, unwrap_data,
    ErrorEnvelopeWireData, SendMessageReceipt, WireData,
};
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};

use wire_impl::{data_array, unix_now_secs};

pub const DEFAULT_SUGGEST_MAX_WORDS: u32 = 4;

const STICKER_CATE_HIDDEN_OFF: u64 = 1;
const STICKER_CATE_HIDDEN_STORE: u64 = 5;

pub async fn send_sticker(
    s: &Session,
    to_id: &str,
    sticker_id: u64,
    cate_id: u64,
    sticker_type: u32,
    is_group: bool,
) -> Result<SendMessageReceipt> {
    send_sticker_with_client_id(
        s,
        to_id,
        sticker_id,
        cate_id,
        sticker_type,
        is_group,
        next_client_message_id(),
    )
    .await
}

pub async fn send_sticker_with_client_id(
    s: &Session,
    to_id: &str,
    sticker_id: u64,
    cate_id: u64,
    sticker_type: u32,
    is_group: bool,
    now: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    let (spec, body) = if is_group {
        let clean_grid = strip_group_prefix(to_id);
        (
            registry::group::STICKER,
            obj(&[
                ("grid", json!(clean_grid)),
                ("stickerId", json!(sticker_id)),
                ("cateId", json!(cate_id)),
                ("type", json!(sticker_type)),
                ("clientId", json!(now)),
                ("imei", json!(s.imei)),
                ("zsource", json!(101)),
            ]),
        )
    } else {
        (
            registry::message::STICKER,
            obj(&[
                ("toid", json!(to_id)),
                ("stickerId", json!(sticker_id)),
                ("cateId", json!(cate_id)),
                ("type", json!(sticker_type)),
                ("clientId", json!(now)),
                ("imei", json!(s.imei)),
                ("zsource", json!(101)),
            ]),
        )
    };

    let resp = s.api_post(spec, Some(&body)).await?;
    let env = crate::wire::ErrorEnvelopeWireData::parse(&resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(SendMessageReceipt::from_wire(&resp))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OwnedPacksCache {
    fetched_at_secs: u64,
    expired_time_secs: u64,
    version: u64,
    packs: Vec<StickerPackInfo>,
}

fn builtin_onion_pack() -> StickerPackInfo {
    StickerPackInfo {
        id: 0,
        name: "Củ hành".to_string(),
        total_image: 30,
        icon_url: String::new(),
    }
}

async fn fetch_sticker_catalog_raw(s: &Session) -> Result<Vec<(StickerPackInfo, bool)>> {
    require_login(s)?;
    let key = s.session_key_bytes();
    if key.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::NotLoggedIn,
            CoreErrorReason::SessionMissingCredentials,
            "missing session key to load sticker store",
        )
        .into());
    }
    let encoded_param = urlencode(&encode_aes(key, "")?);
    let pq = format!(
        "{}?{}&params={encoded_param}",
        registry::sticker::CATEGORY_LIST_V2.path,
        s.common_params()
    );
    let resp = s
        .get_endpoint(
            registry::sticker::CATEGORY_LIST_V2.domain.service_key(),
            &pq,
        )
        .await?;
    let dec = s.maybe_decrypt(resp, key).await;
    let catalog = StickerCatalogWireData::from_value(dec.get("data").unwrap_or(&dec));

    let ex_ids: HashSet<u64> = catalog.excluded_ids();
    let data_url = catalog.data_url().or_else(|| {
        catalog
            .inline_data
            .is_none()
            .then(|| crate::endpoints::STICKER_CDN_ALL_CATE.to_string())
    });

    const MAX_STICKER_CATALOG_BYTES: usize = 32 * 1024 * 1024;
    let arr: Vec<Value> = if let Some(url) = data_url {
        if crate::ssrf::validate_public_http_url(&url).is_ok() {
            match s.http.get(&url).send().await {
                Ok(mut cdn_resp) if cdn_resp.status().is_success() => {
                    let mut raw_bytes = Vec::new();
                    let mut exceeded = false;
                    while let Ok(Some(chunk)) = cdn_resp.chunk().await {
                        if raw_bytes.len().saturating_add(chunk.len()) > MAX_STICKER_CATALOG_BYTES {
                            exceeded = true;
                            break;
                        }
                        raw_bytes.extend_from_slice(&chunk);
                    }
                    if exceeded {
                        catalog.inline_data.unwrap_or_default()
                    } else {
                        let json_text =
                            if raw_bytes.len() >= 2 && raw_bytes[0] == 0x1f && raw_bytes[1] == 0x8b
                            {
                                let mut gz = flate2::read::GzDecoder::new(&raw_bytes[..])
                                    .take((MAX_STICKER_CATALOG_BYTES + 1) as u64);
                                let mut out = Vec::new();
                                gz.read_to_end(&mut out)?;
                                if out.len() > MAX_STICKER_CATALOG_BYTES {
                                    anyhow::bail!("sticker catalog gzip exceeds size limit");
                                }
                                String::from_utf8(out)?
                            } else {
                                String::from_utf8_lossy(&raw_bytes).into_owned()
                            };
                        serde_json::from_str(&json_text)
                            .ok()
                            .or(catalog.inline_data)
                            .unwrap_or_default()
                    }
                }
                _ => catalog.inline_data.unwrap_or_default(),
            }
        } else {
            catalog.inline_data.unwrap_or_default()
        }
    } else {
        catalog.inline_data.unwrap_or_default()
    };

    let mut packs = Vec::with_capacity(arr.len());
    for item in arr {
        let pack = StickerPackWireData::from_value(&item);
        let Some(id) = pack.id() else {
            continue;
        };
        if id == 0 || ex_ids.contains(&id) {
            continue;
        }
        let name = pack.name();
        if name.is_empty() || name.to_lowercase().contains("test") {
            continue;
        }
        let store_hidden = pack.is_store_hidden();
        packs.push((
            StickerPackInfo {
                id,
                name,
                total_image: pack.total_image(),
                icon_url: pack.icon_url(),
            },
            store_hidden,
        ));
    }
    Ok(packs)
}

pub async fn fetch_sticker_store_packs(s: &Session) -> Result<Vec<StickerPackInfo>> {
    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join("store_packs.json");
    if let Ok(raw_cache) = std::fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<Vec<StickerPackInfo>>(&raw_cache) {
            if cached.len() >= 20 {
                return Ok(cached);
            }
        }
    }

    let raw = fetch_sticker_catalog_raw(s).await?;
    let mut packs: Vec<StickerPackInfo> = raw
        .into_iter()
        .filter(|(_, hidden)| !hidden)
        .map(|(pack, _)| pack)
        .collect();

    packs.sort_by_key(|p| Reverse(p.id));
    if let Ok(txt) = serde_json::to_string(&packs) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort sticker cache write"
        )]
        let _ = std::fs::write(&cache_path, txt);
    }
    Ok(packs)
}

pub async fn fetch_sticker_category_info(
    s: &Session,
    cate_id: u64,
) -> Result<Option<StickerPackInfo>> {
    if cate_id == 0 {
        return Ok(Some(builtin_onion_pack()));
    }
    require_login(s)?;
    let dec = s
        .api_get(
            registry::sticker::CATEGORY_INFO,
            Some(&json!({ "cid": cate_id })),
        )
        .await?;
    let wire = StickerPackWireData::from_value(dec.get("data").unwrap_or(&dec));
    Ok(wire.into_pack_info())
}

pub async fn fetch_owned_sticker_packs(s: &Session) -> Result<Vec<StickerPackInfo>> {
    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join("owned_packs.json");
    let now = unix_now_secs();
    let cached_fallback = std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<OwnedPacksCache>(&raw).ok());

    if let Some(ref cached) = cached_fallback {
        let ttl = cached.expired_time_secs.max(300);
        if !cached.packs.is_empty() && now.saturating_sub(cached.fetched_at_secs) < ttl {
            return Ok(cached.packs.clone());
        }
    }

    require_login(s)?;
    let dec = match s
        .api_get(
            registry::sticker::PERSONALIZED_LIST,
            Some(&json!({ "imei": s.imei })),
        )
        .await
    {
        Ok(dec) => dec,
        Err(err) => {
            if let Some(cached) = cached_fallback {
                if !cached.packs.is_empty() {
                    return Ok(cached.packs);
                }
            }
            return Err(err);
        }
    };

    let personal = PersonalizedStickerListWireData::from_value(dec.get("data").unwrap_or(&dec));
    let cate_ids = personal.cate_ids();

    let mut catalog_by_id: HashMap<u64, StickerPackInfo> = HashMap::new();
    if let Ok(raw_catalog) = fetch_sticker_catalog_raw(s).await {
        for (pack, _) in raw_catalog {
            catalog_by_id.insert(pack.id, pack);
        }
    } else if let Ok(store_packs) = fetch_sticker_store_packs(s).await {
        for pack in store_packs {
            catalog_by_id.insert(pack.id, pack);
        }
    }

    let mut resolved = Vec::with_capacity(cate_ids.len());
    let mut seen = HashSet::with_capacity(cate_ids.len());
    for cid in cate_ids {
        if !seen.insert(cid) {
            continue;
        }
        if cid == 0 {
            resolved.push(builtin_onion_pack());
            continue;
        }
        if let Some(pack) = catalog_by_id.get(&cid) {
            resolved.push(pack.clone());
            continue;
        }
        if let Ok(Some(pack)) = fetch_sticker_category_info(s, cid).await {
            resolved.push(pack);
        }
    }

    if !resolved.is_empty() {
        let entry = OwnedPacksCache {
            fetched_at_secs: now,
            expired_time_secs: personal.expired_time_secs(),
            version: personal.version(),
            packs: resolved.clone(),
        };
        if let Ok(txt) = serde_json::to_string(&entry) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort sticker cache write"
            )]
            let _ = std::fs::write(&cache_path, txt);
        }
    }
    Ok(resolved)
}

pub async fn fetch_sticker_pack_items(
    s: &Session,
    cate_id: u64,
    pack_name: &str,
) -> Result<Vec<StickerItem>> {
    if cate_id == 0 {
        return Ok((1..=30)
            .map(|id| StickerItem {
                sticker_id: id,
                cate_id: 0,
                sticker_type: 7,
                label: format!("Củ hành #{id}"),
                ..Default::default()
            })
            .collect());
    }

    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join(format!("pack_v2_{cate_id}.json"));
    if let Ok(raw_cache) = std::fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<Vec<StickerItem>>(&raw_cache) {
            if !cached.is_empty() {
                return Ok(cached);
            }
        }
    }

    require_login(s)?;
    let dec = s
        .api_get(
            registry::sticker::CATEGORY_DETAIL,
            Some(&json!({ "cid": cate_id.to_string() })),
        )
        .await?;
    let arr = data_array(&dec);

    let mut items = Vec::with_capacity(arr.len());
    for (idx, it) in arr.iter().enumerate() {
        let wire = StickerItemWireData::from_value(it);
        let Some(sid) = wire.id() else {
            continue;
        };
        items.push(wire.to_sticker_item(
            sid,
            wire.cate_id(cate_id),
            format!("{pack_name} #{}", idx + 1),
        ));
    }

    if !items.is_empty() {
        if let Ok(txt) = serde_json::to_string(&items) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort sticker cache write"
            )]
            let _ = std::fs::write(&cache_path, txt);
        }
    }
    Ok(items)
}

pub async fn fetch_sticker_detail(s: &Session, sticker_id: u64) -> Result<StickerItem> {
    let cache_dir = s.paths.stickers_cache_dir();
    let cache_path = cache_dir.join(format!("detail_{sticker_id}.json"));
    let read_path = cache_path.clone();
    if let Ok(Some(cached)) = tokio::task::spawn_blocking(move || {
        std::fs::read_to_string(&read_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<StickerItem>(&raw).ok())
            .filter(|item| item.sticker_id == sticker_id)
    })
    .await
    {
        return Ok(cached);
    }

    require_login(s)?;
    let dec = s
        .api_get(
            registry::sticker::STICKER_DETAIL,
            Some(&json!({ "sid": sticker_id })),
        )
        .await?;
    let env = ErrorEnvelopeWireData::parse(&dec);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    let payload = unwrap_data(&dec);
    let wire = StickerItemWireData::from_value(payload);
    let parsed_id = wire.id().or_else(|| wire.sticker_id());
    let sid = parsed_id.unwrap_or(sticker_id);
    let item = wire.to_sticker_item(sid, wire.cate_id_snake(), format!("Sticker #{sid}"));

    let has_descriptor = parsed_id.is_some()
        || item.sprite_url.is_some()
        || item.thumb_url.is_some()
        || item.total_frames > 0;
    if has_descriptor {
        if let Ok(txt) = serde_json::to_string(&item) {
            let write_dir = cache_dir;
            let write_path = cache_path;
            if let Err(err) = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                std::fs::create_dir_all(&write_dir)?;
                let tmp = write_path.with_extension("json.tmp");
                std::fs::write(&tmp, txt)?;
                std::fs::rename(&tmp, &write_path)?;
                Ok(())
            })
            .await
            {
                alolite_common::logger::log_error("stickers::detail_cache", &err.to_string());
            }
        }
    }
    Ok(item)
}

#[cfg(test)]
mod tests {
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

        let tmp =
            std::env::temp_dir().join(format!("alolite_owned_packs_test_{}", std::process::id()));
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
}
