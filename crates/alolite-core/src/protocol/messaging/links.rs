use std::collections::VecDeque;

use crate::protocol::wire::{
    obj, opt_str, require_login, strip_group_prefix, unwrap_data, ErrorEnvelopeWireData,
    SendMessageReceipt, WireData,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::model::{serialize_mention_info, OutgoingMention};
use super::send::{send_group_message_with_mentions, send_message_with_client_id};
use crate::protocol::registry;
use crate::protocol::session::Session;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct LinkMetadata {
    pub url: String,
    pub title: String,
    pub desc: String,
    pub thumb: String,
    pub src: String,
}

pub fn extract_first_url(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let pos = trimmed
        .find("https://")
        .or_else(|| trimmed.find("http://"))?;
    let after = trimmed.get(pos..)?;
    let url = after
        .split(char::is_whitespace)
        .next()
        .unwrap_or(after)
        .trim_end_matches([')', ']', ',', ';']);
    (url.len() >= 10).then(|| url.to_string())
}

fn unescape_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

fn extract_meta_attr(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    for pat in [
        format!("{attr_name}=\""),
        format!("{attr_name}='"),
        format!("{attr_name} = \""),
    ] {
        if let Some(idx) = lower.find(&pat) {
            let quote_char = pat.chars().last().unwrap_or('"');
            if let Some(rest) = tag.get(idx + pat.len()..) {
                if let Some(end) = rest.find(quote_char) {
                    if let Some(raw_val) = rest.get(..end) {
                        let val = unescape_html_entities(raw_val);
                        if !val.is_empty() {
                            return Some(val);
                        }
                    }
                }
            }
        }
    }
    None
}

fn is_binary_document_or_media_url(url: &str) -> bool {
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    let lower = without_query.to_ascii_lowercase();
    const BIN_EXTS: &[&str] = &[
        ".docx", ".doc", ".xlsx", ".xls", ".pptx", ".ppt", ".pdf", ".zip", ".rar", ".7z", ".tar",
        ".gz", ".xz", ".apk", ".ipa", ".dmg", ".exe", ".msi", ".bin", ".crypt", ".db", ".sqlite",
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".jxl", ".mp4", ".mov", ".mkv", ".mp3", ".m4a",
        ".wav", ".aac", ".ogg",
    ];
    BIN_EXTS.iter().any(|ext| lower.ends_with(ext))
        || lower.contains("trans-bin.zaloapp.com")
        || lower.contains("/dl/file/")
}

fn looks_like_binary_payload(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"%PDF-")
        || bytes.starts_with(b"\x89PNG")
        || bytes.starts_with(b"\xFF\xD8\xFF")
        || bytes.starts_with(b"GIF8")
        || bytes.starts_with(b"Rar!")
        || bytes.starts_with(b"7z\xBC\xAF")
        || bytes.starts_with(b"\x1F\x8B")
        || bytes.starts_with(b"\xFD7zXZ\0")
        || bytes.starts_with(b"SQLite format 3\0")
    {
        return true;
    }
    let head = &bytes[..bytes.len().min(512)];
    !head.starts_with(b"\xFF\xFE") && !head.starts_with(b"\xFE\xFF") && head.contains(&0)
}

