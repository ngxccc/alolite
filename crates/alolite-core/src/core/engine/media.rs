use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use alolite_protocol::messaging::attachments::jxl_to_jpg_url;
use alolite_protocol::messaging::gifs::{
    fetch_gif_categories, fetch_gifs_by_category, fetch_trending_gifs, search_gifs,
    DEFAULT_GIF_LIMIT,
};
use alolite_protocol::messaging::links::parse_link_metadata;
use alolite_protocol::messaging::stickers::{
    fetch_owned_sticker_packs, fetch_sticker_detail, fetch_sticker_pack_items,
    fetch_sticker_store_packs, fetch_sticker_suggest_keyword_set, search_stickers_by_keyword,
};
use alolite_protocol::session::{Session, SessionError, SessionStatus};

const RENDERED_MEDIA_MAX_BYTES: u64 = 128 * 1024 * 1024;
const RENDERED_MEDIA_MAX_FILES: usize = 2_000;
const RENDERED_MEDIA_PRUNE_INTERVAL: u64 = 64;
const STALE_TEMP_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(300);
const RENDERED_MEDIA_HIT_TTL: std::time::Duration = std::time::Duration::from_secs(600);
const MAX_ATTACHMENT_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

static RENDERED_MEDIA_WRITE_COUNT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn is_valid_cached_png(path: &Path) -> bool {
    let Ok(reader) = image::ImageReader::open(path) else {
        return false;
    };
    let Ok(reader) = reader.with_guessed_format() else {
        return false;
    };
    reader.format() == Some(image::ImageFormat::Png) && reader.into_dimensions().is_ok()
}

fn read_allowed_local_media(data_dir: &Path, raw_url: &str) -> Option<Vec<u8>> {
    let stripped = raw_url.strip_prefix("local://").unwrap_or(raw_url);
    let candidate = Path::new(stripped);
    let canonical_root = std::fs::canonicalize(data_dir).ok()?;
    let canonical_candidate = std::fs::canonicalize(candidate).ok()?;
    if !canonical_candidate.starts_with(&canonical_root) {
        alolite_common::logger::log_tag(
            "media",
            alolite_common::logger::LogLevel::Warn,
            &format!(
                "rejected local media path outside data_dir: {}",
                candidate.display()
            ),
        );
        return None;
    }
    let meta = std::fs::metadata(&canonical_candidate).ok()?;
    if !meta.is_file() || meta.len() > alolite_services::media_resources::PREVIEW_LIMIT as u64 {
        return None;
    }
    std::fs::read(&canonical_candidate).ok()
}

fn write_rendered_media_atomic(cache_path: &Path, png_bytes: &[u8]) -> anyhow::Result<()> {
    alolite_common::data_dir::ensure_parent_dir(cache_path)?;
    let mut last_err = None;
    for attempt in 0..3 {
        match alolite_common::data_dir::write_private_atomic(cache_path, png_bytes) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                if attempt < 2 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("failed to write cached media")))
}

fn prune_rendered_media_cache_with_limits(
    cache_dir: &Path,
    max_bytes: u64,
    max_files: usize,
    stale_tmp_age: std::time::Duration,
) -> bool {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return false;
    };
    let now = std::time::SystemTime::now();
    let mut png_files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if name_str.starts_with(".session-tmp") || name_str.ends_with(".tmp") {
            if now
                .duration_since(modified)
                .is_ok_and(|age| age >= stale_tmp_age)
            {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort stale temp file cleanup"
                )]
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        if name_str.ends_with(".png") {
            let size = meta.len();
            total_bytes = total_bytes.saturating_add(size);
            png_files.push((path, size, modified));
        }
    }

    if total_bytes <= max_bytes && png_files.len() <= max_files {
        return false;
    }

    // Evict oldest files first by modification time.
    png_files.sort_by_key(|(_, _, modified)| *modified);
    let mut remaining_files = png_files.len();
    let mut evicted_any = false;
    for (path, size, _) in png_files {
        if total_bytes <= max_bytes && remaining_files <= max_files {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(size);
            remaining_files = remaining_files.saturating_sub(1);
            evicted_any = true;
        }
    }
    evicted_any
}

fn maybe_prune_rendered_media_cache(cache_dir: &Path) -> bool {
    let count = RENDERED_MEDIA_WRITE_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if count.is_multiple_of(RENDERED_MEDIA_PRUNE_INTERVAL) {
        prune_rendered_media_cache_with_limits(
            cache_dir,
            RENDERED_MEDIA_MAX_BYTES,
            RENDERED_MEDIA_MAX_FILES,
            STALE_TEMP_MAX_AGE,
        )
    } else {
        false
    }
}

type InFlightRenderRx = tokio::sync::watch::Receiver<Option<Option<String>>>;

#[derive(Default)]
struct RenderedMediaHitCache {
    paths: HashMap<String, (String, std::time::Instant)>,
    order: VecDeque<String>,
}

