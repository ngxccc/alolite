use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::session::Session;
use crate::wire::{field_str, opt_str, opt_url, WireData};

mod send;

pub use send::{send_attachment, send_attachment_with_name};

const FILE_DONE_TIMEOUT: Duration = Duration::from_secs(90);
const FILE_DONE_EARLY_TTL: Duration = Duration::from_secs(120);

#[derive(Default)]
struct FileDoneInner {
    waiters: HashMap<String, oneshot::Sender<String>>,
    early: HashMap<String, (String, Instant)>,
    listener_active: AtomicBool,
}

#[derive(Clone, Default)]
pub struct FileDoneRegistry {
    inner: Arc<Mutex<FileDoneInner>>,
}

pub fn format_file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Rewrite `.jxl` CDN URLs to `.jpg`, preserving E2EE URLs carrying `e2esession=`.
pub fn jxl_to_jpg_url(url: &str) -> String {
    if !url.contains("/jxl/") || !url.contains(".jxl") {
        return url.to_string();
    }
    let without_flag = url
        .replace("?jxlstatus=1&", "?")
        .replace("&jxlstatus=1", "")
        .replace("?jxlstatus=1", "");
    if without_flag.contains("e2esession=") {
        return without_flag;
    }
    without_flag
        .replace("/jxl/", "/jpg/")
        .replace(".jxl", ".jpg")
}

pub fn is_zalo_photo_cdn_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    if !alolite_common::is_http_url(&u) || u.contains("/renewmedia") {
        return false;
    }
    let path_part = u.split('?').next().unwrap_or(&u);
    if [
        ".doc", ".docx", ".pdf", ".xls", ".xlsx", ".ppt", ".pptx", ".zip", ".rar", ".7z", ".txt",
        ".csv", ".mp4", ".mov", ".mp3", ".m4a", ".exe", ".dmg", ".apk",
    ]
    .iter()
    .any(|ext| path_part.ends_with(ext))
    {
        return false;
    }
    u.contains("photo-stal")
        || u.contains("photo-zmp")
        || u.contains("photo-aka")
        || (u.contains("zdn.vn")
            && (path_part.contains("/jpg/")
                || path_part.contains("/png/")
                || path_part.contains("/webp/")
                || path_part.contains("/gif/")
                || path_part.ends_with(".jpg")
                || path_part.ends_with(".jpeg")
                || path_part.ends_with(".png")
                || path_part.ends_with(".webp")
                || path_part.ends_with(".gif")))
}

pub fn resolve_attachment_file_name(title: Option<&str>, text: &str, url: &str) -> String {
    let is_usable_name = |s: &str| -> bool {
        let t = s.trim();
        !t.is_empty()
            && !alolite_common::is_http_url(t)
            && !t.eq_ignore_ascii_case("renewmedia")
            && !t.starts_with("renewMedia.")
            && !t.starts_with("renewmedia.")
            && !matches!(
                t,
                "[Tập tin]" | "[Chia sẻ]" | "[Hình ảnh]" | "[Video]" | "[Tin nhắn]"
            )
    };

    fn strip_prefix_tag(s: &str) -> &str {
        let t = s.trim();
        t.strip_prefix("[Tập tin]")
            .or_else(|| t.strip_prefix("[Chia sẻ]"))
            .map(str::trim)
            .unwrap_or(t)
    }

    let raw_candidate = title
        .map(strip_prefix_tag)
        .filter(|s| is_usable_name(s))
        .or_else(|| {
            let cleaned = strip_prefix_tag(text);
            is_usable_name(cleaned).then_some(cleaned)
        })
        .unwrap_or_else(|| {
            let path_seg = url
                .split('?')
                .next()
                .unwrap_or(url)
                .rsplit('/')
                .next()
                .unwrap_or("tap_tin_zalo");
            if path_seg.is_empty() || path_seg.eq_ignore_ascii_case("renewmedia") {
                "tap_tin_zalo"
            } else {
                path_seg
            }
        });

    let sanitized: String = raw_candidate
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = sanitized.trim().trim_matches('.');
    if trimmed.is_empty() {
        "tap_tin_zalo".to_string()
    } else {
        trimmed.to_string()
    }
}

