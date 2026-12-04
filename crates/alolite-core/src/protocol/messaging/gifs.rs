use std::collections::HashSet;
use std::io::Cursor;

use anyhow::{bail, Result};
use image::ImageEncoder as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::crypto::md5_hex_bytes;
use crate::protocol::registry::{self, CommandSpec};
use crate::protocol::session::{Session, SessionError};
use crate::protocol::wire::{
    error_text, field_str, next_client_message_id, obj, opt_url_str, require_login,
    strip_group_prefix, unwrap_data, val_u64, ErrorEnvelopeWireData, SendMessageReceipt, WireData,
};

pub const DEFAULT_GIF_LIMIT: u32 = 24;
const GIF_SEND_TYPE_ONLINE: u8 = 0;
const GIF_SEND_TYPE_CHUNKED: u8 = 1;
const GIF_DEFAULT_SOURCE: i32 = -1;
const GIF_CHUNK_SIZE: usize = 512_000;
pub const MAX_EXTERNAL_GIF_BYTES: usize = 15 * 1024 * 1024;
const TENOR_V2_BASE: &str = "https://tenor.googleapis.com/v2";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GifItem {
    pub id: String,
    pub url: String,
    pub thumb_url: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GifCategory {
    pub id: u64,
    pub name: String,
    pub thumb_url: String,
}

fn normalize_https_url(val: Option<&Value>) -> Option<String> {
    let raw = opt_url_str(val)?;
    if let Some(rest) = raw.strip_prefix("http://") {
        Some(format!("https://{rest}"))
    } else if raw.starts_with("https://") {
        Some(raw.to_string())
    } else {
        None
    }
}

/// True when `url` is hosted on Giphy or Zalo CDN and can be sent via online `type: 0`.
pub fn is_zalo_direct_gif_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    h == "giphy.com"
        || h.ends_with(".giphy.com")
        || h == "zdn.vn"
        || h.ends_with(".zdn.vn")
        || h == "zaloapp.com"
        || h.ends_with(".zaloapp.com")
        || h == "zalo.me"
        || h.ends_with(".zalo.me")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyVariantWireData {
    #[serde(rename = "url")]
    pub url: Option<Value>,
    #[serde(rename = "width")]
    pub width: Option<Value>,
    #[serde(rename = "height")]
    pub height: Option<Value>,
}

impl GiphyVariantWireData {
    fn url_https(&self) -> Option<String> {
        normalize_https_url(self.url.as_ref())
    }

    fn width(&self) -> Option<u32> {
        val_u64(self.width.as_ref()).and_then(|n| u32::try_from(n).ok())
    }

    fn height(&self) -> Option<u32> {
        val_u64(self.height.as_ref()).and_then(|n| u32::try_from(n).ok())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyItemWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "original")]
    pub original: Option<GiphyVariantWireData>,
    #[serde(rename = "normal")]
    pub normal: Option<GiphyVariantWireData>,
    #[serde(rename = "hd")]
    pub hd: Option<GiphyVariantWireData>,
    #[serde(rename = "preview")]
    pub preview: Option<GiphyVariantWireData>,
}

impl GiphyItemWireData {
    pub fn into_gif_item(self) -> Option<GifItem> {
        let orig_url = self
            .original
            .as_ref()
            .and_then(GiphyVariantWireData::url_https);
        let normal_url = self
            .normal
            .as_ref()
            .and_then(GiphyVariantWireData::url_https);
        let hd_url = self.hd.as_ref().and_then(GiphyVariantWireData::url_https);
        let preview_url = self
            .preview
            .as_ref()
            .and_then(GiphyVariantWireData::url_https);

        let url = orig_url
            .clone()
            .or_else(|| normal_url.clone())
            .or_else(|| hd_url.clone())?;
        let thumb_url = normal_url
            .or(preview_url)
            .or(orig_url)
            .or(hd_url)
            .unwrap_or_else(|| url.clone());
        let width = self
            .original
            .as_ref()
            .and_then(GiphyVariantWireData::width)
            .or_else(|| self.normal.as_ref().and_then(GiphyVariantWireData::width))
            .or_else(|| self.hd.as_ref().and_then(GiphyVariantWireData::width))
            .or_else(|| self.preview.as_ref().and_then(GiphyVariantWireData::width))
            .unwrap_or(0);
        let height = self
            .original
            .as_ref()
            .and_then(GiphyVariantWireData::height)
            .or_else(|| self.normal.as_ref().and_then(GiphyVariantWireData::height))
            .or_else(|| self.hd.as_ref().and_then(GiphyVariantWireData::height))
            .or_else(|| self.preview.as_ref().and_then(GiphyVariantWireData::height))
            .unwrap_or(0);
        let id = field_str(self.id.as_ref())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.clone());