impl RenderedMediaHitCache {
    fn get(&mut self, key: &str) -> Option<String> {
        let now = std::time::Instant::now();
        if let Some((path, inserted_at)) = self.paths.get(key) {
            if now.saturating_duration_since(*inserted_at) <= RENDERED_MEDIA_HIT_TTL {
                return Some(path.clone());
            }
            self.paths.remove(key);
        }
        None
    }

    fn insert(&mut self, key: String, path: String) {
        let now = std::time::Instant::now();
        if let Some(existing) = self.paths.get_mut(&key) {
            *existing = (path, now);
            return;
        }
        while self.paths.len() >= RENDERED_MEDIA_MAX_FILES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.paths.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.paths.insert(key, (path, now));
    }

    fn clear(&mut self) {
        self.paths.clear();
        self.order.clear();
        self.paths.shrink_to_fit();
        self.order.shrink_to_fit();
    }
}

enum InFlightAcquire {
    Leader(InFlightRenderGuard),
    Waiter(InFlightRenderRx),
}

struct InFlightRenderGuard {
    coordinator: Arc<RenderedMediaCoordinator>,
    key: String,
    tx: Option<tokio::sync::watch::Sender<Option<Option<String>>>>,
}

impl InFlightRenderGuard {
    fn finish(mut self, result: Option<String>) {
        self.coordinator.remove_in_flight(&self.key);
        if let Some(tx) = self.tx.take() {
            tx.send_replace(Some(result));
        }
    }
}

impl Drop for InFlightRenderGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            self.coordinator.remove_in_flight(&self.key);
            tx.send_replace(Some(None));
        }
    }
}

#[derive(Default)]
pub(super) struct RenderedMediaCoordinator {
    // Short-critical-section caches; neither lock is ever held across `.await` or nested.
    verified_hits: StdMutex<RenderedMediaHitCache>,
    in_flight: StdMutex<HashMap<String, InFlightRenderRx>>,
}

impl RenderedMediaCoordinator {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn clear(&self) {
        self.verified_hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    fn lookup_verified(&self, key: &str) -> Option<String> {
        self.verified_hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
    }

    fn record_verified(&self, key: String, path: String, evicted_any: bool) {
        let mut hits = self
            .verified_hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if evicted_any {
            hits.clear();
        }
        hits.insert(key, path);
    }

    fn acquire_in_flight(self: &Arc<Self>, key: &str) -> InFlightAcquire {
        let mut map = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(rx) = map.get(key) {
            return InFlightAcquire::Waiter(rx.clone());
        }
        let (tx, rx) = tokio::sync::watch::channel(None);
        map.insert(key.to_owned(), rx);
        InFlightAcquire::Leader(InFlightRenderGuard {
            coordinator: Arc::clone(self),
            key: key.to_owned(),
            tx: Some(tx),
        })
    }

    fn remove_in_flight(&self, key: &str) {
        self.in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(key);
    }
}

impl CoreEngine {
    /// Drops in-memory verified media hit entries when the desktop window is hidden to tray.
    pub fn trim_caches_for_background(&self) {
        self.rendered_media.clear();
        self.store.shrink_memory();
    }

    pub async fn fetch_sticker_image(&self, key: String, url: String) {
        let _ = self.fetch_media_image(key, url).await;
    }

    pub async fn fetch_media_image(&self, key: String, url: String) -> bool {
        if let Some(cached_path) = self.rendered_media.lookup_verified(&key) {
            self.emit(CoreEvent::StickerImageReady {
                key,
                path: cached_path,
            });
            return true;
        }

        let in_flight_guard = match self.rendered_media.acquire_in_flight(&key) {
            InFlightAcquire::Leader(guard) => guard,
            InFlightAcquire::Waiter(mut rx) => {
                // Coalesce concurrent requests for the same key; leader emits StickerImageReady
                // before signalling completion so waiters observe the committed cache file.
                loop {
                    if let Some(val) = rx.borrow().as_ref() {
                        return val.is_some();
                    }
                    if rx.changed().await.is_err() {
                        return false;
                    }
                }
            }
        };

        // Re-check after becoming leader in case a previous leader just populated the hit cache.
        if let Some(cached_path) = self.rendered_media.lookup_verified(&key) {
            self.emit(CoreEvent::StickerImageReady {
                key,
                path: cached_path.clone(),
            });
            in_flight_guard.finish(Some(cached_path));
            return true;
        }

        let cache_dir = self.paths.rendered_media_cache_dir();
        let cache_path = self.paths.rendered_media_cache_file(&key);
        let data_dir = self.paths.data_dir().to_path_buf();
        let is_http = alolite_common::is_http_url(&url);

        // Header-only validation on cached PNG avoids decoding full pixels on cold-process hit.
        // Corrupt cache entries are removed so execution falls through to re-fetch from source.
        let probe_path = cache_path.clone();
        let cache_hit = match tokio::task::spawn_blocking(move || {
            if !probe_path.is_file() {
                return false;
            }
            if is_valid_cached_png(&probe_path) {
                return true;
            }
            alolite_common::logger::log_tag(
                "media",
                alolite_common::logger::LogLevel::Warn,
                &format!(
                    "removing corrupt cached media before re-fetch: {}",
                    probe_path.display()
                ),
            );
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort corrupt media cache removal"
            )]
            let _ = std::fs::remove_file(&probe_path);
            false
        })
        .await
        {
            Ok(hit) => hit,
            Err(err) => {
                alolite_common::logger::log_error(
                    "core::fetch_sticker_image",
                    &format!("cache probe task failed: {err}"),
                );
                false
            }
        };