fn parse_opengraph_html_bytes(url: &str, raw_bytes: &[u8]) -> Option<LinkMetadata> {
    if raw_bytes.is_empty() || looks_like_binary_payload(raw_bytes) {
        return None;
    }
    let take_len = raw_bytes.len().min(131_072);
    let html = String::from_utf8_lossy(&raw_bytes[..take_len]);

    let mut og_title = String::new();
    let mut og_desc = String::new();
    let mut og_thumb = String::new();
    let mut og_site = String::new();

    let mut cursor = html.as_ref();
    while let Some(start) = cursor.find('<') {
        let Some(after) = cursor.get(start..) else {
            break;
        };
        let Some(end) = after.find('>') else {
            break;
        };
        let Some(tag) = after.get(..=end) else {
            break;
        };
        cursor = after.get(end + 1..).unwrap_or("");

        let tag_bytes = tag.as_bytes();
        let is_meta_tag = tag_bytes
            .get(1..5)
            .is_some_and(|b| b.eq_ignore_ascii_case(b"meta"))
            && tag_bytes
                .get(5)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'/');
        let is_title_tag = tag_bytes
            .get(1..6)
            .is_some_and(|b| b.eq_ignore_ascii_case(b"title"))
            && tag_bytes
                .get(6)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>');

        if is_meta_tag {
            let key = extract_meta_attr(tag, "property")
                .or_else(|| extract_meta_attr(tag, "name"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let Some(content) = extract_meta_attr(tag, "content") else {
                continue;
            };
            match key.as_str() {
                "og:title" | "twitter:title" | "lark:url:video_title" if og_title.is_empty() => {
                    og_title = content;
                }
                "og:description" | "twitter:description" | "description" if og_desc.is_empty() => {
                    og_desc = content;
                }
                "og:image" | "twitter:image" | "lark:url:video_cover_image_url"
                    if og_thumb.is_empty() && content.starts_with("http") =>
                {
                    og_thumb = content;
                }
                "og:site_name" if og_site.is_empty() => {
                    og_site = content;
                }
                _ => {}
            }
        } else if og_title.is_empty() && is_title_tag {
            if let Some(close) = cursor.find("</") {
                if let Some(raw_slice) = cursor.get(..close) {
                    let raw_t = unescape_html_entities(raw_slice);
                    if !raw_t.is_empty() {
                        og_title = raw_t;
                    }
                }
            }
        }
    }

    let domain = url
        .split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or("Liên kết")
        .to_string();
    Some(LinkMetadata {
        url: url.to_string(),
        title: og_title,
        desc: og_desc,
        thumb: og_thumb,
        src: if !og_site.is_empty() { og_site } else { domain },
    })
}

const MAX_OPENGRAPH_HTML_BYTES: usize = 128 * 1024;

fn shared_opengraph_client() -> Option<&'static reqwest::Client> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::services::media_pipeline::build_ssrf_safe_client(
                Some(std::time::Duration::from_millis(3800)),
                5,
            )
            .ok()
        })
        .as_ref()
}