        Some(GifItem {
            id,
            url,
            thumb_url,
            width,
            height,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyListWireData {
    #[serde(rename = "data_list", alias = "dataList")]
    pub data_list: Vec<GiphyItemWireData>,
}

impl GiphyListWireData {
    pub fn into_items(self) -> Vec<GifItem> {
        let mut seen = HashSet::new();
        self.data_list
            .into_iter()
            .filter_map(GiphyItemWireData::into_gif_item)
            .filter(|item| seen.insert(item.id.clone()))
            .collect()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyCategoryWireData {
    #[serde(rename = "id", alias = "cate_id")]
    pub id: Option<Value>,
    #[serde(rename = "name", alias = "title")]
    pub name: Option<Value>,
    #[serde(rename = "thumb", alias = "icon")]
    pub thumb: Option<Value>,
}

impl GiphyCategoryWireData {
    pub fn into_category(self) -> Option<GifCategory> {
        let id = val_u64(self.id.as_ref())?;
        let name = field_str(self.name.as_ref())?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let thumb_url = normalize_https_url(self.thumb.as_ref()).unwrap_or_default();
        Some(GifCategory {
            id,
            name,
            thumb_url,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyCategoryListWireData {
    #[serde(rename = "data_list", alias = "dataList")]
    pub data_list: Vec<GiphyCategoryWireData>,
}

impl GiphyCategoryListWireData {
    pub fn into_categories(self) -> Vec<GifCategory> {
        let mut seen = HashSet::new();
        self.data_list
            .into_iter()
            .filter_map(GiphyCategoryWireData::into_category)
            .filter(|c| seen.insert(c.id))
            .collect()
    }
}

fn unwrap_json_data<'a>(resp: &'a Value, buf: &'a mut Option<Value>) -> &'a Value {
    let raw = unwrap_data(resp);
    if let Some(s) = raw.as_str() {
        *buf = serde_json::from_str::<Value>(s).ok();
        buf.as_ref().unwrap_or(raw)
    } else {
        raw
    }
}

pub(crate) fn parse_giphy_list_response(resp: &Value) -> Result<Vec<GifItem>> {
    let env = ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    let mut parsed_str = None;
    let data = unwrap_json_data(resp, &mut parsed_str);
    Ok(GiphyListWireData::from_value(data).into_items())
}

pub(crate) fn parse_giphy_categories_response(resp: &Value) -> Result<Vec<GifCategory>> {
    let env = ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    let mut parsed_str = None;
    let data = unwrap_json_data(resp, &mut parsed_str);
    Ok(GiphyCategoryListWireData::from_value(data).into_categories())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct TenorMediaFormatWireData {
    url: Option<Value>,
    dims: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct TenorMediaFormatsWireData {
    gif: Option<TenorMediaFormatWireData>,
    tinygif: Option<TenorMediaFormatWireData>,
    mediumgif: Option<TenorMediaFormatWireData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct TenorResultWireData {
    id: Option<Value>,
    media_formats: Option<TenorMediaFormatsWireData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct TenorV2ResponseWireData {
    results: Vec<TenorResultWireData>,
}

pub(crate) fn parse_external_gif_response(resp: &Value) -> Vec<GifItem> {
    let parsed = TenorV2ResponseWireData::from_value(resp);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in parsed.results {
        let Some(formats) = entry.media_formats else {
            continue;
        };
        let full = formats.gif.as_ref().or(formats.mediumgif.as_ref());
        let thumb = formats
            .tinygif
            .as_ref()
            .or(formats.mediumgif.as_ref())
            .or(full);
        let Some(url) = full.and_then(|f| normalize_https_url(f.url.as_ref())) else {
            continue;
        };
        let thumb_url = thumb
            .and_then(|f| normalize_https_url(f.url.as_ref()))
            .unwrap_or_else(|| url.clone());
        let dims = full.and_then(|f| f.dims.as_deref()).unwrap_or(&[]);
        let width = dims
            .first()
            .and_then(|v| val_u64(Some(v)))
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        let height = dims
            .get(1)
            .and_then(|v| val_u64(Some(v)))
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        let raw_id = field_str(entry.id.as_ref())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| url.clone());
        let id = format!("ext_{raw_id}");
        if seen.insert(id.clone()) {
            out.push(GifItem {
                id,
                url,
                thumb_url,
                width,
                height,
            });
        }
    }
    out
}

pub(crate) fn build_send_gif_request(
    to_id: &str,
    gif: &GifItem,
    is_group: bool,
    client_id: u64,
) -> (CommandSpec, Value) {
    let thumb = if gif.thumb_url.trim().is_empty() {
        gif.url.as_str()
    } else {
        gif.thumb_url.as_str()
    };
    let client_id_str = client_id.to_string();
    if is_group {
        let clean_grid = strip_group_prefix(to_id);
        (
            registry::group::GIF,
            obj(&[
                ("thumb", json!(thumb)),
                ("width", json!(gif.width)),
                ("height", json!(gif.height)),
                ("msg", json!("")),
                ("type", json!(GIF_SEND_TYPE_ONLINE)),
                ("href", json!(gif.url)),
                ("contentId", json!(gif.id)),
                ("visibility", json!(0)),
                ("src", json!(GIF_DEFAULT_SOURCE)),
                ("ttl", json!(0)),
                ("grid", json!(clean_grid)),
                ("clientId", json!(client_id_str)),
            ]),
        )
    } else {
        (
            registry::message::GIF,
            obj(&[
                ("thumb", json!(thumb)),
                ("width", json!(gif.width)),
                ("height", json!(gif.height)),
                ("msg", json!("")),
                ("type", json!(GIF_SEND_TYPE_ONLINE)),
                ("href", json!(gif.url)),
                ("contentId", json!(gif.id)),
                ("src", json!(GIF_DEFAULT_SOURCE)),
                ("ttl", json!(0)),
                ("toid", json!(to_id)),
                ("clientId", json!(client_id_str)),
            ]),
        )
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Chunk wire payload carries all required Zalo type-1 fields"
)]
pub(crate) fn build_gif_chunk_params(
    to_id: &str,
    is_group: bool,
    client_id: u64,
    file_name: &str,
    total_size: usize,
    width: u32,
    height: u32,
    thumb_url: &str,
    checksum: &str,
    total_chunk: usize,
    chunk_id: usize,
) -> (CommandSpec, Value) {
    let client_id_str = client_id.to_string();
    if is_group {
        let clean_grid = strip_group_prefix(to_id);
        (
            registry::group::GIF,
            obj(&[
                ("clientId", json!(client_id_str)),
                ("fileName", json!(file_name)),
                ("totalSize", json!(total_size)),
                ("width", json!(width)),
                ("height", json!(height)),
                ("msg", json!("")),
                ("type", json!(GIF_SEND_TYPE_CHUNKED)),
                ("ttl", json!(0)),
                ("visibility", json!(0)),
                ("grid", json!(clean_grid)),
                ("thumb", json!(thumb_url)),
                ("checksum", json!(checksum)),
                ("totalChunk", json!(total_chunk)),
                ("chunkId", json!(chunk_id)),
            ]),
        )
    } else {
        (
            registry::message::GIF,
            obj(&[
                ("clientId", json!(client_id_str)),
                ("fileName", json!(file_name)),
                ("totalSize", json!(total_size)),
                ("width", json!(width)),
                ("height", json!(height)),
                ("msg", json!("")),
                ("type", json!(GIF_SEND_TYPE_CHUNKED)),
                ("ttl", json!(0)),
                ("toid", json!(to_id)),
                ("thumb", json!(thumb_url)),
                ("checksum", json!(checksum)),
                ("totalChunk", json!(total_chunk)),
                ("chunkId", json!(chunk_id)),
            ]),
        )
    }
}

pub(crate) fn extract_gif_thumbnail_and_dims(
    gif_bytes: &[u8],
    fallback_width: u32,
    fallback_height: u32,
) -> Result<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(gif_bytes)?;
    let width = if fallback_width > 0 {
        fallback_width
    } else {
        img.width()
    };
    let height = if fallback_height > 0 {
        fallback_height
    } else {
        img.height()
    };
    let thumb = if img.width() > 320 || img.height() > 320 {
        img.thumbnail(320, 320)
    } else {
        img
    };
    let rgb = thumb.to_rgb8();
    let mut jpeg_buf = Vec::new();
    let mut cursor = Cursor::new(&mut jpeg_buf);
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 80);
    encoder.write_image(
        rgb.as_raw(),
        rgb.width(),
        rgb.height(),
        image::ExtendedColorType::Rgb8,
    )?;
    Ok((jpeg_buf, width, height))
}

pub async fn fetch_gif_categories(
    s: &Session,
    offset: u32,
    limit: u32,
) -> Result<Vec<GifCategory>> {
    require_login(s)?;
    let effective_limit = if limit == 0 { 30 } else { limit };
    let params = obj(&[("offset", json!(offset)), ("limit", json!(effective_limit))]);
    let resp = s
        .api_get(registry::sticker::GIPHY_CATES, Some(&params))
        .await?;
    parse_giphy_categories_response(&resp)
}

pub async fn fetch_gifs_by_category(
    s: &Session,
    cate_id: u64,
    offset: u32,
    limit: u32,
) -> Result<Vec<GifItem>> {
    require_login(s)?;
    let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
    let params = obj(&[
        ("cate_id", json!(cate_id)),
        ("offset", json!(offset)),
        ("limit", json!(effective_limit)),
    ]);
    let resp = s
        .api_get(registry::sticker::GIPHY_GIFS, Some(&params))
        .await?;
    parse_giphy_list_response(&resp)
}

pub async fn fetch_trending_gifs(s: &Session, offset: u32, limit: u32) -> Result<Vec<GifItem>> {
    require_login(s)?;
    let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
    let params = obj(&[
        ("offset", json!(offset)),
        ("limit", json!(effective_limit)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s
        .api_get(registry::sticker::GIPHY_TRENDING, Some(&params))
        .await?;
    parse_giphy_list_response(&resp)
}

pub async fn search_gifs(
    s: &Session,
    keyword: &str,
    offset: u32,
    limit: u32,
) -> Result<Vec<GifItem>> {
    let trimmed = keyword.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    require_login(s)?;
    let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
    let params = obj(&[
        ("keyword", json!(trimmed)),
        ("offset", json!(offset)),
        ("limit", json!(effective_limit)),
    ]);
    let resp = s
        .api_get(registry::sticker::GIPHY_SEARCH, Some(&params))
        .await?;
    parse_giphy_list_response(&resp)
}

pub async fn fetch_external_trending_gifs(
    http: &reqwest::Client,
    api_key: &str,
    limit: u32,
) -> Result<Vec<GifItem>> {
    let key = api_key.trim();
    if key.is_empty() {
        return Ok(Vec::new());
    }
    let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
    let limit_str = effective_limit.to_string();
    let url = reqwest::Url::parse_with_params(
        &format!("{TENOR_V2_BASE}/featured"),
        &[
            ("key", key),
            ("client_key", "alolite"),
            ("media_filter", "gif,tinygif"),
            ("limit", limit_str.as_str()),
        ],
    )?;
    let resp = http.get(url).send().await?;
    if !resp.status().is_success() {
        bail!("External GIF trending HTTP {}", resp.status());
    }
    let body = resp.bytes().await?;
    let val: Value = serde_json::from_slice(&body)?;
    Ok(parse_external_gif_response(&val))
}

pub async fn search_external_gifs(
    http: &reqwest::Client,
    api_key: &str,
    keyword: &str,
    limit: u32,
) -> Result<Vec<GifItem>> {
    let key = api_key.trim();
    let trimmed = keyword.trim();
    if key.is_empty() || trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
    let limit_str = effective_limit.to_string();
    let url = reqwest::Url::parse_with_params(
        &format!("{TENOR_V2_BASE}/search"),
        &[
            ("q", trimmed),
            ("key", key),
            ("client_key", "alolite"),
            ("media_filter", "gif,tinygif"),
            ("limit", limit_str.as_str()),
        ],
    )?;
    let resp = http.get(url).send().await?;
    if !resp.status().is_success() {
        bail!("External GIF search HTTP {}", resp.status());
    }
    let body = resp.bytes().await?;
    let val: Value = serde_json::from_slice(&body)?;
    Ok(parse_external_gif_response(&val))
}

async fn upload_gif_thumb(
    s: &Session,
    thumb_jpeg: &[u8],
    client_file_id: u64,
    is_group: bool,
) -> Result<String> {
    let params = if is_group {
        obj(&[
            ("clientId", json!(client_file_id)),
            ("imei", json!(s.imei)),
            ("isGroup", json!(true)),
        ])
    } else {
        obj(&[("clientId", json!(client_file_id)), ("imei", json!(s.imei))])
    };
    let pq = registry::message::UP_THUMB.query_path(s, Some(&params))?;
    let resp = s
        .request_with_candidates(
            registry::message::UP_THUMB.domain.service_key(),
            &pq,
            |url| async move {
                s.post_multipart(&url, "fileContent", "thumb.jpg", "image/jpeg", thumb_jpeg)
                    .await
            },
        )
        .await?;
    let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
    let env = ErrorEnvelopeWireData::parse(&dec);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    let mut parsed_str = None;
    let data = unwrap_json_data(&dec, &mut parsed_str);
    normalize_https_url(data.get("url"))
        .ok_or_else(|| anyhow::anyhow!("Thumbnail upload response missing URL"))
}

pub struct UploadedGifReceipt {
    pub receipt: SendMessageReceipt,
    pub thumb_url: String,
    pub width: u32,
    pub height: u32,
}

pub async fn send_gif_bytes_chunked(
    s: &Session,
    to_id: &str,
    gif_bytes: &[u8],
    file_name: &str,
    fallback_dims: (u32, u32),
    is_group: bool,
    client_id: u64,
) -> Result<SendMessageReceipt> {
    send_gif_bytes_chunked_with_meta(
        s,
        to_id,
        gif_bytes,
        file_name,
        fallback_dims,
        is_group,
        client_id,
    )
    .await
    .map(|uploaded| uploaded.receipt)
}

pub async fn send_gif_bytes_chunked_with_meta(
    s: &Session,
    to_id: &str,
    gif_bytes: &[u8],
    file_name: &str,
    fallback_dims: (u32, u32),
    is_group: bool,
    client_id: u64,
) -> Result<UploadedGifReceipt> {
    require_login(s)?;
    if gif_bytes.is_empty() {
        bail!("GIF payload is empty");
    }
    let (thumb_jpeg, width, height) =
        extract_gif_thumbnail_and_dims(gif_bytes, fallback_dims.0, fallback_dims.1)?;
    let thumb_client_id = next_client_message_id();
    let thumb_url = upload_gif_thumb(s, &thumb_jpeg, thumb_client_id, is_group).await?;

    let checksum = md5_hex_bytes(gif_bytes);
    let chunks: Vec<&[u8]> = gif_bytes.chunks(GIF_CHUNK_SIZE).collect();
    let total_chunk = chunks.len();
    let safe_name = if file_name.trim().is_empty() {
        "animation.gif"
    } else {
        file_name.trim()
    };

    let mut final_resp = Value::Null;
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let (spec, params) = build_gif_chunk_params(
            to_id,
            is_group,
            client_id,
            safe_name,
            gif_bytes.len(),
            width,
            height,
            &thumb_url,
            &checksum,
            total_chunk,
            idx + 1,
        );
        let pq = spec.query_path(s, Some(&params))?;
        let resp = s
            .request_with_candidates(spec.domain.service_key(), &pq, |url| async move {
                s.post_multipart(&url, "chunkContent", safe_name, "image/gif", chunk)
                    .await
            })
            .await?;
        let dec = s.maybe_decrypt(resp, s.session_key_bytes()).await;
        let env = ErrorEnvelopeWireData::parse(&dec);
        if let Some(code) = env.code_opt() {
            // Intermediate chunks return error_code 220 or 1; 0 indicates completion.
            if code != 0 && code != 220 && code != 1 {
                return Err(SessionError::new(code, error_text(env.message())).into());
            }
        }
        final_resp = dec;
    }
    Ok(UploadedGifReceipt {
        receipt: SendMessageReceipt::from_wire(&final_resp),
        thumb_url,
        width,
        height,
    })
}

async fn download_external_gif_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        bail!("External GIF URL must use HTTPS");
    }
    let resp = http.get(trimmed).send().await?;
    if !resp.status().is_success() {
        bail!("External GIF download failed with HTTP {}", resp.status());
    }
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_EXTERNAL_GIF_BYTES {
            bail!("External GIF exceeds 15 MB limit");
        }
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_EXTERNAL_GIF_BYTES {
        bail!("External GIF exceeds 15 MB limit");
    }
    Ok(bytes.to_vec())
}

pub async fn send_gif(
    s: &Session,
    to_id: &str,
    gif: &GifItem,
    is_group: bool,
) -> Result<SendMessageReceipt> {
    send_gif_with_client_id(s, to_id, gif, is_group, next_client_message_id()).await
}

pub async fn send_gif_with_client_id(
    s: &Session,
    to_id: &str,
    gif: &GifItem,
    is_group: bool,
    client_id: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    if gif.url.trim().is_empty() {
        bail!("GIF URL must not be empty");
    }
    if !is_zalo_direct_gif_url(&gif.url) {
        let bytes = download_external_gif_bytes(&s.http, &gif.url).await?;
        let file_name = format!(
            "{}.gif",
            gif.id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .take(32)
                .collect::<String>()
        );
        return send_gif_bytes_chunked(
            s,
            to_id,
            &bytes,
            &file_name,
            (gif.width, gif.height),
            is_group,
            client_id,
        )
        .await;
    }

    let (spec, params) = build_send_gif_request(to_id, gif, is_group, client_id);
    // Online GIF send delivers AES-encrypted `params` in the query string with an empty POST body.
    let resp = s.api_post_query(spec, Some(&params)).await?;
    let env = ErrorEnvelopeWireData::parse(&resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(SendMessageReceipt::from_wire(&resp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::data_dir::AppPaths;
    use crate::protocol::session::LoginInfo;
    use serde_json::json;

    #[test]
    fn parse_giphy_list_extracts_items_and_upgrades_http_prefix_when_valid() {
        let fixture = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": {
                "data_list": [
                    {
                        "id": "gif_cat_01",
                        "original": {
                            "url": "http://media.giphy.com/media/cat01/giphy.gif?ref=http://example.com",
                            "width": 480,
                            "height": 270
                        },
                        "normal": {
                            "url": "http://media.giphy.com/media/cat01/200w.gif",
                            "width": 200,
                            "height": 112
                        }
                    },
                    {
                        "id": "gif_cat_01",
                        "original": {
                            "url": "https://media.giphy.com/media/cat01/dup.gif"
                        }
                    },
                    {
                        "id": "gif_dog_02",
                        "original": {
                            "url": "https://media.giphy.com/media/dog02/giphy.gif",
                            "width": "320",
                            "height": "240"
                        },
                        "preview": {
                            "url": "https://media.giphy.com/media/dog02/preview.gif"
                        }
                    }
                ]
            }
        });

        let items = parse_giphy_list_response(&fixture).expect("fixture should parse");
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0],
            GifItem {
                id: "gif_cat_01".into(),
                url: "https://media.giphy.com/media/cat01/giphy.gif?ref=http://example.com".into(),
                thumb_url: "https://media.giphy.com/media/cat01/200w.gif".into(),
                width: 480,
                height: 270,
            }
        );
        assert_eq!(
            items[1],
            GifItem {
                id: "gif_dog_02".into(),
                url: "https://media.giphy.com/media/dog02/giphy.gif".into(),
                thumb_url: "https://media.giphy.com/media/dog02/preview.gif".into(),
                width: 320,
                height: 240,
            }
        );
    }

    #[test]
    fn parse_giphy_list_rejects_unsafe_schemes_and_handles_double_encoded_data_when_nested() {
        let inner = json!({
            "data_list": [
                { "id": "broken_empty" },
                {
                    "id": "unsafe_js",
                    "original": { "url": "javascript:alert(1)" }
                },
                {
                    "id": "unsafe_data",
                    "original": { "url": "data:image/gif;base64,R0lGODlh" }
                },
                {
                    "id": 9981,
                    "hd": {
                        "url": "https://media.giphy.com/media/9981/hd.gif",
                        "width": 640,
                        "height": 480
                    }
                }
            ]
        });
        let fixture = json!({
            "error_code": 0,
            "data": inner.to_string()
        });

        let items =
            parse_giphy_list_response(&fixture).expect("double-encoded fixture should parse");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "9981");
        assert_eq!(items[0].url, "https://media.giphy.com/media/9981/hd.gif");
        assert_eq!(
            items[0].thumb_url,
            "https://media.giphy.com/media/9981/hd.gif"
        );
        assert_eq!(items[0].width, 640);
        assert_eq!(items[0].height, 480);
    }

    #[test]
    fn parse_giphy_categories_deduplicates_and_skips_nameless_when_valid() {
        let fixture = json!({
            "error_code": 0,
            "data": {
                "data_list": [
                    { "id": 1, "name": "Hài hước", "thumb": "http://cdn.zdn.vn/c1.png" },
                    { "id": 1, "name": "Duplicate", "thumb": "https://cdn.zdn.vn/c1.png" },
                    { "id": 2, "title": "Cảm xúc", "icon": "https://cdn.zdn.vn/c2.png" },
                    { "id": 3, "name": "   " }
                ]
            }
        });
        let cates = parse_giphy_categories_response(&fixture).expect("categories should parse");
        assert_eq!(cates.len(), 2);
        assert_eq!(cates[0].id, 1);
        assert_eq!(cates[0].name, "Hài hước");
        assert_eq!(cates[0].thumb_url, "https://cdn.zdn.vn/c1.png");
        assert_eq!(cates[1].id, 2);
        assert_eq!(cates[1].name, "Cảm xúc");
    }

    #[test]
    fn parse_external_gif_response_extracts_https_items_and_dims_when_valid() {
        let fixture = json!({
            "results": [
                {
                    "id": "1234567890",
                    "media_formats": {
                        "gif": {
                            "url": "https://media.tenor.com/abc/tenor.gif",
                            "dims": [498, 280]
                        },
                        "tinygif": {
                            "url": "https://media.tenor.com/abc/tiny.gif",
                            "dims": [220, 124]
                        }
                    }
                },
                {
                    "id": "bad_scheme",
                    "media_formats": {
                        "gif": { "url": "javascript:alert(1)" }
                    }
                }
            ]
        });
        let items = parse_external_gif_response(&fixture);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "ext_1234567890");
        assert_eq!(items[0].url, "https://media.tenor.com/abc/tenor.gif");
        assert_eq!(items[0].thumb_url, "https://media.tenor.com/abc/tiny.gif");
        assert_eq!(items[0].width, 498);
        assert_eq!(items[0].height, 280);
    }

    #[test]
    fn is_zalo_direct_gif_url_distinguishes_native_and_external_hosts() {
        assert!(is_zalo_direct_gif_url(
            "https://media.giphy.com/media/abc/giphy.gif"
        ));
        assert!(is_zalo_direct_gif_url(
            "https://f10-zpg-r.zdn.vn/123/test.gif"
        ));
        assert!(!is_zalo_direct_gif_url(
            "https://media.tenor.com/abc/tenor.gif"
        ));
        assert!(!is_zalo_direct_gif_url("https://i.imgur.com/cat.gif"));
        assert!(!is_zalo_direct_gif_url("javascript:alert(1)"));
    }

    #[test]
    fn parse_giphy_list_returns_error_when_server_code_is_nonzero() {
        let fixture = json!({
            "error_code": 216,
            "error_message": "Rate limited"
        });
        let err = parse_giphy_list_response(&fixture).expect_err("non-zero code must fail");
        assert!(err.to_string().contains("216"));
    }

    #[test]
    fn build_send_gif_request_matches_wire_contract_when_direct_thread() {
        let gif = GifItem {
            id: "giphy_abc".into(),
            url: "https://media.giphy.com/media/abc/giphy.gif".into(),
            thumb_url: "https://media.giphy.com/media/abc/200w.gif".into(),
            width: 480,
            height: 360,
        };
        let (spec, body) = build_send_gif_request("123456789", &gif, false, 1_731_215_400_123);

        assert_eq!(spec, registry::message::GIF);
        assert_eq!(body["toid"], "123456789");
        assert!(body.get("grid").is_none());
        assert!(body.get("visibility").is_none());
        assert!(body.get("imei").is_none());
        assert_eq!(body["type"], 0);
        assert_eq!(body["msg"], "");
        assert_eq!(body["href"], gif.url);
        assert_eq!(body["thumb"], gif.thumb_url);
        assert_eq!(body["width"], 480);
        assert_eq!(body["height"], 360);
        assert_eq!(body["contentId"], "giphy_abc");
        assert_eq!(body["src"], -1);
        assert_eq!(body["ttl"], 0);
        assert_eq!(body["clientId"], "1731215400123");
    }

    #[test]
    fn build_send_gif_request_strips_prefix_and_sets_visibility_when_group_thread() {
        let gif = GifItem {
            id: "giphy_xyz".into(),
            url: "https://media.giphy.com/media/xyz/giphy.gif".into(),
            thumb_url: String::new(),
            width: 300,
            height: 200,
        };
        let (spec, body) = build_send_gif_request("g987654321", &gif, true, 1_731_215_400_999);

        assert_eq!(spec, registry::group::GIF);
        assert_eq!(body["grid"], "987654321");
        assert!(body.get("toid").is_none());
        assert_eq!(body["visibility"], 0);
        assert_eq!(body["ttl"], 0);
        assert_eq!(body["thumb"], gif.url);
        assert_eq!(body["clientId"], "1731215400999");
    }

    #[test]
    fn build_gif_chunk_params_encodes_type_1_for_direct_and_group_threads() {
        let (spec_dm, dm) = build_gif_chunk_params(
            "12345",
            false,
            1_731_215_400_111,
            "cat.gif",
            120_000,
            320,
            240,
            "https://f.zdn.vn/thumb.jpg",
            "deadbeef",
            1,
            1,
        );
        assert_eq!(spec_dm, registry::message::GIF);
        assert_eq!(dm["type"], 1);
        assert_eq!(dm["toid"], "12345");
        assert_eq!(dm["totalSize"], 120_000);
        assert_eq!(dm["totalChunk"], 1);
        assert_eq!(dm["chunkId"], 1);
        assert_eq!(dm["checksum"], "deadbeef");
        assert_eq!(dm["thumb"], "https://f.zdn.vn/thumb.jpg");

        let (spec_grp, grp) = build_gif_chunk_params(
            "g99999",
            true,
            1_731_215_400_222,
            "cat.gif",
            600_000,
            320,
            240,
            "https://f.zdn.vn/thumb.jpg",
            "deadbeef",
            2,
            2,
        );
        assert_eq!(spec_grp, registry::group::GIF);
        assert_eq!(grp["grid"], "99999");
        assert_eq!(grp["visibility"], 0);
        assert_eq!(grp["chunkId"], 2);
        assert_eq!(grp["totalChunk"], 2);
    }

    #[test]
    fn extract_gif_thumbnail_and_dims_decodes_minimal_gif_when_valid() {
        // Minimal valid 1x1 GIF89a image.
        const MINIMAL_GIF: &[u8] = &[
            0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0xff,
            0xff, 0xff, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00,
            0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
        ];
        let (jpeg, w, h) = extract_gif_thumbnail_and_dims(MINIMAL_GIF, 0, 0).unwrap();
        assert_eq!((w, h), (1, 1));
        assert!(jpeg.starts_with(&[0xff, 0xd8]));
    }

    #[tokio::test]
    async fn search_gifs_returns_empty_without_network_when_keyword_is_blank() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new(AppPaths::new(dir.path()), false, false).unwrap();
        let items = search_gifs(&session, "   ", 0, 0).await.unwrap();
        assert!(items.is_empty());
    }

    #[tokio::test]
    async fn send_gif_rejects_empty_url_when_authenticated() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(AppPaths::new(dir.path()), false, false).unwrap();
        session.zpw_sek = Some("sek_test".into());
        session.secret_key = Some(vec![7u8; 32]);
        session.login = Some(LoginInfo {
            uin: "1001".into(),
            display_name: "Test".into(),
            zpw_sek: "sek_test".into(),
            zpw_enk: String::new(),
            send2me_id: String::new(),
            avatar: String::new(),
        });
        let empty_gif = GifItem {
            id: "empty".into(),
            url: "   ".into(),
            thumb_url: String::new(),
            width: 0,
            height: 0,
        };
        let err = send_gif_with_client_id(&session, "12345", &empty_gif, false, 1001)
            .await
            .expect_err("empty gif url must be rejected");
        assert!(err.to_string().contains("GIF URL"));
    }
}