        if cache_hit {
            let path_str = cache_path.to_string_lossy().into_owned();
            self.rendered_media
                .record_verified(key.clone(), path_str.clone(), false);
            self.emit(CoreEvent::StickerImageReady {
                key,
                path: path_str.clone(),
            });
            in_flight_guard.finish(Some(path_str));
            return true;
        }

        let fetch_url = jxl_to_jpg_url(&url);
        let (bytes_opt, from_network) = if is_http {
            let client = self.lock_session().http.clone();
            let body = self
                .media_pipeline
                .fetch_bytes(
                    &client,
                    &fetch_url,
                    alolite_services::media_resources::PREVIEW_LIMIT,
                )
                .await
                .ok();
            (body, true)
        } else {
            let local_url = url.clone();
            let local_bytes = match tokio::task::spawn_blocking(move || {
                read_allowed_local_media(&data_dir, &local_url)
            })
            .await
            {
                Ok(bytes) => bytes,
                Err(err) => {
                    alolite_common::logger::log_error(
                        "core::fetch_sticker_image",
                        &format!("local media read task failed: {err}"),
                    );
                    None
                }
            };
            (local_bytes, false)
        };

        let Some(bytes) = bytes_opt else {
            in_flight_guard.finish(None);
            return false;
        };

        let key_for_render = key.clone();
        let cas_cache = Arc::clone(self.media_pipeline.cache());
        let render_res = tokio::task::spawn_blocking(move || {
            let Ok(mut dyn_img) = alolite_services::thumbnail::decode_bounded_image(&bytes) else {
                if from_network {
                    cas_cache.remove_by_url(&fetch_url);
                }
                return None;
            };
            if !key_for_render.starts_with("ava_")
                && !key_for_render.starts_with("hd_")
                && (dyn_img.width() > 720 || dyn_img.height() > 720)
            {
                dyn_img = dyn_img.resize(720, 720, image::imageops::FilterType::Triangle);
            }
            let mut rgba = dyn_img.to_rgba8();
            if key_for_render.starts_with("ava_") {
                let min_dim = rgba.width().min(rgba.height());
                let side = min_dim.clamp(1, 160);
                let x0 = (rgba.width() - side) / 2;
                let y0 = (rgba.height() - side) / 2;
                let cropped = image::imageops::crop_imm(&rgba, x0, y0, side, side).to_image();
                rgba = if side > 128 {
                    image::imageops::resize(
                        &cropped,
                        128,
                        128,
                        image::imageops::FilterType::Triangle,
                    )
                } else {
                    cropped
                };
                let w = rgba.width() as f32;
                let h = rgba.height() as f32;
                let cx = (w - 1.0) * 0.5;
                let cy = (h - 1.0) * 0.5;
                let r = w.min(h) * 0.5;
                for (x, y, px) in rgba.enumerate_pixels_mut() {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
                    px.0[3] = ((px.0[3] as f32) * cov).round() as u8;
                }
            }

            let mut png_bytes = Vec::new();
            if let Err(err) = image::DynamicImage::ImageRgba8(rgba).write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            ) {
                alolite_common::logger::log_tag(
                    "media",
                    alolite_common::logger::LogLevel::Warn,
                    &format!(
                        "failed to encode cached media {}: {err}",
                        cache_path.display()
                    ),
                );
                return None;
            }
            if let Err(err) = write_rendered_media_atomic(&cache_path, &png_bytes) {
                alolite_common::logger::log_tag(
                    "media",
                    alolite_common::logger::LogLevel::Warn,
                    &format!(
                        "failed to commit cached media {}: {err}",
                        cache_path.display()
                    ),
                );
                return None;
            }
            let evicted_any = maybe_prune_rendered_media_cache(&cache_dir);
            Some((cache_path.to_string_lossy().into_owned(), evicted_any))
        })
        .await;

        match render_res {
            Ok(Some((path_str, evicted_any))) => {
                self.rendered_media
                    .record_verified(key.clone(), path_str.clone(), evicted_any);
                self.emit(CoreEvent::StickerImageReady {
                    key,
                    path: path_str.clone(),
                });
                in_flight_guard.finish(Some(path_str));
                true
            }
            Ok(None) => {
                in_flight_guard.finish(None);
                false
            }
            Err(err) => {
                alolite_common::logger::log_error(
                    "core::fetch_sticker_image",
                    &format!("media render task failed: {err}"),
                );
                in_flight_guard.finish(None);
                false
            }
        }
    }

    pub async fn fetch_sticker_store(&self) {
        let s = self.session_snapshot();
        match fetch_sticker_store_packs(&s).await {
            Ok(packs) => self.emit(CoreEvent::StickerStoreLoaded(packs)),
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_sticker_store", &e.to_string());
                self.emit(CoreEvent::StickerStoreLoaded(Vec::new()));
                let status = if e
                    .downcast_ref::<alolite_common::error::TypedCoreError>()
                    .and_then(|t| t.reason)
                    == Some(alolite_common::error::CoreErrorReason::SessionMissingCredentials)
                {
                    "Phiên đăng nhập thiếu thông tin xác thực để tải kho nhãn dán.".to_string()
                } else {
                    format!("Không tải được kho nhãn dán: {e}")
                };
                self.emit(CoreEvent::StatusUpdate(status));
            }
        }
    }

    pub async fn fetch_owned_sticker_packs(&self) {
        let s = self.session_snapshot();
        match fetch_owned_sticker_packs(&s).await {
            Ok(packs) => self.emit(CoreEvent::OwnedStickerPacksLoaded(packs)),
            Err(e) => {
                alolite_common::logger::log_error(
                    "core::fetch_owned_sticker_packs",
                    &e.to_string(),
                );
                self.emit(CoreEvent::OwnedStickerPacksLoaded(Vec::new()));
            }
        }
    }

    pub async fn fetch_sticker_pack(&self, cate_id: u64, name: String) {
        let s = self.session_snapshot();
        match fetch_sticker_pack_items(&s, cate_id, &name).await {
            Ok(items) => self.emit(CoreEvent::StickerPackItemsLoaded {
                cate_id,
                name,
                items,
            }),
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_sticker_pack", &e.to_string());
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không tải được bộ nhãn \"{name}\": {e}"
                )));
            }
        }
    }

    pub async fn fetch_sticker_detail(&self, sticker_id: u64) {
        if sticker_id == 0 {
            return;
        }
        let (s, uin, epoch) = self.session_rpc_context();
        match fetch_sticker_detail(&s, sticker_id).await {
            Ok(item) => {
                if !self.store.matches_account_epoch(&uin, epoch) {
                    return;
                }
                self.emit(CoreEvent::StickerDetailLoaded { item });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_sticker_detail", &e.to_string());
                if self.store.matches_account_epoch(&uin, epoch) {
                    self.emit(CoreEvent::StickerDetailFailed { sticker_id });
                }
            }
        }
    }

    pub async fn search_stickers(&self, keyword: String) {
        let s = self.session_snapshot();
        match search_stickers_by_keyword(&s, &keyword).await {
            Ok(items) => {
                self.emit(CoreEvent::StickerSearchResults { keyword, items });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::search_stickers", &e.to_string());
                self.emit(CoreEvent::StickerSearchResults {
                    keyword,
                    items: Vec::new(),
                });
            }
        }
    }

    pub async fn suggest_composer_stickers(&self, keyword: String) {
        let s = self.session_snapshot();
        let items = search_stickers_by_keyword(&s, &keyword)
            .await
            .unwrap_or_default();
        self.emit(CoreEvent::ComposerStickerSuggestions { keyword, items });
    }

    pub(super) async fn prefetch_stickers_for_session(
        &self,
        s: &Session,
        expected_uin: &str,
        expected_epoch: u64,
    ) {
        if self.sink.is_headless()
            || !self
                .store
                .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        let (kw_res, owned_res) = tokio::join!(
            fetch_sticker_suggest_keyword_set(s),
            fetch_owned_sticker_packs(s),
        );
        if !self
            .store
            .matches_account_epoch(expected_uin, expected_epoch)
        {
            return;
        }
        if let Ok(kw_set) = kw_res {
            if !kw_set.keywords.is_empty() {
                self.emit(CoreEvent::StickerSuggestKeywordsLoaded {
                    keywords: kw_set.keywords,
                    max_words: kw_set.max_words,
                });
            }
        }
        if let Ok(packs) = owned_res {
            if !packs.is_empty() {
                self.emit(CoreEvent::OwnedStickerPacksLoaded(packs));
            }
        }
    }

    pub async fn fetch_trending_gifs(self: &Arc<Self>, offset: u32, limit: u32) {
        let settings = self.settings();
        if !settings.enable_gif_search {
            self.emit(CoreEvent::TrendingGifsLoaded {
                items: Vec::new(),
                offset,
                has_more: false,
                error: None,
            });
            return;
        }
        let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = fetch_trending_gifs(&s, offset, effective_limit).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(items) => {
                let has_more = items.len() >= effective_limit as usize;
                self.emit(CoreEvent::TrendingGifsLoaded {
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_trending_gifs", &e.to_string());
                let expired = SessionStatus::from_error(&e) == SessionStatus::Expired;
                self.emit(CoreEvent::TrendingGifsLoaded {
                    items: Vec::new(),
                    offset,
                    has_more: false,
                    error: Some(if expired {
                        "Phiên đăng nhập đã hết hạn, không thể tải GIF thịnh hành.".into()
                    } else {
                        "Không thể tải danh sách GIF thịnh hành. Vui lòng thử lại.".into()
                    }),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tải GIF vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn search_gifs(self: &Arc<Self>, keyword: String, offset: u32, limit: u32) {
        let settings = self.settings();
        if !settings.enable_gif_search || keyword.trim().is_empty() {
            self.emit(CoreEvent::GifSearchResults {
                keyword,
                items: Vec::new(),
                offset,
                has_more: false,
                error: None,
            });
            return;
        }
        let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = search_gifs(&s, &keyword, offset, effective_limit).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(items) => {
                let has_more = items.len() >= effective_limit as usize;
                self.emit(CoreEvent::GifSearchResults {
                    keyword,
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::search_gifs", &e.to_string());
                let expired = SessionStatus::from_error(&e) == SessionStatus::Expired;
                self.emit(CoreEvent::GifSearchResults {
                    keyword,
                    items: Vec::new(),
                    offset,
                    has_more: false,
                    error: Some(if expired {
                        "Phiên đăng nhập đã hết hạn, không thể tìm kiếm GIF.".into()
                    } else {
                        "Không thể tìm kiếm GIF lúc này. Vui lòng thử lại.".into()
                    }),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tìm GIF vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn fetch_gif_categories(self: &Arc<Self>) {
        if !self.settings().enable_gif_search {
            self.emit(CoreEvent::GifCategoriesLoaded {
                categories: Vec::new(),
                error: None,
            });
            return;
        }
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = fetch_gif_categories(&s, 0, 30).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        match res {
            Ok(categories) => {
                if let Ok(mut map) = self.gif_category_names.lock() {
                    map.clear();
                    for c in &categories {
                        map.insert(c.id, c.name.clone());
                    }
                }
                self.emit(CoreEvent::GifCategoriesLoaded {
                    categories,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_gif_categories", &e.to_string());
                self.emit(CoreEvent::GifCategoriesLoaded {
                    categories: Vec::new(),
                    error: Some("Không thể tải danh mục GIF.".into()),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tải danh mục GIF vì phiên đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn fetch_gifs_by_category(self: &Arc<Self>, cate_id: u64, offset: u32, limit: u32) {
        if !self.settings().enable_gif_search {
            self.emit(CoreEvent::GifCategoryItemsLoaded {
                cate_id,
                items: Vec::new(),
                offset,
                has_more: false,
                error: None,
            });
            return;
        }
        let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
        let (s, start_uin, start_epoch) = self.session_rpc_context();
        let res = fetch_gifs_by_category(&s, cate_id, offset, effective_limit).await;
        if !self.store.matches_account_epoch(&start_uin, start_epoch) {
            return;
        }
        let res = match res {
            Ok(items) => Ok(items),
            Err(e)
                if SessionStatus::from_error(&e) != SessionStatus::Expired
                    && e.downcast_ref::<SessionError>()
                        .is_some_and(|se| se.code == 212) =>
            {
                let cate_name = self
                    .gif_category_names
                    .lock()
                    .ok()
                    .and_then(|map| map.get(&cate_id).cloned());
                if let Some(name) = cate_name.filter(|n| !n.trim().is_empty()) {
                    let fallback = search_gifs(&s, &name, offset, effective_limit).await;
                    if !self.store.matches_account_epoch(&start_uin, start_epoch) {
                        return;
                    }
                    fallback
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        };
        match res {
            Ok(items) => {
                let has_more = items.len() >= effective_limit as usize;
                self.emit(CoreEvent::GifCategoryItemsLoaded {
                    cate_id,
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                alolite_common::logger::log_error("core::fetch_gifs_by_category", &e.to_string());
                let expired = SessionStatus::from_error(&e) == SessionStatus::Expired;
                self.emit(CoreEvent::GifCategoryItemsLoaded {
                    cate_id,
                    items: Vec::new(),
                    offset,
                    has_more: false,
                    error: Some(if expired {
                        "Phiên đăng nhập đã hết hạn, không thể tải GIF.".into()
                    } else {
                        "Không thể tải GIF theo danh mục. Vui lòng thử lại.".into()
                    }),
                });
                let _ = self
                    .handle_rpc_expiry_if_needed(
                        &start_uin,
                        start_epoch,
                        &e,
                        "Không thể tải GIF vì phiên zpw_sek đã hết hạn",
                    )
                    .await;
            }
        }
    }

    pub async fn parse_link_preview(&self, url: &str) {
        let s = self.session_snapshot();
        if let Ok(meta) = parse_link_metadata(&s, url).await {
            self.emit(CoreEvent::LinkPreviewReady(meta));
        }
    }

    pub async fn download_file(
        &self,
        url: String,
        file_name: String,
        download_dir: String,
    ) -> std::result::Result<(), CoreErrorDto> {
        let Ok(_permit) = self.media_pipeline.acquire_permit().await else {
            let err = "Tác vụ tải tệp đã bị hủy".to_string();
            self.emit(CoreEvent::FileDownloaded {
                result: Err(err.clone()),
                reason: None,
                params: None,
            });
            return Err(CoreErrorDto::from_error(err));
        };
        let client = alolite_services::media_pipeline::build_ssrf_safe_client(
            Some(std::time::Duration::from_secs(120)),
            5,
        );
        let res = match client {
            Ok(client) => {
                download_attachment_with_original_name(&client, &url, &file_name, &download_dir)
                    .await
            }
            Err(err) => Err(anyhow::anyhow!(
                "failed to initialize download client: {err}"
            )),
        };
        match res {
            Ok(saved) => {
                self.emit(CoreEvent::FileDownloaded {
                    result: Ok(saved),
                    reason: None,
                    params: None,
                });
                Ok(())
            }
            Err(err) => {
                let dto = CoreErrorDto::from_anyhow_ref(&err);
                self.emit(CoreEvent::FileDownloaded {
                    result: Err(dto.message.clone()),
                    reason: dto.reason,
                    params: dto.params.clone(),
                });
                Err(dto)
            }
        }
    }
}

fn sanitize_download_filename(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let segment = normalized
        .rsplit('/')
        .find(|part| !part.trim().is_empty())
        .unwrap_or("");
    let cleaned: String = segment
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "download".to_string()
    } else {
        trimmed.to_string()
    }
}

fn create_download_part_file(dir: &Path) -> anyhow::Result<(PathBuf, PathBuf, std::fs::File)> {
    std::fs::create_dir_all(dir).map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Storage,
            alolite_common::error::CoreErrorReason::FileDownloadWriteError,
            format!("failed creating download directory: {e}"),
        )
    })?;
    let canon_dir = std::fs::canonicalize(dir).map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Storage,
            alolite_common::error::CoreErrorReason::FileDownloadWriteError,
            format!("failed resolving download directory: {e}"),
        )
    })?;
    for _ in 0..16 {
        let mut rand_bytes = [0u8; 8];
        getrandom::fill(&mut rand_bytes).map_err(|e| {
            alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("failed generating temp download filename: {e}"),
            )
        })?;
        let part_path = canon_dir.join(format!(
            ".alolite_dl_{}.part",
            alolite_common::hex_lower(&rand_bytes)
        ));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&part_path) {
            Ok(file) => return Ok((canon_dir, part_path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(alolite_common::error::TypedCoreError::with_reason(
                    alolite_common::error::CoreErrorCode::Storage,
                    alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                    format!("failed creating temporary download file: {e}"),
                )
                .into());
            }
        }
    }
    Err(alolite_common::error::TypedCoreError::with_reason(
        alolite_common::error::CoreErrorCode::Storage,
        alolite_common::error::CoreErrorReason::FileDownloadWriteError,
        "failed allocating unique temporary download file",
    )
    .into())
}

async fn download_attachment_with_original_name(
    client: &reqwest::Client,
    url: &str,
    file_name: &str,
    download_dir: &str,
) -> anyhow::Result<(String, String)> {
    alolite_services::media_pipeline::validate_media_url(url).map_err(|_err| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::InvalidInput,
            alolite_common::error::CoreErrorReason::FileDownloadNetworkError,
            "blocked attachment download URL",
        )
    })?;
    let mut resp = client.get(url).send().await.map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Network,
            alolite_common::error::CoreErrorReason::FileDownloadNetworkError,
            format!("network error downloading attachment: {}", e.without_url()),
        )
    })?;
    if !resp.status().is_success() {
        return Err(alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Network,
            alolite_common::error::CoreErrorReason::FileDownloadHttpError,
            format!("file download failed with HTTP {}", resp.status()),
        )
        .with_param("status", resp.status().as_u16())
        .into());
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_ATTACHMENT_DOWNLOAD_BYTES)
    {
        return Err(alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::InvalidInput,
            alolite_common::error::CoreErrorReason::FileDownloadReadError,
            "attachment exceeds maximum allowed download size",
        )
        .into());
    }

    let mut resolved_name = file_name.to_string();
    if let Some(cd) = resp.headers().get(reqwest::header::CONTENT_DISPOSITION) {
        if let Ok(cd_str) = cd.to_str() {
            for part in cd_str.split(';') {
                let part = part.trim();
                if let Some(val) = part
                    .strip_prefix("filename*=")
                    .or_else(|| part.strip_prefix("filename="))
                {
                    let clean = val
                        .trim_matches('"')
                        .trim_matches('\'')
                        .split("''")
                        .last()
                        .unwrap_or(val)
                        .trim();
                    if !clean.is_empty() {
                        resolved_name = clean.to_string();
                        break;
                    }
                }
            }
        }
    }

    let dir = PathBuf::from(download_dir);
    let safe_name = sanitize_download_filename(&resolved_name);
    let (canon_dir, part_path, part_file) =
        tokio::task::spawn_blocking(move || create_download_part_file(&dir))
            .await
            .map_err(|e| {
                alolite_common::error::TypedCoreError::with_reason(
                    alolite_common::error::CoreErrorCode::Storage,
                    alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                    format!("file prepare task failed: {e}"),
                )
            })??;

    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(4);
    let writer_task = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write;
        let mut writer = std::io::BufWriter::new(part_file);
        while let Some(chunk) = rx.blocking_recv() {
            writer.write_all(&chunk)?;
        }
        writer.flush()?;
        writer.get_ref().sync_all()?;
        Ok(())
    });

    let mut total_bytes: u64 = 0;
    let mut stream_err: Option<anyhow::Error> = None;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                if total_bytes > MAX_ATTACHMENT_DOWNLOAD_BYTES {
                    stream_err = Some(
                        alolite_common::error::TypedCoreError::with_reason(
                            alolite_common::error::CoreErrorCode::InvalidInput,
                            alolite_common::error::CoreErrorReason::FileDownloadReadError,
                            "attachment exceeds maximum allowed download size",
                        )
                        .into(),
                    );
                    break;
                }
                if tx.send(chunk.to_vec()).await.is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                stream_err = Some(
                    alolite_common::error::TypedCoreError::with_reason(
                        alolite_common::error::CoreErrorCode::Network,
                        alolite_common::error::CoreErrorReason::FileDownloadReadError,
                        format!("failed reading attachment bytes: {}", e.without_url()),
                    )
                    .into(),
                );
                break;
            }
        }
    }
    drop(tx);

    let write_res = writer_task.await;
    if let Some(err) = stream_err {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort temp file cleanup on download stream error"
        )]
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&part_path)).await;
        return Err(err);
    }
    match write_res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on download write error"
            )]
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&part_path)).await;
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("failed writing downloaded file: {e}"),
            )
            .into());
        }
        Err(e) => {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on download writer join error"
            )]
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&part_path)).await;
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("file write task failed: {e}"),
            )
            .into());
        }
    }

    tokio::task::spawn_blocking(move || {
        let mut dest_path = canon_dir.join(&safe_name);
        let mut counter = 1u64;
        let file_stem = Path::new(&safe_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("file");
        let extension = Path::new(&safe_name).extension().and_then(|e| e.to_str());

        while dest_path.exists() {
            let next_name = match extension {
                Some(ext) => format!("{file_stem}_{counter}.{ext}"),
                None => format!("{file_stem}_{counter}"),
            };
            dest_path = canon_dir.join(next_name);
            counter = counter.saturating_add(1);
        }

        if dest_path.parent() != Some(canon_dir.as_path()) || !dest_path.starts_with(&canon_dir) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on blocked destination"
            )]
            let _ = std::fs::remove_file(&part_path);
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::InvalidInput,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                "blocked path traversal in download destination",
            )
            .into());
        }

        let final_name = dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&safe_name)
            .to_string();

        if let Err(e) = std::fs::rename(&part_path, &dest_path) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on rename error"
            )]
            let _ = std::fs::remove_file(&part_path);
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("failed finalizing downloaded file: {e}"),
            )
            .into());
        }
        Ok((final_name, dest_path.display().to_string()))
    })
    .await
    .map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Storage,
            alolite_common::error::CoreErrorReason::FileDownloadWriteError,
            format!("file save task failed: {e}"),
        )
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "alolite-media-test-{label}-{}-{}",
            std::process::id(),
            TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn tiny_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn is_valid_cached_png_validates_format_without_false_positives() {
        let dir = temp_dir("valid-png");
        let valid = dir.join("ok.png");
        std::fs::write(&valid, tiny_png()).unwrap();
        assert!(is_valid_cached_png(&valid));

        let corrupt = dir.join("corrupt.png");
        std::fs::write(&corrupt, b"not-a-png").unwrap();
        assert!(!is_valid_cached_png(&corrupt));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn read_allowed_local_media_rejects_paths_outside_data_dir() {
        let data_dir = temp_dir("allowed-root");
        let outside_dir = temp_dir("outside-root");
        let inside_file = data_dir.join("inside.png");
        let outside_file = outside_dir.join("secret.png");
        std::fs::write(&inside_file, tiny_png()).unwrap();
        std::fs::write(&outside_file, tiny_png()).unwrap();

        assert!(read_allowed_local_media(&data_dir, &inside_file.to_string_lossy()).is_some());
        assert!(
            read_allowed_local_media(&data_dir, &format!("local://{}", inside_file.display()))
                .is_some()
        );
        assert!(read_allowed_local_media(&data_dir, &outside_file.to_string_lossy()).is_none());

        std::fs::remove_dir_all(&data_dir).unwrap();
        std::fs::remove_dir_all(&outside_dir).unwrap();
    }

    #[test]
    fn write_rendered_media_atomic_is_safe_under_concurrent_writes() {
        let dir = temp_dir("concurrent");
        let target = dir.join("ava_42.png");
        let png = Arc::new(tiny_png());
        let mut handles = Vec::new();
        for _ in 0..8 {
            let t = target.clone();
            let data = Arc::clone(&png);
            handles.push(std::thread::spawn(move || {
                for _ in 0..10 {
                    write_rendered_media_atomic(&t, &data).unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert!(is_valid_cached_png(&target));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prune_rendered_media_cache_evicts_oldest_and_stale_temps() {
        let dir = temp_dir("prune");
        let png = tiny_png();
        for i in 0..4 {
            let p = dir.join(format!("item_{i}.png"));
            std::fs::write(&p, &png).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stale_tmp = dir.join(".session-tmp-999-0");
        std::fs::write(&stale_tmp, b"partial").unwrap();

        prune_rendered_media_cache_with_limits(
            &dir,
            u64::MAX,
            2,
            std::time::Duration::from_secs(0),
        );

        assert!(!stale_tmp.exists(), "stale temp file should be cleaned");
        assert!(!dir.join("item_0.png").exists());
        assert!(!dir.join("item_1.png").exists());
        assert!(dir.join("item_2.png").exists());
        assert!(dir.join("item_3.png").exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn fetch_sticker_image_coalesces_concurrent_cold_requests_and_caches_warm_hits() {
        use crate::core::events::CoreEventSink;
        use alolite_common::data_dir::AppPaths;

        struct VecSink(StdMutex<Vec<CoreEvent>>);
        impl CoreEventSink for VecSink {
            fn emit(&self, ev: CoreEvent) {
                self.0.lock().unwrap().push(ev);
            }
        }

        let dir = temp_dir("coalesce");
        let paths = AppPaths::new(&dir);
        let src = paths.data_dir().join("src.png");
        let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([10, 20, 30, 255]));
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        std::fs::write(&src, png_bytes).unwrap();
        let url = format!("local://{}", src.display());

        let sink = Arc::new(VecSink(StdMutex::new(Vec::new())));
        let session = Session::new(paths.clone(), false, false).unwrap();
        let engine = CoreEngine::builder(session)
            .paths(paths.clone())
            .sink(sink.clone())
            .persist_settings(false)
            .build();

        let barrier = Arc::new(tokio::sync::Barrier::new(12));
        let mut handles = Vec::with_capacity(12);
        for _ in 0..12 {
            let eng = Arc::clone(&engine);
            let b = Arc::clone(&barrier);
            let u = url.clone();
            handles.push(tokio::spawn(async move {
                b.wait().await;
                eng.fetch_sticker_image("ava_coalesce".into(), u).await;
            }));
        }
        for h in handles {
            h.await.unwrap();
        }

        let ready_count = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(
                |e| matches!(e, CoreEvent::StickerImageReady { key, .. } if key == "ava_coalesce"),
            )
            .count();
        assert_eq!(ready_count, 1);
        assert!(engine.rendered_media.in_flight.lock().unwrap().is_empty());
        assert!(engine
            .rendered_media
            .lookup_verified("ava_coalesce")
            .is_some());

        // Subsequent warm hit emits immediately from verified hit cache.
        engine.fetch_sticker_image("ava_coalesce".into(), url).await;
        let ready_count_after = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(
                |e| matches!(e, CoreEvent::StickerImageReady { key, .. } if key == "ava_coalesce"),
            )
            .count();
        assert_eq!(ready_count_after, 2);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sanitize_download_filename_blocks_traversal_and_unsafe_chars() {
        assert_eq!(sanitize_download_filename("../../etc/passwd"), "passwd");
        assert_eq!(
            sanitize_download_filename(r"..\..\Windows\System32\evil.exe"),
            "evil.exe"
        );
        assert_eq!(
            sanitize_download_filename("report:2026*final?.pdf"),
            "report2026final.pdf"
        );
        assert_eq!(sanitize_download_filename(".."), "download");
        assert_eq!(sanitize_download_filename("."), "download");
        assert_eq!(sanitize_download_filename("   "), "download");
    }
}