fn non_empty_string(v: Option<&Value>) -> Option<String> {
    opt_str(v)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn normalized_ext(v: Option<&Value>) -> Option<String> {
    opt_str(v)
        .map(|s| s.trim().trim_start_matches('.').to_string())
        .filter(|s| !s.is_empty())
}

/// Link/media descriptor; `params` is a JSON-encoded string decoded by [`LinkParamsWireData`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkInfoWireData {
    #[serde(rename = "href")]
    pub href: Option<Value>,
    #[serde(rename = "thumb")]
    pub thumb: Option<Value>,
    #[serde(rename = "hd")]
    pub hd: Option<Value>,
    #[serde(rename = "fileName")]
    pub file_name: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "title")]
    pub title: Option<Value>,
    #[serde(rename = "description")]
    pub description: Option<Value>,
    #[serde(rename = "caption")]
    pub caption: Option<Value>,
    #[serde(rename = "fileExt")]
    pub file_ext: Option<Value>,
    #[serde(rename = "params")]
    pub params: Option<Value>,
}

impl LinkInfoWireData {
    pub fn parsed_params(&self) -> Option<LinkParamsWireData> {
        serde_json::from_str::<LinkParamsWireData>(self.params.as_ref()?.as_str()?.trim()).ok()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkParamsWireData {
    #[serde(rename = "fileName")]
    pub file_name: Option<Value>,
    #[serde(rename = "mediaTitle")]
    pub media_title: Option<Value>,
    #[serde(rename = "fileExt")]
    pub file_ext: Option<Value>,
    #[serde(rename = "fileSize")]
    pub file_size: Option<Value>,
    #[serde(rename = "checksum")]
    pub checksum: Option<Value>,
    #[serde(rename = "src")]
    pub src: Option<Value>,
}

pub(super) type ExtractedLinkInfo = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub(super) fn extract_link_info(v: &Value) -> ExtractedLinkInfo {
    match v {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') && trimmed.ends_with('}') {
                if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                    return extract_link_info(&parsed);
                }
            }
            (None, None, None, None, None)
        }
        Value::Object(_) => {
            let wire = LinkInfoWireData::from_value(v);
            let Some(url) = opt_url(wire.href.as_ref()) else {
                return (None, None, None, None, None);
            };
            let thumb = opt_url(wire.thumb.as_ref().or(wire.hd.as_ref()));
            let mut title = non_empty_string(
                wire.file_name
                    .as_ref()
                    .or(wire.name.as_ref())
                    .or(wire.title.as_ref()),
            );
            let desc = non_empty_string(wire.description.as_ref().or(wire.caption.as_ref()));
            let mut src = None;
            let mut file_ext = normalized_ext(wire.file_ext.as_ref());
            let mut has_file_params =
                wire.file_name.is_some() || url.to_ascii_lowercase().contains("/renewmedia");

            if let Some(params) = wire.parsed_params() {
                if title.is_none() {
                    title =
                        non_empty_string(params.file_name.as_ref().or(params.media_title.as_ref()));
                }
                if file_ext.is_none() {
                    file_ext = normalized_ext(params.file_ext.as_ref());
                }
                if params.file_ext.is_some()
                    || params.file_size.is_some()
                    || params.checksum.is_some()
                {
                    has_file_params = true;
                }
                src = non_empty_string(params.src.as_ref());
            }
            if let (Some(t), Some(ext)) = (title.as_mut(), file_ext.as_ref()) {
                let suffix = format!(".{ext}");
                if !t
                    .to_ascii_lowercase()
                    .ends_with(&suffix.to_ascii_lowercase())
                    && !alolite_common::is_http_url(t)
                {
                    t.push_str(&suffix);
                }
            }
            if src.is_none() && has_file_params {
                src = Some("Tập tin Zalo".to_string());
            }
            if src.is_none() && is_zalo_photo_cdn_url(&url) {
                src = Some("Hình ảnh Zalo".to_string());
            }
            if src.is_none() {
                src = url
                    .split("://")
                    .nth(1)
                    .and_then(|rest| rest.split('/').next())
                    .filter(|h| !h.is_empty())
                    .map(str::to_string);
            }
            (Some(url), title, desc, thumb, src)
        }
        _ => (None, None, None, None, None),
    }
}

fn file_id_key(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `file_done` control item; `fileId` may live on the outer control item or inside `data`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FileDoneControlWireData {
    #[serde(rename = "fileId")]
    pub file_id: Option<Value>,
    #[serde(rename = "url")]
    pub url: Option<Value>,
    #[serde(rename = "fileUrl")]
    pub file_url: Option<Value>,
}

impl FileDoneControlWireData {
    pub fn file_id_value(&self) -> Option<&Value> {
        self.file_id.as_ref()
    }

    pub fn url(&self) -> Option<String> {
        field_str(self.url.as_ref()).or_else(|| field_str(self.file_url.as_ref()))
    }
}

/// Photo upload payload; `hd_url` and `thumb_url` fall back to `normal_url`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoUploadWireData {
    #[serde(rename = "photoId")]
    pub photo_id: Option<Value>,
    #[serde(rename = "clientFileId")]
    pub client_file_id: Option<Value>,
    #[serde(rename = "normalUrl")]
    pub normal_url: Option<Value>,
    #[serde(rename = "hdUrl")]
    pub hd_url: Option<Value>,
    #[serde(rename = "oriUrl")]
    pub ori_url: Option<Value>,
    #[serde(rename = "url")]
    pub url: Option<Value>,
    #[serde(rename = "thumbUrl")]
    pub thumb_url: Option<Value>,
}

