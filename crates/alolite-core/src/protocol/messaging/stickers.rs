use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::common::strip_vn_diacritics;
use crate::crypto::{encode_aes, md5_hex};
use crate::protocol::registry;
use crate::protocol::session::{urlencode, Session, SessionError};
use crate::protocol::wire::{
    error_text, next_client_message_id, obj, opt_url_str, require_login, strip_group_prefix,
    unwrap_data, val_u64, ErrorEnvelopeWireData, SendMessageReceipt, WireData,
};

pub const DEFAULT_SUGGEST_MAX_WORDS: u32 = 4;

const STICKER_CATE_HIDDEN_OFF: u64 = 1;
const STICKER_CATE_HIDDEN_STORE: u64 = 5;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct StickerPackInfo {
    pub id: u64,
    pub name: String,
    pub total_image: u32,
    pub icon_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct StickerItem {
    pub sticker_id: u64,
    pub cate_id: u64,
    pub sticker_type: u32,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprite_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_url: Option<String>,
    #[serde(default)]
    pub total_frames: u32,
    #[serde(default)]
    pub duration_ms: u32,
    #[serde(default)]
    pub fkey: u32,
    #[serde(default)]
    pub ext: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StickerSuggestKeywordSet {
    pub keywords: Vec<String>,
    pub max_words: u32,
}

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
    let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(&resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(SendMessageReceipt::from_wire(&resp))
}

fn data_array(dec: &Value) -> Vec<Value> {
    dec.get("data")
        .and_then(Value::as_array)
        .or_else(|| dec.as_array())
        .cloned()
        .unwrap_or_default()
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Sticker catalog bootstrap payload (`category/list/v2`); upgrades `dataUrl` to HTTPS.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerCatalogWireData {
    #[serde(rename = "exCateIds")]
    pub ex_cate_ids: Option<Value>,
    #[serde(rename = "dataUrl")]
    pub data_url: Option<Value>,
    #[serde(rename = "data")]
    pub inline_data: Option<Vec<Value>>,
}

impl StickerCatalogWireData {
    pub fn excluded_ids(&self) -> HashSet<u64> {
        self.ex_cate_ids
            .as_ref()
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default()
    }

    pub fn data_url(&self) -> Option<String> {
        self.data_url
            .as_ref()
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| s.replace("http://", "https://"))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerPackWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "totalImage")]
    pub total_image: Option<Value>,
    #[serde(rename = "iconUrl")]
    pub icon_url: Option<Value>,
    #[serde(rename = "thumbImg")]
    pub thumb_img: Option<Value>,
    #[serde(rename = "is_hidden", alias = "isHidden")]
    pub is_hidden: Option<Value>,
}

impl StickerPackWireData {
    pub fn id(&self) -> Option<u64> {
        self.id.as_ref().and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    }

    pub fn name(&self) -> String {
        self.name
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub fn total_image(&self) -> u32 {
        self.total_image
            .as_ref()
            .and_then(Value::as_u64)
            .unwrap_or(16) as u32
    }

    pub fn icon_url(&self) -> String {
        self.icon_url
            .as_ref()
            .or(self.thumb_img.as_ref())
            .and_then(Value::as_str)
            .unwrap_or("")
            .replace("http://", "https://")
    }

    pub fn is_store_hidden(&self) -> bool {
        matches!(
            self.is_hidden.as_ref().and_then(Value::as_u64),
            Some(STICKER_CATE_HIDDEN_OFF | STICKER_CATE_HIDDEN_STORE)
        )
    }

    fn into_pack_info(self) -> Option<StickerPackInfo> {
        let id = self.id()?;
        let name = self.name();
        if name.is_empty() {
            return None;
        }
        Some(StickerPackInfo {
            id,
            name,
            total_image: self.total_image(),
            icon_url: self.icon_url(),
        })
    }
}

/// Owned sticker packs payload (`personalized/list`), preserving display order.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PersonalizedStickerListWireData {
    #[serde(rename = "sticker_cates", alias = "stickerCates")]
    pub sticker_cates: Option<Vec<Value>>,
    #[serde(rename = "version")]
    pub version: Option<Value>,
    #[serde(rename = "removeSticker")]
    pub remove_sticker: Option<Vec<Value>>,
    #[serde(rename = "expired_time")]
    pub expired_time: Option<Value>,
}

impl PersonalizedStickerListWireData {
    pub fn cate_ids(&self) -> Vec<u64> {
        let ids: Vec<u64> = self
            .sticker_cates
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .collect();
        if ids.is_empty() {
            vec![0]
        } else {
            ids
        }
    }

    pub fn version(&self) -> u64 {
        self.version.as_ref().and_then(Value::as_u64).unwrap_or(0)
    }

    pub fn removed_sticker_ids(&self) -> HashSet<u64> {
        self.remove_sticker
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|v| {
                v.get("sticker_id")
                    .or_else(|| v.get("id"))
                    .and_then(Value::as_u64)
            })
            .collect()
    }

    pub fn expired_time_secs(&self) -> u64 {
        self.expired_time
            .as_ref()
            .and_then(Value::as_u64)
            .unwrap_or(0)
    }
}

fn normalize_https_url(v: Option<&Value>) -> Option<String> {
    let raw = opt_url_str(v)?;
    if raw
        .bytes()
        .any(|b| b <= 0x1f || b == b'"' || b == b'\'' || b == b'\\' || b == b')')
    {
        return None;
    }
    if let Some(rest) = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("HTTP://"))
    {
        return Some(format!("https://{rest}"));
    }
    if raw.starts_with("https://") || raw.starts_with("HTTPS://") {
        return Some(raw.to_string());
    }
    None
}

