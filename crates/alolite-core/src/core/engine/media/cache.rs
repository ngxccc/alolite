use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

const RENDERED_MEDIA_MAX_BYTES: u64 = 128 * 1024 * 1024;
const RENDERED_MEDIA_MAX_FILES: usize = 2_000;
const RENDERED_MEDIA_PRUNE_INTERVAL: u64 = 64;
const STALE_TEMP_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(300);
const RENDERED_MEDIA_HIT_TTL: std::time::Duration = std::time::Duration::from_secs(600);

static RENDERED_MEDIA_WRITE_COUNT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(super) fn is_valid_cached_png(path: &Path) -> bool {
    let Ok(reader) = image::ImageReader::open(path) else {
        return false;
    };
    let Ok(reader) = reader.with_guessed_format() else {
        return false;
    };
    reader.format() == Some(image::ImageFormat::Png) && reader.into_dimensions().is_ok()
}

pub(super) fn read_allowed_local_media(data_dir: &Path, raw_url: &str) -> Option<Vec<u8>> {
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

pub(super) fn write_rendered_media_atomic(
    cache_path: &Path,
    png_bytes: &[u8],
) -> anyhow::Result<()> {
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

pub(super) fn prune_rendered_media_cache_with_limits(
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

pub(super) fn maybe_prune_rendered_media_cache(cache_dir: &Path) -> bool {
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

pub(super) enum InFlightAcquire {
    Leader(InFlightRenderGuard),
    Waiter(InFlightRenderRx),
}

pub(super) struct InFlightRenderGuard {
    coordinator: Arc<RenderedMediaCoordinator>,
    key: String,
    tx: Option<tokio::sync::watch::Sender<Option<Option<String>>>>,
}

impl InFlightRenderGuard {
    pub(super) fn finish(mut self, result: Option<String>) {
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
pub(in crate::core::engine) struct RenderedMediaCoordinator {
    // Short-critical-section caches; neither lock is ever held across `.await` or nested.
    verified_hits: StdMutex<RenderedMediaHitCache>,
    pub(super) in_flight: StdMutex<HashMap<String, InFlightRenderRx>>,
}

impl RenderedMediaCoordinator {
    pub(in crate::core::engine) fn new() -> Self {
        Self::default()
    }

    pub(in crate::core::engine) fn clear(&self) {
        self.verified_hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    pub(super) fn lookup_verified(&self, key: &str) -> Option<String> {
        self.verified_hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
    }

    pub(super) fn record_verified(&self, key: String, path: String, evicted_any: bool) {
        let mut hits = self
            .verified_hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if evicted_any {
            hits.clear();
        }
        hits.insert(key, path);
    }

    pub(super) fn acquire_in_flight(self: &Arc<Self>, key: &str) -> InFlightAcquire {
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
