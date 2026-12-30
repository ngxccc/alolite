use std::sync::Arc;

use super::CoreEngine;
use crate::core::events::CoreEvent;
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

mod cache;
mod download;

pub(super) use cache::RenderedMediaCoordinator;
use cache::{
    is_valid_cached_png, maybe_prune_rendered_media_cache, read_allowed_local_media,
    write_rendered_media_atomic, InFlightAcquire,
};

async fn probe_cached_media_png(probe_path: std::path::PathBuf) -> bool {
    // Header-only validation on cached PNG avoids decoding full pixels on cold-process hit.
    // Corrupt cache entries are removed so execution falls through to re-fetch from source.
    match tokio::task::spawn_blocking(move || {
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
    }
}

fn encode_and_commit_media_png(
    mut dyn_img: image::DynamicImage,
    key_for_render: &str,
    cache_dir: &std::path::Path,
    cache_path: &std::path::Path,
) -> Option<(String, bool)> {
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
            image::imageops::resize(&cropped, 128, 128, image::imageops::FilterType::Triangle)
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
    if let Err(err) = write_rendered_media_atomic(cache_path, &png_bytes) {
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
    let evicted_any = maybe_prune_rendered_media_cache(cache_dir);
    Some((cache_path.to_string_lossy().into_owned(), evicted_any))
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

        let cache_hit = probe_cached_media_png(cache_path.clone()).await;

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
            let Ok(dyn_img) = alolite_services::thumbnail::decode_bounded_image(&bytes) else {
                if from_network {
                    cas_cache.remove_by_url(&fetch_url);
                }
                return None;
            };
            encode_and_commit_media_png(dyn_img, &key_for_render, &cache_dir, &cache_path)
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
}

#[cfg(test)]
mod tests {
    use super::cache::prune_rendered_media_cache_with_limits;
    use super::download::sanitize_download_filename;
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex as StdMutex;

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