impl PhotoUploadWireData {
    pub fn photo_id(&self) -> Option<String> {
        field_str(self.photo_id.as_ref()).or_else(|| field_str(self.client_file_id.as_ref()))
    }

    pub fn normal_url(&self) -> String {
        field_str(self.normal_url.as_ref())
            .or_else(|| field_str(self.hd_url.as_ref()))
            .or_else(|| field_str(self.ori_url.as_ref()))
            .or_else(|| field_str(self.url.as_ref()))
            .unwrap_or_default()
    }

    pub fn hd_url(&self) -> Option<String> {
        field_str(self.hd_url.as_ref())
            .or_else(|| field_str(self.normal_url.as_ref()))
            .or_else(|| field_str(self.ori_url.as_ref()))
    }

    pub fn thumb_url(&self) -> Option<String> {
        field_str(self.thumb_url.as_ref())
            .or_else(|| field_str(self.normal_url.as_ref()))
            .or_else(|| field_str(self.hd_url.as_ref()))
    }
}

/// Chunked file upload payload; `fileId == "-1"` means the chunk was accepted but assembly is pending.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UploadChunkWireData {
    #[serde(rename = "fileId")]
    pub file_id: Option<Value>,
    #[serde(rename = "clientFileId")]
    pub client_file_id: Option<Value>,
    #[serde(rename = "fileUrl")]
    pub file_url: Option<Value>,
    #[serde(rename = "url")]
    pub url: Option<Value>,
    #[serde(rename = "normalUrl")]
    pub normal_url: Option<Value>,
}

impl UploadChunkWireData {
    pub fn file_id(&self) -> Option<String> {
        field_str(self.file_id.as_ref())
            .or_else(|| field_str(self.client_file_id.as_ref()))
            .filter(|id| id != "-1")
    }

    pub fn file_url(&self) -> String {
        field_str(self.file_url.as_ref())
            .or_else(|| field_str(self.url.as_ref()))
            .or_else(|| field_str(self.normal_url.as_ref()))
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SendAckWireData {
    #[serde(rename = "msgId")]
    pub msg_id: Option<Value>,
    #[serde(rename = "fileUrl")]
    pub file_url: Option<Value>,
    #[serde(rename = "url")]
    pub url: Option<Value>,
    #[serde(rename = "href")]
    pub href: Option<Value>,
}

impl SendAckWireData {
    pub fn msg_id(&self) -> Option<String> {
        field_str(self.msg_id.as_ref())
    }

    pub fn file_url(&self) -> Option<String> {
        field_str(self.file_url.as_ref())
            .or_else(|| field_str(self.url.as_ref()))
            .or_else(|| field_str(self.href.as_ref()))
    }
}

pub fn extract_file_done_controls(data_node: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for c in crate::wire::iter_control_items(data_node) {
        if c.get("act_type").and_then(Value::as_str) != Some("file_done") {
            continue;
        }
        let outer = FileDoneControlWireData::from_value(c);
        let d = crate::wire::parse_control_data(c.get("data"));
        let inner = FileDoneControlWireData::from_value(&d);
        let Some(file_id) = outer
            .file_id_value()
            .or_else(|| inner.file_id_value())
            .and_then(file_id_key)
        else {
            continue;
        };
        let Some(url) = inner.url() else {
            continue;
        };
        out.push((file_id, url));
    }
    out
}

impl FileDoneRegistry {
    pub fn dispatch_controls(&self, data_node: &Value) {
        let events = extract_file_done_controls(data_node);
        let Ok(mut reg) = self.inner.lock() else {
            alolite_common::logger::log_error("attachments::file_done", "registry mutex poisoned");
            return;
        };
        reg.listener_active.store(true, Ordering::Relaxed);
        if events.is_empty() {
            return;
        }
        reg.early
            .retain(|_, (_, at)| at.elapsed() < FILE_DONE_EARLY_TTL);
        for (file_id, url) in events {
            match reg.waiters.remove(&file_id) {
                Some(tx) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "waiter receiver may have timed out and dropped"
                    )]
                    let _ = tx.send(url);
                }
                None => {
                    reg.early.insert(file_id, (url, Instant::now()));
                }
            }
        }
    }

    pub fn is_listener_active(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.listener_active.load(Ordering::Relaxed))
            .unwrap_or(false)
    }

    fn register_waiter(&self, file_id: &str) -> oneshot::Receiver<String> {
        let (tx, rx) = oneshot::channel();
        match self.inner.lock() {
            Ok(mut reg) => match reg.early.remove(file_id) {
                Some((url, _)) => {
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "oneshot receiver was just created in same scope"
                    )]
                    let _ = tx.send(url);
                }
                None => {
                    reg.waiters.insert(file_id.to_string(), tx);
                }
            },
            Err(_) => alolite_common::logger::log_error(
                "attachments::file_done",
                "registry mutex poisoned",
            ),
        }
        rx
    }

    pub async fn wait_for(&self, file_id: &str, timeout: Duration) -> Option<String> {
        let rx = self.register_waiter(file_id);
        let res = tokio::time::timeout(timeout, rx).await;
        if let Ok(mut reg) = self.inner.lock() {
            reg.waiters.remove(file_id);
        }
        res.ok().and_then(Result::ok)
    }
}