/// Sticker entry accepting both camelCase (catalog/detail) and snake_case (suggest/search) keys.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerItemWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "stickerId")]
    pub sticker_id_camel: Option<Value>,
    #[serde(rename = "sticker_id")]
    pub sticker_id_snake: Option<Value>,
    #[serde(rename = "cateId")]
    pub cate_id_camel: Option<Value>,
    #[serde(rename = "cate_id")]
    pub cate_id_snake: Option<Value>,
    #[serde(rename = "type")]
    pub sticker_type: Option<Value>,
    #[serde(rename = "stickerSpriteUrl", alias = "sticker_sprite_url")]
    pub sticker_sprite_url: Option<Value>,
    #[serde(rename = "stickerWebpUrl", alias = "sticker_webp_url")]
    pub sticker_webp_url: Option<Value>,
    #[serde(rename = "stickerUrl", alias = "sticker_url")]
    pub sticker_url: Option<Value>,
    #[serde(rename = "totalFrames", alias = "total_frames")]
    pub total_frames: Option<Value>,
    #[serde(rename = "duration")]
    pub duration: Option<Value>,
    #[serde(rename = "fkey")]
    pub fkey: Option<Value>,
    #[serde(rename = "ext")]
    pub ext: Option<Value>,
}

impl StickerItemWireData {
    pub fn id(&self) -> Option<u64> {
        val_u64(self.id.as_ref().or(self.sticker_id_camel.as_ref()))
    }

    pub fn sticker_id(&self) -> Option<u64> {
        val_u64(
            self.sticker_id_snake
                .as_ref()
                .or(self.id.as_ref())
                .or(self.sticker_id_camel.as_ref()),
        )
    }

    pub fn cate_id(&self, default: u64) -> u64 {
        val_u64(self.cate_id_camel.as_ref().or(self.cate_id_snake.as_ref())).unwrap_or(default)
    }

    pub fn cate_id_snake(&self) -> u64 {
        val_u64(self.cate_id_snake.as_ref().or(self.cate_id_camel.as_ref())).unwrap_or(0)
    }

    pub fn sticker_type(&self) -> u32 {
        val_u64(self.sticker_type.as_ref()).unwrap_or(7) as u32
    }

    pub fn sprite_url(&self) -> Option<String> {
        normalize_https_url(self.sticker_sprite_url.as_ref())
    }

    pub fn thumb_url(&self) -> Option<String> {
        normalize_https_url(self.sticker_webp_url.as_ref())
            .or_else(|| normalize_https_url(self.sticker_url.as_ref()))
    }

    pub fn total_frames(&self) -> u32 {
        val_u64(self.total_frames.as_ref())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32
    }

    pub fn duration_ms(&self) -> u32 {
        val_u64(self.duration.as_ref())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32
    }

    pub fn fkey(&self) -> u32 {
        let total = self.total_frames();
        let raw = val_u64(self.fkey.as_ref())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        if total > 0 {
            raw.min(total.saturating_sub(1))
        } else {
            0
        }
    }

    pub fn ext(&self) -> u32 {
        val_u64(self.ext.as_ref()).unwrap_or(0).min(u32::MAX as u64) as u32
    }

    pub fn to_sticker_item(&self, sticker_id: u64, cate_id: u64, label: String) -> StickerItem {
        StickerItem {
            sticker_id,
            cate_id,
            sticker_type: self.sticker_type(),
            label,
            sprite_url: self.sprite_url(),
            thumb_url: self.thumb_url(),
            total_frames: self.total_frames(),
            duration_ms: self.duration_ms(),
            fkey: self.fkey(),
            ext: self.ext(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerKeywordsWireData {
    #[serde(rename = "keywords")]
    pub keywords: Option<Vec<Value>>,
    #[serde(rename = "word_search")]
    pub word_search: Option<Value>,
}

impl StickerKeywordsWireData {
    pub fn keyword_strings(&self) -> Vec<&str> {
        self.keywords
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .collect()
    }

    pub fn max_words(&self) -> u32 {
        self.word_search
            .as_ref()
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .filter(|&n| n > 0)
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or(DEFAULT_SUGGEST_MAX_WORDS)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerSuggestWireData {
    #[serde(rename = "sugg_sticker")]
    pub sugg_sticker: Option<Vec<Value>>,
}

impl StickerSuggestWireData {
    pub fn entries(&self) -> &[Value] {
        self.sugg_sticker.as_deref().unwrap_or_default()
    }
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

    let arr: Vec<Value> = if let Some(url) = data_url {
        match s.http.get(&url).send().await {
            Ok(cdn_resp) if cdn_resp.status().is_success() => {
                let raw_bytes = cdn_resp.bytes().await?;
                let json_text =
                    if raw_bytes.len() >= 2 && raw_bytes[0] == 0x1f && raw_bytes[1] == 0x8b {
                        let mut gz = flate2::read::GzDecoder::new(&raw_bytes[..]);
                        let mut out = String::new();
                        gz.read_to_string(&mut out)?;
                        out
                    } else {
                        String::from_utf8_lossy(&raw_bytes).into_owned()
                    };
                serde_json::from_str(&json_text)
                    .ok()
                    .or(catalog.inline_data)
                    .unwrap_or_default()
            }
            _ => catalog.inline_data.unwrap_or_default(),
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
                crate::logger::log_error("stickers::detail_cache", &err.to_string());
            }
        }
    }
    Ok(item)
}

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

pub async fn fetch_sticker_suggest_keywords(s: &Session) -> Result<Vec<String>> {
    Ok(fetch_sticker_suggest_keyword_set(s).await?.keywords)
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
            crate::common::data_dir::AppPaths::new(tmp.clone()),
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
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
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
            crate::common::data_dir::AppPaths::new(dir.path().to_path_buf()),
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
