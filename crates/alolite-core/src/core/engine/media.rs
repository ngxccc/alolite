use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use super::CoreEngine;
use crate::core::events::CoreEvent;
use alolite_protocol::messaging::attachments::jxl_to_jpg_url;

const RENDERED_MEDIA_MAX_BYTES: u64 = 128 * 1024 * 1024;
const RENDERED_MEDIA_MAX_FILES: usize = 2_000;
const RENDERED_MEDIA_PRUNE_INTERVAL: u64 = 64;
const STALE_TEMP_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(300);
const RENDERED_MEDIA_HIT_TTL: std::time::Duration = std::time::Duration::from_secs(600);
pub(super) const MAX_ATTACHMENT_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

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
}

#[cfg(test)]
#[path = "media_tests.rs"]
mod tests;
