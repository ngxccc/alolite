use std::collections::{HashMap, HashSet};

use anyhow::Result;
use serde_json::json;

use crate::crypto::md5_hex;
use crate::registry;
use crate::session::Session;
use crate::wire::{obj, require_login, WireData};
use alolite_common::strip_vn_diacritics;

use super::types::{
    StickerItem, StickerItemWireData, StickerKeywordsWireData, StickerSuggestKeywordSet,
    StickerSuggestWireData,
};
use super::wire_impl::data_array;

pub fn normalize_sticker_keyword(s: &str) -> String {
    s.replace('\u{a0}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn strip_vn_for_sticker_kw(s: &str) -> String {
    strip_vn_diacritics(s)
}

pub fn match_sticker_suggest_keyword(
    input: &str,
    keywords: &HashSet<String>,
    max_words: usize,
) -> Option<String> {
    if keywords.is_empty() || input.is_empty() || input.starts_with('#') || input.contains('\n') {
        return None;
    }
    let trimmed = normalize_sticker_keyword(input);
    if trimmed.is_empty() || trimmed.contains("http") {
        return None;
    }
    let word_count = trimmed.split(' ').count();
    if max_words > 0 && word_count > max_words {
        return None;
    }
    if keywords.contains(&trimmed) {
        return Some(trimmed);
    }
    let stripped = strip_vn_for_sticker_kw(&trimmed);
    if !stripped.is_empty() && keywords.contains(&stripped) {
        return Some(stripped);
    }
    None
}

pub fn canonical_accented_vn_for_sticker(stripped: &str) -> Option<&'static str> {
    match stripped {
        "nho" | "nho em" | "nho anh" | "nho qua" | "miss" | "miss u" | "miss you" => Some("nhớ"),
        "khoc" | "huhu" | "huhuhu" | "hic" | "cry" => Some("khóc"),
        "buon" | "buon qua" | "sad" | "tui than" => Some("buồn"),
        "vui" | "vui ve" | "vui qua" | "happy" => Some("vui"),
        "cuoi" | "mac cuoi" | "buon cuoi" => Some("cười"),
        "yeu" | "iu" | "yeu em" | "yeu anh" | "iu em" | "iu anh" | "love" | "love u"
        | "love you" | "tha tim" | "tim" => Some("yêu"),
        "thuong" | "thuong em" | "thuong anh" | "thuong qua" => Some("thương"),
        "gian" | "gian doi" | "doi hon" | "tuc" | "buc" | "buc minh" | "cay" | "angry" => {
            Some("giận")
        }
        "met" | "met qua" | "met moi" | "duoi" | "duoi qua" | "tired" => Some("mệt"),
        "doi" | "doi bung" | "doi qua" | "hungry" => Some("đói"),
        "an" | "an com" | "di an" => Some("ăn cơm"),
        "ca phe" | "cf" | "cafe" | "coffee" => Some("cà phê"),
        "tra sua" | "trasua" => Some("trà sữa"),
        "nhau" | "di nhau" | "bia" | "dzoo" | "dzo" => Some("nhậu"),
        "ngu" | "di ngu" | "buon ngu" | "ngu ngon" | "ngu ngon nhe" | "ngu ngon nha"
        | "good night" | "goodnight" | "gn" | "g9" => Some("ngủ"),
        "chao" | "xin chao" | "chao ban" | "chao anh" | "chao chi" | "chao em" | "he lo"
        | "helo" => Some("xin chào"),
        "cam on" | "cam on ban" | "cam on anh" | "cam on chi" | "cam on em" | "cam on nhieu"
        | "thank" | "thanks" | "thank you" | "tks" | "tkss" | "thank kiu" => Some("cảm ơn"),
        "xin loi" | "xin loi nha" | "xin loi nhe" | "sorry" | "sr" | "so ry" => Some("xin lỗi"),
        "tam biet" | "tam biet nhe" | "bye" | "byebye" | "good bye" | "goodbye" | "bibi" | "pp" => {
            Some("tạm biệt")
        }
        "chuc mung" | "happy birthday" | "hpbd" | "sinh nhat" | "cmsn" => Some("chúc mừng"),
        "tet" | "chuc mung nam moi" | "nam moi" => Some("tết"),
        "co len" | "co gang" | "fighting" => Some("cố lên"),
        "tuyet" | "tuyet voi" | "xuat sac" | "dinh" | "dinh qua" | "chuan" | "duoc" => {
            Some("tuyệt vời")
        }
        "ngai" | "ngai qua" | "ngai nhi" | "xau ho" => Some("ngại"),
        "so" | "so qua" | "scared" => Some("sợ"),
        "lanh" | "lanh qua" | "lanh khong" | "ret" | "ret qua" => Some("lạnh"),
        "nong" | "nong qua" | "nong buc" => Some("nóng"),
        "tien" | "luong" => Some("tiền"),
        "het tien" | "ngheo" | "ngheo qua" | "vi rong" => Some("hết tiền"),
        "quy" | "lay" | "xin" | "van xin" => Some("lạy"),
        "ban" | "ban qua" | "busy" => Some("bận"),
        "chan" | "chan qua" | "chan doi" | "boring" => Some("chán"),
        "cho" | "cho chut" | "cho xiu" | "doi chut" | "doi xiu" | "wait" => Some("chờ chút"),
        "di choi" | "choi" | "dao pho" => Some("đi chơi"),
        "di lam" | "lam viec" | "deadline" | "code" => Some("làm"),
        "hong" | "hong chuyen" | "ngac nhien" => Some("ngạc nhiên"),
        _ => None,
    }
}