pub fn dispatch_file_done_controls(s: &Session, data_node: &Value) {
    s.file_done.dispatch_controls(data_node);
}

/// Generates a random anonymous filename (`file_<16hex>[.<ext>]`) while preserving
/// a sanitized ASCII alphanumeric extension from `original`.
#[must_use]
pub fn anonymise_file_name(original: &str) -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let token =
        RandomState::new().hash_one((seq, alolite_common::clock::unix_now(), original.len()));

    let ext = Path::new(original)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::trim)
        .filter(|e| !e.is_empty() && e.len() <= 10 && e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_ascii_lowercase);

    match ext {
        Some(ext) => format!("file_{token:016x}.{ext}"),
        None => format!("file_{token:016x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extract_file_done_controls_parses_object_and_string_data() {
        let payload = json!({
            "controls": [
                { "content": { "act_type": "file_done", "fileId": 1234567, "data": { "url": "https://f.zdn.vn/a.pdf" } } },
                { "content": { "act_type": "file_done", "fileId": "89", "data": "{\"url\":\"https://f.zdn.vn/b.mp4\"}" } },
                { "content": { "act_type": "voip", "fileId": 1, "data": { "url": "https://x" } } },
                { "content": { "act_type": "file_done", "fileId": 2, "data": {} } }
            ]
        });
        assert_eq!(
            extract_file_done_controls(&payload),
            vec![
                ("1234567".to_string(), "https://f.zdn.vn/a.pdf".to_string()),
                ("89".to_string(), "https://f.zdn.vn/b.mp4".to_string()),
            ]
        );
    }

    #[tokio::test]
    async fn file_done_resolves_waiters_registered_before_and_after_the_event() {
        let reg = FileDoneRegistry::default();
        let ev = |id: &str, url: &str| json!({ "controls": [{ "content": { "act_type": "file_done", "fileId": id, "data": { "url": url } } }] });

        let reg_wait = reg.clone();
        let waiter = tokio::spawn(async move {
            reg_wait
                .wait_for("test_fd_after", Duration::from_secs(5))
                .await
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        reg.dispatch_controls(&ev("test_fd_after", "https://f/after"));
        assert_eq!(waiter.await.unwrap().as_deref(), Some("https://f/after"));

        reg.dispatch_controls(&ev("test_fd_early", "https://f/early"));
        assert_eq!(
            reg.wait_for("test_fd_early", Duration::from_secs(5))
                .await
                .as_deref(),
            Some("https://f/early")
        );

        assert_eq!(
            reg.wait_for("test_fd_none", Duration::from_millis(20))
                .await,
            None
        );
        assert!(!reg
            .inner
            .lock()
            .unwrap()
            .waiters
            .contains_key("test_fd_none"));
    }

    #[test]
    fn anonymise_file_name_strips_original_name_and_preserves_safe_extension() {
        let anon_pdf = anonymise_file_name("Secret_Salary_2026.PDF");
        assert!(anon_pdf.starts_with("file_"));
        assert!(anon_pdf.ends_with(".pdf"));
        assert!(!anon_pdf.to_lowercase().contains("secret"));
        assert!(!anon_pdf.to_lowercase().contains("salary"));

        let anon_no_ext = anonymise_file_name("README");
        assert!(anon_no_ext.starts_with("file_"));
        assert!(!anon_no_ext.contains('.'));

        let anon_bad_ext = anonymise_file_name("report.tar gz!");
        assert!(!anon_bad_ext.contains('.'));

        let other = anonymise_file_name("Secret_Salary_2026.PDF");
        assert_ne!(anon_pdf, other);
    }
}
