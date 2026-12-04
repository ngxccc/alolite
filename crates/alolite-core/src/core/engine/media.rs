use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::CoreEngine;
use crate::core::events::{CoreEvent, CoreImageData};
use crate::protocol::messaging::gifs::{
    fetch_external_trending_gifs, fetch_gif_categories, fetch_gifs_by_category,
    fetch_trending_gifs, search_external_gifs, search_gifs, DEFAULT_GIF_LIMIT,
};
use crate::protocol::messaging::links::parse_link_metadata;
use crate::protocol::messaging::stickers::{
    fetch_owned_sticker_packs, fetch_sticker_pack_items, fetch_sticker_store_packs,
    search_stickers_by_keyword,
};
use crate::protocol::session::{SessionError, SessionStatus};
use crate::storage::jxl_to_jpg_url;

impl CoreEngine {
    pub async fn fetch_sticker_image(&self, key: String, url: String) {
        let cache_dir = self.paths.stickers_cache_dir();
        let cache_path = cache_dir.join(format!("{key}.png"));
        let disk_path = cache_path.clone();
        let local_url =
            (!url.starts_with("http://") && !url.starts_with("https://")).then(|| url.clone());
        let local_read = tokio::task::spawn_blocking(move || {
            drop(std::fs::create_dir_all(&cache_dir));
            if let Ok(disk_bytes) = std::fs::read(&disk_path) {
                Some(disk_bytes)
            } else if let Some(path) = local_url {
                std::fs::read(&path).ok()
            } else {
                None
            }
        })
        .await
        .ok()
        .flatten();

        let (bytes_opt, from_network) = if let Some(disk_bytes) = local_read {
            (Some(disk_bytes), false)
        } else if !url.starts_with("http://") && !url.starts_with("https://") {
            (None, false)
        } else {
            let client = { self.session.lock().await.http.clone() };
            let fetch_url = jxl_to_jpg_url(&url);
            let body = match client.get(&fetch_url).send().await {
                Ok(resp) if resp.status().is_success() => resp.bytes().await.ok(),
                _ => None,
            };
            (body.map(|b| b.to_vec()), true)
        };
        let Some(bytes) = bytes_opt else {
            return;
        };

        let sink = Arc::clone(&self.sink);
        drop(
            tokio::task::spawn_blocking(move || {
                let Ok(mut dyn_img) = image::load_from_memory(&bytes) else {
                    if !from_network {
                        drop(std::fs::remove_file(&cache_path));
                    }
                    return;
                };
                if from_network {
                    drop(std::fs::write(&cache_path, &bytes));
                }
                if !key.starts_with("ava_")
                    && !key.starts_with("hd_")
                    && (dyn_img.width() > 720 || dyn_img.height() > 720)
                {
                    dyn_img = dyn_img.thumbnail(720, 720);
                }
                let mut rgba = dyn_img.to_rgba8();
                if key.starts_with("ava_") {
                    let side = rgba.width().min(rgba.height()).clamp(32, 160);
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
                let width = rgba.width();
                let height = rgba.height();
                let pixels = rgba.into_raw();
                sink.emit(CoreEvent::StickerImageReady {
                    key,
                    image: CoreImageData {
                        width,
                        height,
                        rgba: pixels,
                    },
                });
            })
            .await,
        );
    }

    pub async fn fetch_sticker_store(&self) {
        let s = self.session.lock().await.clone();
        match fetch_sticker_store_packs(&s).await {
            Ok(packs) => self.emit(CoreEvent::StickerStoreLoaded(packs)),
            Err(e) => {
                crate::logger::log_error("core::fetch_sticker_store", &e.to_string());
                self.emit(CoreEvent::StickerStoreLoaded(Vec::new()));
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không tải được kho nhãn dán: {e}"
                )));
            }
        }
    }

    pub async fn fetch_owned_sticker_packs(&self) {
        let s = self.session.lock().await.clone();
        match fetch_owned_sticker_packs(&s).await {
            Ok(packs) => self.emit(CoreEvent::OwnedStickerPacksLoaded(packs)),
            Err(e) => {
                crate::logger::log_error("core::fetch_owned_sticker_packs", &e.to_string());
                self.emit(CoreEvent::OwnedStickerPacksLoaded(Vec::new()));
            }
        }
    }

    pub async fn fetch_sticker_pack(&self, cate_id: u64, name: String) {
        let s = self.session.lock().await.clone();
        match fetch_sticker_pack_items(&s, cate_id, &name).await {
            Ok(items) => self.emit(CoreEvent::StickerPackItemsLoaded {
                cate_id,
                name,
                items,
            }),
            Err(e) => {
                crate::logger::log_error("core::fetch_sticker_pack", &e.to_string());
                self.emit(CoreEvent::StatusUpdate(format!(
                    "Không tải được bộ nhãn \"{name}\": {e}"
                )));
            }
        }
    }

    pub async fn search_stickers(&self, keyword: String) {
        let s = self.session.lock().await.clone();
        match search_stickers_by_keyword(&s, &keyword).await {
            Ok(items) => {
                self.emit(CoreEvent::StickerSearchResults { keyword, items });
            }
            Err(e) => {
                crate::logger::log_error("core::search_stickers", &e.to_string());
                self.emit(CoreEvent::StickerSearchResults {
                    keyword,
                    items: Vec::new(),
                });
            }
        }
    }

    pub async fn suggest_composer_stickers(&self, keyword: String) {
        let s = self.session.lock().await.clone();
        let items = search_stickers_by_keyword(&s, &keyword)
            .await
            .unwrap_or_default();
        self.emit(CoreEvent::ComposerStickerSuggestions { keyword, items });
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
        let s = self.session.lock().await.clone();
        let start_epoch = self.store.current_epoch();
        let res = fetch_trending_gifs(&s, offset, effective_limit).await;
        let ext_items = if offset == 0 && !settings.gif_external_api_key.trim().is_empty() {
            fetch_external_trending_gifs(&s.http, &settings.gif_external_api_key, effective_limit)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok(mut items) => {
                let has_more = items.len() >= effective_limit as usize;
                items.extend(ext_items);
                self.emit(CoreEvent::TrendingGifsLoaded {
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                crate::logger::log_error("core::fetch_trending_gifs", &e.to_string());
                if !ext_items.is_empty() {
                    self.emit(CoreEvent::TrendingGifsLoaded {
                        items: ext_items,
                        offset,
                        has_more: false,
                        error: None,
                    });
                    return;
                }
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
                if expired {
                    self.handle_expired_session("Không thể tải GIF vì phiên zpw_sek đã hết hạn")
                        .await;
                }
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
        let s = self.session.lock().await.clone();
        let start_epoch = self.store.current_epoch();
        let res = search_gifs(&s, &keyword, offset, effective_limit).await;
        let ext_items = if offset == 0 && !settings.gif_external_api_key.trim().is_empty() {
            search_external_gifs(
                &s.http,
                &settings.gif_external_api_key,
                &keyword,
                effective_limit,
            )
            .await
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        if self.store.current_epoch() != start_epoch {
            return;
        }
        match res {
            Ok(mut items) => {
                let has_more = items.len() >= effective_limit as usize;
                items.extend(ext_items);
                self.emit(CoreEvent::GifSearchResults {
                    keyword,
                    items,
                    offset,
                    has_more,
                    error: None,
                });
            }
            Err(e) => {
                crate::logger::log_error("core::search_gifs", &e.to_string());
                if !ext_items.is_empty() {
                    self.emit(CoreEvent::GifSearchResults {
                        keyword,
                        items: ext_items,
                        offset,
                        has_more: false,
                        error: None,
                    });
                    return;
                }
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
                if expired {
                    self.handle_expired_session("Không thể tìm GIF vì phiên zpw_sek đã hết hạn")
                        .await;
                }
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
        let s = self.session.lock().await.clone();
        let start_epoch = self.store.current_epoch();
        let res = fetch_gif_categories(&s, 0, 30).await;
        if self.store.current_epoch() != start_epoch {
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
                crate::logger::log_error("core::fetch_gif_categories", &e.to_string());
                let expired = SessionStatus::from_error(&e) == SessionStatus::Expired;
                self.emit(CoreEvent::GifCategoriesLoaded {
                    categories: Vec::new(),
                    error: Some("Không thể tải danh mục GIF.".into()),
                });
                if expired {
                    self.handle_expired_session("Không thể tải danh mục GIF vì phiên đã hết hạn")
                        .await;
                }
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
        let settings = self.settings();
        let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
        let s = self.session.lock().await.clone();
        let start_epoch = self.store.current_epoch();
        let res = fetch_gifs_by_category(&s, cate_id, offset, effective_limit).await;
        if self.store.current_epoch() != start_epoch {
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
                    let ext_items =
                        if offset == 0 && !settings.gif_external_api_key.trim().is_empty() {
                            search_external_gifs(
                                &s.http,
                                &settings.gif_external_api_key,
                                &name,
                                effective_limit,
                            )
                            .await
                            .unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                    if self.store.current_epoch() != start_epoch {
                        return;
                    }
                    match fallback {
                        Ok(mut items) => {
                            items.extend(ext_items);
                            Ok(items)
                        }
                        Err(fallback_err) if !ext_items.is_empty() => {
                            crate::logger::log_error(
                                "core::fetch_gifs_by_category_fallback",
                                &fallback_err.to_string(),
                            );
                            Ok(ext_items)
                        }
                        Err(fallback_err) => Err(fallback_err),
                    }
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
                crate::logger::log_error("core::fetch_gifs_by_category", &e.to_string());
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
                if expired {
                    self.handle_expired_session("Không thể tải GIF vì phiên zpw_sek đã hết hạn")
                        .await;
                }
            }
        }
    }

    pub async fn parse_link_preview(&self, url: &str) {
        let s = self.session.lock().await.clone();
        if let Ok(meta) = parse_link_metadata(&s, url).await {
            self.emit(CoreEvent::LinkPreviewReady(meta));
        }
    }

    pub async fn download_file(&self, url: String, file_name: String, download_dir: String) {
        let client = { self.session.lock().await.http.clone() };
        let res =
            download_attachment_with_original_name(&client, &url, &file_name, &download_dir).await;
        self.emit(CoreEvent::FileDownloaded(res));
    }
}

async fn download_attachment_with_original_name(
    client: &reqwest::Client,
    url: &str,
    file_name: &str,
    download_dir: &str,
) -> std::result::Result<(String, String), String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Không thể kết nối tải tệp: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Máy chủ trả về mã lỗi HTTP {}", resp.status()));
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

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Lỗi nhận dữ liệu tệp: {e}"))?;

    let dir = PathBuf::from(download_dir);
    let resolved_name_clone = resolved_name.clone();
    tokio::task::spawn_blocking(move || {
        drop(std::fs::create_dir_all(&dir));
        let mut dest_path = dir.join(&resolved_name_clone);
        let mut counter = 1;
        let file_stem = Path::new(&resolved_name_clone)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("file");
        let extension = Path::new(&resolved_name_clone)
            .extension()
            .and_then(|e| e.to_str());

        while dest_path.exists() {
            let next_name = match extension {
                Some(ext) => format!("{file_stem}_{counter}.{ext}"),
                None => format!("{file_stem}_{counter}"),
            };
            dest_path = dir.join(next_name);
            counter += 1;
        }

        let final_name = dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&resolved_name_clone)
            .to_string();

        std::fs::write(&dest_path, &bytes).map_err(|e| format!("Lỗi ghi tệp xuống máy: {e}"))?;
        Ok((final_name, dest_path.display().to_string()))
    })
    .await
    .map_err(|e| format!("Lỗi tác vụ lưu file: {e}"))?
}