pub fn canonical_vn_sticker_queries(keyword: &str) -> Vec<String> {
    let norm = normalize_sticker_keyword(keyword);
    if norm.is_empty() {
        return Vec::new();
    }
    let stripped = strip_vn_for_sticker_kw(&norm);
    let mut queries = vec![norm.clone()];
    if !stripped.is_empty() && stripped != norm && !queries.contains(&stripped) {
        queries.push(stripped.clone());
    }
    if let Some(accented) = canonical_accented_vn_for_sticker(&stripped) {
        let acc_s = accented.to_string();
        if !queries.contains(&acc_s) {
            queries.push(acc_s.clone());
        }
        let acc_stripped = strip_vn_for_sticker_kw(&acc_s);
        if !acc_stripped.is_empty() && !queries.contains(&acc_stripped) {
            queries.push(acc_stripped);
        }
    }
    queries.truncate(4);
    queries
}

pub async fn fetch_sticker_suggest_keyword_set(s: &Session) -> Result<StickerSuggestKeywordSet> {
    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join("suggest_keywords_v3.json");
    if let Ok(raw_cache) = std::fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<StickerSuggestKeywordSet>(&raw_cache) {
            if cached.keywords.len() >= 100 && cached.max_words > 0 {
                return Ok(cached);
            }
        }
    }
    require_login(s)?;
    let dec = s
        .api_get(
            registry::sticker::SUGGEST_KEYWORDS,
            Some(&json!({ "imei": s.imei })),
        )
        .await?;
    let mut seen = HashSet::new();
    let mut kws: Vec<String> = Vec::new();
    let wire = StickerKeywordsWireData::from_value(dec.get("data").unwrap_or(&dec));
    let max_words = wire.max_words();
    for raw_str in wire.keyword_strings() {
        let norm = normalize_sticker_keyword(raw_str);
        if norm.is_empty() || norm.starts_with("zkwd_") {
            continue;
        }
        if seen.insert(norm.clone()) {
            kws.push(norm.clone());
        }
        let stripped = strip_vn_for_sticker_kw(&norm);
        if !stripped.is_empty() && seen.insert(stripped.clone()) {
            kws.push(stripped);
        }
    }
    let result = StickerSuggestKeywordSet {
        keywords: kws,
        max_words,
    };
    if !result.keywords.is_empty() {
        if let Ok(txt) = serde_json::to_string(&result) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort sticker cache write"
            )]
            let _ = std::fs::write(&cache_path, txt);
        }
    }
    Ok(result)
}

struct ScoredStickerMatch {
    cate_id: u64,
    sticker_id: u64,
    wire: StickerItemWireData,
    score: u8,
}