pub async fn scrape_opengraph_metadata(url: &str) -> Option<LinkMetadata> {
    if is_binary_document_or_media_url(url) {
        return None;
    }
    if crate::services::media_pipeline::validate_media_url(url).is_err() {
        return None;
    }
    let client = shared_opengraph_client()?;
    let mut resp = client
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (compatible; Discordbot/2.0; +https://discordapp.com)",
        )
        .header("Accept-Language", "vi-VN,vi;q=0.9,en-US;q=0.8")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(ct) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    {
        let ct_lower = ct.to_ascii_lowercase();
        if !ct_lower.contains("text/html") && !ct_lower.contains("application/xhtml") {
            return None;
        }
    }
    let mut bytes = Vec::with_capacity(MAX_OPENGRAPH_HTML_BYTES.min(16 * 1024));
    while bytes.len() < MAX_OPENGRAPH_HTML_BYTES {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let remaining = MAX_OPENGRAPH_HTML_BYTES - bytes.len();
                bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    parse_opengraph_html_bytes(url, &bytes)
}

fn is_placeholder_zalo_thumb(thumb: &str) -> bool {
    thumb.is_empty()
        || thumb.contains("feed_thumb_link")
        || thumb.contains("im_parselink")
        || thumb.contains("aHR0cHM6Ly9yZXMtemFsby56YWRuLnZuL3VwbG9hZC9tZWRpYS8yMDE5LzEwLzE1L2ZlZWRfdGh1bWJfbGlua19fMV9fMTU3MTEzMzEyMjc3OF85Mzc4MC5wbmc=")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkMetaWireData {
    #[serde(rename = "title")]
    pub title: Option<Value>,
    #[serde(rename = "desc")]
    pub desc: Option<Value>,
    #[serde(rename = "thumb")]
    pub thumb: Option<Value>,
    #[serde(rename = "src")]
    pub src: Option<Value>,
}

impl LinkMetaWireData {
    pub fn title(&self) -> Option<&str> {
        opt_str(self.title.as_ref()).map(str::trim)
    }

    pub fn desc(&self) -> Option<&str> {
        opt_str(self.desc.as_ref()).map(str::trim)
    }

    pub fn thumb(&self) -> Option<&str> {
        opt_str(self.thumb.as_ref()).map(str::trim)
    }

    pub fn src(&self) -> Option<&str> {
        opt_str(self.src.as_ref()).map(str::trim)
    }
}

/// Resolve link metadata via `/api/message/parselink`, falling back to OpenGraph scraping and domain title.
pub async fn parse_link_metadata(s: &Session, raw_url: &str) -> Result<LinkMetadata> {
    let url = raw_url.trim().to_string();
    let domain = url
        .split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or("Liên kết")
        .to_string();
    let mut meta = LinkMetadata {
        url: url.clone(),
        title: String::new(),
        desc: String::new(),
        thumb: String::new(),
        src: domain.clone(),
    };

    if s.login.is_some() {
        let body = obj(&[
            ("link", json!(url)),
            ("version", json!(1)),
            ("imei", json!(s.imei)),
        ]);
        if let Ok(dec) = s.api_get(registry::message::PARSE_LINK, Some(&body)).await {
            let d = LinkMetaWireData::from_value(unwrap_data(&dec));
            if let Some(t) = d.title() {
                let clean = unescape_html_entities(t);
                if !clean.is_empty() && clean != url {
                    meta.title = clean;
                }
            }
            if let Some(ds) = d.desc() {
                let clean = unescape_html_entities(ds);
                if !clean.is_empty() && clean != url {
                    meta.desc = clean;
                }
            }
            if let Some(th) = d.thumb() {
                if !is_placeholder_zalo_thumb(th) {
                    meta.thumb = th.to_string();
                }
            }
            if let Some(sr) = d.src() {
                if !sr.is_empty() {
                    meta.src = sr.to_string();
                }
            }
        }
    }

    if meta.title.is_empty() || meta.thumb.is_empty() || meta.desc.is_empty() {
        if let Some(og) = scrape_opengraph_metadata(&url).await {
            if meta.title.is_empty() && !og.title.is_empty() {
                meta.title = og.title;
            }
            if meta.desc.is_empty() && !og.desc.is_empty() {
                meta.desc = og.desc;
            }
            if meta.thumb.is_empty() && !og.thumb.is_empty() {
                meta.thumb = og.thumb;
            }
            if (meta.src.is_empty() || meta.src == domain) && !og.src.is_empty() {
                meta.src = og.src;
            }
        }
    }

    if meta.title.is_empty() {
        meta.title = domain;
    }
    Ok(meta)
}

/// Send a rich link message preserving `clientId`, falling back to plain text on failure.
pub async fn send_link_message_with_client_id(
    s: &Session,
    to_id: &str,
    text: &str,
    meta: &LinkMetadata,
    is_group: bool,
    now: u64,
) -> Result<SendMessageReceipt> {
    send_link_message_with_mentions(s, to_id, text, meta, is_group, &[], now).await
}

pub async fn send_link_message_with_mentions(
    s: &Session,
    to_id: &str,
    text: &str,
    meta: &LinkMetadata,
    is_group: bool,
    mentions: &[OutgoingMention],
    now: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    let msg_str = if text.trim().is_empty() {
        meta.url.as_str()
    } else {
        text.trim()
    };
    let title_str = if meta.title.trim().is_empty() {
        meta.url.as_str()
    } else {
        meta.title.trim()
    };
    let media_json = json!({
        "type": 0,
        "count": 0,
        "mediaTitle": "",
        "artist": "",
        "streamUrl": "",
        "stream_icon": ""
    })
    .to_string();

    let res: Result<Value> = async {
        if is_group {
            let clean_grid = strip_group_prefix(to_id);
            let body = obj(&[
                ("grid", json!(clean_grid)),
                ("msg", json!(msg_str)),
                ("href", json!(meta.url)),
                ("src", json!(meta.src)),
                ("title", json!(title_str)),
                ("desc", json!(meta.desc)),
                ("thumb", json!(meta.thumb)),
                ("type", json!(0)),
                ("media", json!(media_json)),
                ("clientId", json!(now)),
                (
                    "mentionInfo",
                    json!(serialize_mention_info(mentions).unwrap_or_else(|| "[]".to_string())),
                ),
                ("language", json!("vi")),
                ("ttl", json!(0)),
                ("imei", json!(s.imei)),
            ]);
            let dec = s.api_post(registry::group::SEND_LINK, Some(&body)).await?;
            if dec.get("error_code").and_then(Value::as_i64).unwrap_or(0) != 0 {
                anyhow::bail!("sendlink group error");
            }
            Ok(dec)
        } else {
            let body = obj(&[
                ("toId", json!(to_id)),
                ("msg", json!(msg_str)),
                ("href", json!(meta.url)),
                ("src", json!(meta.src)),
                ("title", json!(title_str)),
                ("desc", json!(meta.desc)),
                ("thumb", json!(meta.thumb)),
                ("type", json!(0)),
                ("media", json!(media_json)),
                ("clientId", json!(now)),
                ("mentionInfo", json!("")),
                ("language", json!("vi")),
                ("ttl", json!(0)),
                ("imei", json!(s.imei)),
            ]);
            let dec = s.api_post(registry::message::LINK, Some(&body)).await?;
            if dec.get("error_code").and_then(Value::as_i64).unwrap_or(0) != 0 {
                anyhow::bail!("sendlink error");
            }
            Ok(dec)
        }
    }
    .await;

    match res {
        Ok(v) => Ok(SendMessageReceipt::from_wire(&v)),
        Err(_) => {
            if is_group {
                send_group_message_with_mentions(s, to_id, msg_str, mentions, now).await
            } else {
                send_message_with_client_id(s, to_id, msg_str, now).await
            }
        }
    }
}

pub const SCAN_URL_CACHE_CAPACITY: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum UrlSafetyVerdict {
    Safe,
    Unsafe,
    InvalidScheme,
    FallbackOpen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct UrlSafetyCheckResult {
    pub url: String,
    pub verdict: UrlSafetyVerdict,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanUrlWireData {
    #[serde(rename = "isSafe", alias = "is_safe")]
    pub is_safe: Option<Value>,
}

impl ScanUrlWireData {
    pub fn is_safe(&self) -> Option<bool> {
        match self.is_safe.as_ref()? {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => n.as_i64().map(|v| v != 0),
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }
}

pub fn normalize_scan_url(raw_url: &str) -> String {
    raw_url.trim().to_lowercase()
}

/// Only `http` and `https` URLs with a non-empty host are eligible for `scanURL` and external open.
pub fn is_valid_open_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    match reqwest::Url::parse(trimmed) {
        Ok(parsed) => matches!(parsed.scheme(), "http" | "https") && parsed.has_host(),
        Err(_) => false,
    }
}

pub fn parse_scan_url_response(dec: &Value) -> Result<bool> {
    let env = ErrorEnvelopeWireData::from_value(dec);
    if env.code() != 0 {
        let msg = if env.message().is_empty() {
            "scanURL error"
        } else {
            env.message()
        };
        anyhow::bail!("scanURL failed (error_code={}): {msg}", env.code());
    }
    let data = ScanUrlWireData::from_value(unwrap_data(dec));
    data.is_safe()
        .ok_or_else(|| anyhow::anyhow!("scanURL response missing isSafe field"))
}

/// Query Zalo's `scanURL` endpoint (`commandId = 12400`) for a single normalized URL.
pub async fn scan_url(s: &Session, raw_url: &str) -> Result<bool> {
    require_login(s)?;
    let normalized = normalize_scan_url(raw_url);
    let body = obj(&[("url", json!(normalized))]);
    let dec = s.api_post(registry::message::SCAN_URL, Some(&body)).await?;
    parse_scan_url_response(&dec)
}

#[derive(Debug, Clone)]
pub struct UrlSafetyCache {
    capacity: usize,
    entries: VecDeque<(String, bool)>,
}

impl UrlSafetyCache {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: VecDeque::with_capacity(cap),
        }
    }

    pub fn get(&mut self, normalized_url: &str) -> Option<bool> {
        let pos = self
            .entries
            .iter()
            .position(|(key, _)| key == normalized_url)?;
        let entry = self.entries.remove(pos)?;
        let verdict = entry.1;
        self.entries.push_back(entry);
        Some(verdict)
    }

    pub fn insert(&mut self, normalized_url: String, is_safe: bool) {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|(key, _)| key == &normalized_url)
        {
            self.entries.remove(pos);
        } else if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((normalized_url, is_safe));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_opengraph_html_bytes_handles_docx_zip_and_multibyte_tags_without_panic() {
        let malformed_html = b"<\xff\xfe[\n\xff!0p>_rels/.rels><\xff\xfe!title>Xin ch\xc3\xa0o</title><meta property=\"og:title\" content=\"B\xc3\xa1o c\xc3\xa1o Q4\">";
        let parsed = parse_opengraph_html_bytes("https://example.com/view", malformed_html)
            .expect("must parse without char-boundary panic");
        assert_eq!(parsed.title, "Báo cáo Q4");

        let docx_zip = b"PK\x03\x04\x14\x00\x06\x00<\xff\xfe[\n_rels/.rels>";
        assert!(parse_opengraph_html_bytes("https://f.zalo.me/doc", docx_zip).is_none());
        assert!(is_binary_document_or_media_url(
            "https://f10-zpc.zdn.vn/dl/file/bao_cao.docx?token=123"
        ));
    }

    #[test]
    fn shared_opengraph_client_reuses_single_instance() {
        let first = shared_opengraph_client().expect("shared client builds");
        let second = shared_opengraph_client().expect("shared client reuses");
        assert!(std::ptr::eq(first, second));
    }

    #[test]
    fn normalize_scan_url_trims_and_lowercases() {
        assert_eq!(
            normalize_scan_url("  HTTPS://Example.COM/Path?A=1  "),
            "https://example.com/path?a=1"
        );
    }

    #[test]
    fn is_valid_open_url_accepts_http_https_and_rejects_unsafe_schemes() {
        assert!(is_valid_open_url("https://example.com/path?x=1"));
        assert!(is_valid_open_url("  http://localhost:8080/test  "));
        assert!(!is_valid_open_url(""));
        assert!(!is_valid_open_url("javascript:alert(1)"));
        assert!(!is_valid_open_url("file:///etc/passwd"));
        assert!(!is_valid_open_url(
            "data:text/html,<script>alert(1)</script>"
        ));
        assert!(!is_valid_open_url("ftp://example.com/file"));
        assert!(!is_valid_open_url("https://"));
        assert!(!is_valid_open_url("not a url"));
    }

    #[test]
    fn parse_scan_url_response_handles_safe_unsafe_and_errors() {
        let safe = json!({ "error_code": 0, "data": { "isSafe": true } });
        assert!(parse_scan_url_response(&safe).unwrap());

        let unsafe_resp = json!({ "error_code": 0, "data": { "isSafe": false } });
        assert!(!parse_scan_url_response(&unsafe_resp).unwrap());

        let numeric_false = json!({ "error_code": 0, "data": { "isSafe": 0 } });
        assert!(!parse_scan_url_response(&numeric_false).unwrap());

        let server_err = json!({ "error_code": 500, "error_message": "internal" });
        assert!(parse_scan_url_response(&server_err).is_err());

        let missing_field = json!({ "error_code": 0, "data": {} });
        assert!(parse_scan_url_response(&missing_field).is_err());
    }

    #[test]
    fn url_safety_cache_evicts_least_recently_used_entry() {
        let mut cache = UrlSafetyCache::new(2);
        cache.insert("https://a.example".into(), true);
        cache.insert("https://b.example".into(), false);
        assert_eq!(cache.len(), 2);

        // Touch `a` so `b` becomes the least recently used entry.
        assert_eq!(cache.get("https://a.example"), Some(true));
        cache.insert("https://c.example".into(), true);

        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get("https://b.example"), None);
        assert_eq!(cache.get("https://a.example"), Some(true));
        assert_eq!(cache.get("https://c.example"), Some(true));
    }
}