async fn query_sticker_endpoints_once(s: &Session, queries: &[String]) -> Vec<ScoredStickerMatch> {
    let mut futs = Vec::with_capacity(queries.len());
    for (q_idx, q) in queries.iter().enumerate() {
        let sugg_body = obj(&[
            ("keyword", json!(q)),
            ("gif", json!(1)),
            ("guggy", json!(0)),
            ("imei", json!(s.imei)),
        ]);
        let is_primary = q_idx == 0;
        futs.push(async move {
            let Ok(dec) = s
                .api_get(registry::sticker::SUGGEST_STICKERS, Some(&sugg_body))
                .await
            else {
                return Vec::new();
            };
            let sugg = StickerSuggestWireData::from_value(dec.get("data").unwrap_or(&dec));
            sugg.entries()
                .iter()
                .filter_map(|it| {
                    let wire = StickerItemWireData::from_value(it);
                    let sid = wire.sticker_id()?;
                    Some((
                        wire.cate_id_snake(),
                        sid,
                        wire,
                        if is_primary { 3u8 } else { 2u8 },
                    ))
                })
                .collect::<Vec<_>>()
        });
    }

    let mut search_futs = Vec::with_capacity(queries.len());
    for (q_idx, q) in queries.iter().enumerate() {
        let search_body = obj(&[
            ("keyword", json!(q)),
            ("limit", json!(30)),
            ("srcType", json!(0)),
            ("imei", json!(s.imei)),
        ]);
        let is_primary = q_idx == 0;
        search_futs.push(async move {
            let Ok(dec) = s
                .api_get(registry::sticker::SEARCH, Some(&search_body))
                .await
            else {
                return Vec::new();
            };
            let arr = data_array(&dec);
            arr.into_iter()
                .filter_map(|it| {
                    let wire = StickerItemWireData::from_value(&it);
                    let sid = wire.sticker_id()?;
                    Some((
                        wire.cate_id_snake(),
                        sid,
                        wire,
                        if is_primary { 3u8 } else { 2u8 },
                    ))
                })
                .collect::<Vec<_>>()
        });
    }

    let (sugg_batches, search_batches) = tokio::join!(
        futures_util::future::join_all(futs),
        futures_util::future::join_all(search_futs)
    );

    let mut score_map: HashMap<u64, ScoredStickerMatch> = HashMap::new();
    for batch in sugg_batches.into_iter().chain(search_batches) {
        for (cid, sid, wire, weight) in batch {
            score_map
                .entry(sid)
                .and_modify(|e| {
                    e.score = e.score.saturating_add(weight);
                    if e.cate_id == 0 && cid > 0 {
                        e.cate_id = cid;
                    }
                    if e.wire.sprite_url().is_none() && wire.sprite_url().is_some() {
                        e.wire = wire.clone();
                    }
                })
                .or_insert(ScoredStickerMatch {
                    cate_id: cid,
                    sticker_id: sid,
                    wire,
                    score: weight,
                });
        }
    }

    score_map.into_values().collect()
}

pub async fn search_stickers_by_keyword(s: &Session, keyword: &str) -> Result<Vec<StickerItem>> {
    let kw = normalize_sticker_keyword(keyword);
    if kw.is_empty() {
        return Ok(Vec::new());
    }
    let cache_dir = s.paths.stickers_cache_dir();
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort sticker cache directory creation"
    )]
    let _ = std::fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join(format!("suggest_v3_{}.json", md5_hex(&kw)));
    if let Ok(raw_cache) = std::fs::read_to_string(&cache_path) {
        if let Ok(cached) = serde_json::from_str::<Vec<StickerItem>>(&raw_cache) {
            if !cached.is_empty() {
                return Ok(cached);
            }
        }
    }
    require_login(s)?;

    let queries = canonical_vn_sticker_queries(&kw);
    let mut raw_items = query_sticker_endpoints_once(s, &queries).await;

    if raw_items.is_empty() {
        let words: Vec<&str> = kw.split_whitespace().collect();
        if (2..=5).contains(&words.len()) {
            let mut fallback_phrases = Vec::new();
            if words.len() >= 3 {
                fallback_phrases.push(format!(
                    "{} {}",
                    words[words.len() - 2],
                    words[words.len() - 1]
                ));
            }
            let last_w = words[words.len() - 1];
            if last_w.chars().count() >= 2 {
                fallback_phrases.push(last_w.to_string());
            }
            for fb in fallback_phrases {
                let fb_queries = canonical_vn_sticker_queries(&fb);
                raw_items = query_sticker_endpoints_once(s, &fb_queries).await;
                if !raw_items.is_empty() {
                    break;
                }
            }
        }
    }

    const LEGACY_NON_CHAR_PACKS: &[u64] = &[
        0, 50, 10788, 11190, 11984, 11998, 12002, 12003, 12024, 12658,
    ];
    let has_modern_char = raw_items
        .iter()
        .any(|m| m.cate_id >= 10000 && !LEGACY_NON_CHAR_PACKS.contains(&m.cate_id));
    if has_modern_char {
        raw_items.retain(|m| m.cate_id >= 10000 && !LEGACY_NON_CHAR_PACKS.contains(&m.cate_id));
    }
    raw_items.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.cate_id.cmp(&a.cate_id))
    });

    let mut pack_counts: HashMap<u64, usize> = HashMap::new();
    let mut out = Vec::with_capacity(24);
    let mut deferred = Vec::new();
    for m in raw_items {
        let cnt = pack_counts.entry(m.cate_id).or_insert(0);
        if *cnt >= 2 {
            deferred.push(m);
            continue;
        }
        *cnt += 1;
        let idx = out.len() + 1;
        out.push(
            m.wire
                .to_sticker_item(m.sticker_id, m.cate_id, format!("{kw} #{idx}")),
        );
        if out.len() >= 24 {
            break;
        }
    }
    for m in deferred {
        if out.len() >= 24 {
            break;
        }
        let idx = out.len() + 1;
        out.push(
            m.wire
                .to_sticker_item(m.sticker_id, m.cate_id, format!("{kw} #{idx}")),
        );
    }

    if !out.is_empty() {
        if let Ok(txt) = serde_json::to_string(&out) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort sticker cache write"
            )]
            let _ = std::fs::write(&cache_path, txt);
        }
    }
    Ok(out)
}
