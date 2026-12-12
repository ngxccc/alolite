use std::collections::HashMap;
use std::future::Future;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use tokio::sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};

use crate::common::logger::log_error;
use crate::services::media_resources::{read_bounded_response, MediaError, DISK_BUDGET};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

const MAX_REF_BYTES: u64 = 128;
const MAX_REDIRECTS: usize = 5;
const FETCH_REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const FETCH_TOTAL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasStoreOutcome {
    pub hash: String,
    pub path: PathBuf,
    pub written_blob: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasFetchResult {
    pub bytes: Vec<u8>,
    pub hash: String,
    pub from_cache: bool,
    pub written_blob: bool,
}

/// Hash-based Content-Addressable Storage (CAS) disk cache.
///
/// Layout under `root`:
/// - `blobs/<2-hex-prefix>/<sha256>.blob`
/// - `urls/<sha256(url)>.ref` -> `<content_sha256>`
#[derive(Debug, Clone)]
struct CasLruEntry {
    path: PathBuf,
    size: u64,
    last_used: u64,
}

#[derive(Debug, Default)]
struct CasLruIndex {
    entries: HashMap<String, CasLruEntry>,
    total_bytes: u64,
    tick: u64,
}

impl CasLruIndex {
    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }

    fn touch(&mut self, hash: &str) {
        let now = self.next_tick();
        if let Some(entry) = self.entries.get_mut(hash) {
            entry.last_used = now;
        }
    }

    fn insert(&mut self, hash: String, path: PathBuf, size: u64) {
        let now = self.next_tick();
        if let Some(prev) = self.entries.insert(
            hash,
            CasLruEntry {
                path,
                size,
                last_used: now,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size);
        }
        self.total_bytes = self.total_bytes.saturating_add(size);
    }

    fn remove(&mut self, hash: &str) {
        if let Some(prev) = self.entries.remove(hash) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.size);
        }
    }
}

pub struct CasDiskCache {
    root: PathBuf,
    budget_bytes: u64,
    index: StdMutex<Option<CasLruIndex>>,
}

impl CasDiskCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            budget_bytes: DISK_BUDGET,
            index: StdMutex::new(None),
        }
    }

    pub fn with_budget(root: impl Into<PathBuf>, budget_bytes: u64) -> Self {
        Self {
            root: root.into(),
            budget_bytes: budget_bytes.max(1),
            index: StdMutex::new(None),
        }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn content_hash(bytes: &[u8]) -> String {
        crate::common::hex_lower(&Sha256::digest(bytes))
    }

    #[must_use]
    pub fn blob_path(&self, content_hash: &str) -> PathBuf {
        if let Some(path) = self.try_blob_path(content_hash) {
            return path;
        }
        self.root.join("blobs").join("00").join("invalid.blob")
    }

    fn try_blob_path(&self, content_hash: &str) -> Option<PathBuf> {
        if !is_valid_sha256_hex(content_hash) {
            return None;
        }
        let prefix = content_hash.get(..2)?;
        Some(
            self.root
                .join("blobs")
                .join(prefix)
                .join(format!("{content_hash}.blob")),
        )
    }

    #[must_use]
    pub fn url_ref_path(&self, url: &str) -> PathBuf {
        let url_hash = Self::content_hash(url.as_bytes());
        self.root.join("urls").join(format!("{url_hash}.ref"))
    }

    pub fn get_by_url(&self, url: &str) -> Option<(String, Vec<u8>)> {
        self.get_by_url_bounded(url, usize::MAX)
    }

    pub fn get_by_url_bounded(&self, url: &str, max_bytes: usize) -> Option<(String, Vec<u8>)> {
        let ref_path = self.url_ref_path(url);
        let raw_hash = read_private_regular_string(&ref_path, MAX_REF_BYTES).ok()?;
        let hash = raw_hash.trim();
        let Some(blob_path) = self.try_blob_path(hash) else {
            remove_file_best_effort(&ref_path);
            return None;
        };
        let Ok(bytes) = read_private_regular_bytes(&blob_path, max_bytes as u64) else {
            remove_file_best_effort(&ref_path);
            return None;
        };
        if Self::content_hash(&bytes) != hash {
            remove_file_best_effort(&blob_path);
            remove_file_best_effort(&ref_path);
            self.remove_from_index_if_loaded(hash);
            return None;
        }
        self.touch_in_index_if_loaded(hash);
        Some((hash.to_owned(), bytes))
    }

    pub fn remove_by_url(&self, url: &str) {
        let ref_path = self.url_ref_path(url);
        remove_file_best_effort(&ref_path);
    }

    pub fn put_bytes(&self, bytes: &[u8]) -> Result<CasStoreOutcome, MediaError> {
        let hash = Self::content_hash(bytes);
        let blob_path = self.try_blob_path(&hash).ok_or(MediaError::Io)?;
        if is_regular_non_symlink(&blob_path) {
            self.touch_in_index_if_loaded(&hash);
            return Ok(CasStoreOutcome {
                hash,
                path: blob_path,
                written_blob: false,
            });
        }

        if let Some(parent) = blob_path.parent() {
            ensure_private_dir_tree(&self.root, parent)?;
        }

        let written_blob = write_atomic_if_absent(&blob_path, bytes)?;
        if written_blob {
            self.record_and_enforce_budget_best_effort(&hash, &blob_path, bytes.len() as u64);
        } else {
            self.touch_in_index_if_loaded(&hash);
        }
        Ok(CasStoreOutcome {
            hash,
            path: blob_path,
            written_blob,
        })
    }

    pub fn put_for_url(&self, url: &str, bytes: &[u8]) -> Result<CasStoreOutcome, MediaError> {
        let outcome = self.put_bytes(bytes)?;
        self.link_url_to_hash(url, &outcome.hash)?;
        Ok(outcome)
    }

    /// Associates a remote URL with an existing CAS content hash without rewriting the blob.
    pub fn link_url_to_hash(&self, url: &str, content_hash: &str) -> Result<(), MediaError> {
        if !is_valid_sha256_hex(content_hash) {
            return Err(MediaError::Io);
        }
        let ref_path = self.url_ref_path(url);
        if let Some(parent) = ref_path.parent() {
            ensure_private_dir_tree(&self.root, parent)?;
        }
        write_atomic_replace(&ref_path, content_hash.as_bytes())
    }

    pub fn clear(&self) {
        if self.root.exists() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort CAS directory wipe"
            )]
            let _ = std::fs::remove_dir_all(&self.root);
        }
        let mut guard = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = None;
    }

    fn touch_in_index_if_loaded(&self, hash: &str) {
        let mut guard = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(idx) = guard.as_mut() {
            idx.touch(hash);
        }
    }

    fn remove_from_index_if_loaded(&self, hash: &str) {
        let mut guard = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(idx) = guard.as_mut() {
            idx.remove(hash);
        }
    }

    fn scan_disk_index(&self) -> CasLruIndex {
        let mut idx = CasLruIndex::default();
        let blobs_dir = self.root.join("blobs");
        let Ok(prefixes) = std::fs::read_dir(&blobs_dir) else {
            return idx;
        };
        let mut scanned: Vec<(String, PathBuf, u64, SystemTime)> = Vec::new();
        for prefix_entry in prefixes.flatten() {
            let prefix_path = prefix_entry.path();
            let Ok(files) = std::fs::read_dir(&prefix_path) else {
                continue;
            };
            for file_entry in files.flatten() {
                let path = file_entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() || !meta.is_file() {
                    continue;
                }
                let Some(hash) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !is_valid_sha256_hex(hash) {
                    continue;
                }
                let size = meta.len();
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                scanned.push((hash.to_owned(), path, size, modified));
            }
        }
        // Seed initial LRU recency order from on-disk mtime (oldest first -> lowest tick).
        scanned.sort_by_key(|entry| entry.3);
        for (hash, path, size, _) in scanned {
            idx.insert(hash, path, size);
        }
        idx
    }

    fn record_and_enforce_budget_best_effort(&self, hash: &str, blob_path: &Path, size: u64) {
        let evicted_hashes = {
            let mut guard = self
                .index
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let idx = guard.get_or_insert_with(|| self.scan_disk_index());
            idx.insert(hash.to_owned(), blob_path.to_path_buf(), size);

            if idx.total_bytes <= self.budget_bytes {
                return;
            }

            let mut candidates: Vec<(u64, String, PathBuf)> = idx
                .entries
                .iter()
                .filter(|(h, _)| h.as_str() != hash)
                .map(|(h, e)| (e.last_used, h.clone(), e.path.clone()))
                .collect();
            candidates.sort_by_key(|c| c.0);

            let mut evicted = Vec::new();
            for (_, cand_hash, cand_path) in candidates {
                if idx.total_bytes <= self.budget_bytes {
                    break;
                }
                match std::fs::remove_file(&cand_path) {
                    Ok(()) => {
                        idx.remove(&cand_hash);
                        evicted.push(cand_hash);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        idx.remove(&cand_hash);
                        evicted.push(cand_hash);
                    }
                    Err(_) => {}
                }
            }
            evicted
        };

        if !evicted_hashes.is_empty() {
            self.prune_dangling_refs(&evicted_hashes);
        }
    }

    fn prune_dangling_refs(&self, evicted_hashes: &[String]) {
        let urls_dir = self.root.join("urls");
        let Ok(refs) = std::fs::read_dir(&urls_dir) else {
            return;
        };
        for entry in refs.flatten() {
            let path = entry.path();
            let Ok(content) = read_private_regular_string(&path, MAX_REF_BYTES) else {
                continue;
            };
            let target = content.trim();
            if evicted_hashes.iter().any(|h| h == target) {
                remove_file_best_effort(&path);
            }
        }
    }
}

struct InFlightGuard<'a> {
    pipeline: &'a MediaDownloadPipeline,
    url: String,
    lock: Arc<AsyncMutex<()>>,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.pipeline.prune_url_lock(&self.url, &self.lock);
    }
}

/// Total in-flight media download byte budget across concurrent fetches (48 MiB).
pub const DEFAULT_MEDIA_BYTE_BUDGET: usize = 48 * 1024 * 1024;
const BUDGET_PAGE_BYTES: usize = 4096;

/// Async byte-budgeted admission controller capping total concurrent media download RAM.
pub struct MediaByteBudget {
    semaphore: Arc<Semaphore>,
    total_pages: u32,
}

impl MediaByteBudget {
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        let total_pages = max_bytes
            .div_ceil(BUDGET_PAGE_BYTES)
            .clamp(1, u32::MAX as usize) as u32;
        Self {
            semaphore: Arc::new(Semaphore::new(total_pages as usize)),
            total_pages,
        }
    }

    #[must_use]
    pub fn available_bytes(&self) -> usize {
        self.semaphore
            .available_permits()
            .saturating_mul(BUDGET_PAGE_BYTES)
    }

    pub async fn reserve(
        &self,
        estimated_bytes: usize,
    ) -> Result<OwnedSemaphorePermit, MediaError> {
        let pages = estimated_bytes
            .div_ceil(BUDGET_PAGE_BYTES)
            .clamp(1, self.total_pages as usize) as u32;
        Arc::clone(&self.semaphore)
            .acquire_many_owned(pages)
            .await
            .map_err(|_err| MediaError::Cancelled)
    }
}

/// Semaphore-bounded async download pipeline with singleflight URL deduplication and CAS disk cache.
pub struct MediaDownloadPipeline {
    cache: Arc<CasDiskCache>,
    semaphore: Arc<Semaphore>,
    byte_budget: MediaByteBudget,
    in_flight: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    http_client: OnceLock<reqwest::Client>,
}

impl MediaDownloadPipeline {
    pub fn new(cache_root: impl Into<PathBuf>, max_concurrent: usize) -> Self {
        Self {
            cache: Arc::new(CasDiskCache::new(cache_root)),
            semaphore: Arc::new(Semaphore::new(max_concurrent.max(1))),
            byte_budget: MediaByteBudget::new(DEFAULT_MEDIA_BYTE_BUDGET),
            in_flight: StdMutex::new(HashMap::new()),
            http_client: OnceLock::new(),
        }
    }

    #[must_use]
    pub fn cache(&self) -> &Arc<CasDiskCache> {
        &self.cache
    }

    pub async fn acquire_permit(&self) -> Result<OwnedSemaphorePermit, MediaError> {
        Arc::clone(&self.semaphore)
            .acquire_owned()
            .await
            .map_err(|_err| MediaError::Cancelled)
    }

    fn media_http_client(&self) -> &reqwest::Client {
        self.http_client.get_or_init(|| {
            #[allow(
                clippy::expect_used,
                reason = "static reqwest client builder config is infallible"
            )]
            build_ssrf_safe_client(None, MAX_REDIRECTS)
                .expect("failed to build SSRF-safe media HTTP client")
        })
    }

    fn url_lock(&self, url: &str) -> Arc<AsyncMutex<()>> {
        let mut guard = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .entry(url.to_owned())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    fn prune_url_lock(&self, url: &str, lock: &Arc<AsyncMutex<()>>) {
        let mut guard = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = guard.get(url) {
            if Arc::ptr_eq(existing, lock) && Arc::strong_count(existing) == 2 {
                guard.remove(url);
            }
        }
    }

    pub async fn fetch_or_get<F, Fut>(
        &self,
        url: &str,
        fetcher: F,
    ) -> Result<CasFetchResult, MediaError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<u8>, MediaError>>,
    {
        self.fetch_or_get_bounded(url, usize::MAX, fetcher).await
    }

    pub async fn fetch_or_get_bounded<F, Fut>(
        &self,
        url: &str,
        max_bytes: usize,
        fetcher: F,
    ) -> Result<CasFetchResult, MediaError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<u8>, MediaError>>,
    {
        let already_in_flight = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(url);
        if !already_in_flight {
            if let Some(hit) = self.read_cached_by_url(url, max_bytes).await {
                return Ok(hit);
            }
        }

        let in_flight_guard = InFlightGuard {
            pipeline: self,
            url: url.to_owned(),
            lock: self.url_lock(url),
        };
        let _url_guard = in_flight_guard.lock.lock().await;

        if let Some(hit) = self.read_cached_by_url(url, max_bytes).await {
            return Ok(hit);
        }

        let permit = self.acquire_permit().await?;
        // Cap reservation per fetch so a single large file never deadlocks the 48 MiB budget.
        let reserve_hint = max_bytes.min(4 * 1024 * 1024);
        let budget_permit = self.byte_budget.reserve(reserve_hint).await?;
        let bytes = fetcher().await?;
        drop(budget_permit);
        drop(permit);

        if bytes.len() > max_bytes {
            return Err(MediaError::TooLarge);
        }

        let cache = Arc::clone(&self.cache);
        let url_owned = url.to_owned();
        let (outcome, bytes) = tokio::task::spawn_blocking(move || {
            let outcome = cache.put_for_url(&url_owned, &bytes)?;
            Ok::<_, MediaError>((outcome, bytes))
        })
        .await
        .map_err(|_err| MediaError::Io)??;

        Ok(CasFetchResult {
            bytes,
            hash: outcome.hash,
            from_cache: false,
            written_blob: outcome.written_blob,
        })
    }

    pub async fn fetch_bytes(
        &self,
        _client: &reqwest::Client,
        url: &str,
        limit: usize,
    ) -> Result<Vec<u8>, MediaError> {
        validate_media_url(url)?;
        let media_client = self.media_http_client();
        let res = self
            .fetch_or_get_bounded(url, limit, || async {
                let operation = async {
                    let resp = media_client
                        .get(url)
                        .timeout(FETCH_REQUEST_TIMEOUT)
                        .send()
                        .await
                        .map_err(|err| {
                            if err.is_timeout() {
                                MediaError::Timeout
                            } else {
                                MediaError::Offline
                            }
                        })?;
                    read_bounded_response(resp, limit).await
                };
                #[allow(
                    clippy::map_err_ignore,
                    reason = "tokio Elapsed maps directly to MediaError::Timeout"
                )]
                tokio::time::timeout(FETCH_TOTAL_TIMEOUT, operation)
                    .await
                    .map_err(|_| MediaError::Timeout)?
            })
            .await?;
        Ok(res.bytes)
    }

    async fn read_cached_by_url(&self, url: &str, max_bytes: usize) -> Option<CasFetchResult> {
        let cache = Arc::clone(&self.cache);
        let url_owned = url.to_owned();
        let cached =
            tokio::task::spawn_blocking(move || cache.get_by_url_bounded(&url_owned, max_bytes))
                .await
                .ok()
                .flatten()?;
        Some(CasFetchResult {
            bytes: cached.1,
            hash: cached.0,
            from_cache: true,
            written_blob: false,
        })
    }
}

#[derive(Debug, Default)]
pub struct PublicDnsResolver;

impl reqwest::dns::Resolve for PublicDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let resolved = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|err| -> Box<dyn std::error::Error + Send + Sync> { Box::new(err) })?;
            let addrs: Vec<std::net::SocketAddr> = resolved.collect();
            if addrs.is_empty() || addrs.iter().any(|addr| is_non_public_ip(addr.ip())) {
                let err: Box<dyn std::error::Error + Send + Sync> = Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "blocked connection to non-public IP address",
                ));
                return Err(err);
            }
            let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

pub fn build_ssrf_safe_client(
    timeout: Option<Duration>,
    max_redirects: usize,
) -> Result<reqwest::Client, reqwest::Error> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_redirects {
            return attempt.stop();
        }
        if validate_media_url(attempt.url().as_str()).is_err() {
            return attempt.error("blocked redirect target");
        }
        attempt.follow()
    });
    let mut builder = reqwest::Client::builder()
        .cookie_store(false)
        .dns_resolver(Arc::new(PublicDnsResolver))
        .redirect(policy)
        .connect_timeout(Duration::from_secs(10));
    if let Some(t) = timeout {
        builder = builder.timeout(t);
    }
    builder.build()
}

pub fn validate_media_url(raw_url: &str) -> Result<(), MediaError> {
    let parsed = reqwest::Url::parse(raw_url).map_err(|_err| MediaError::NotFound)?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(MediaError::NotFound);
    }
    let Some(host) = parsed.host_str() else {
        return Err(MediaError::NotFound);
    };
    let lower_host = host.to_ascii_lowercase();
    let trimmed_host = lower_host.trim_end_matches('.');
    if trimmed_host == "localhost" || trimmed_host.ends_with(".localhost") {
        return Err(MediaError::NotFound);
    }
    let stripped = trimmed_host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = stripped.parse::<IpAddr>() {
        if is_non_public_ip(ip) {
            return Err(MediaError::NotFound);
        }
    }
    Ok(())
}

pub fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_non_public_ip(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn is_regular_non_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|meta| !meta.file_type().is_symlink() && meta.is_file())
        .unwrap_or(false)
}

fn read_private_regular_bytes(path: &Path, max_len: u64) -> Result<Vec<u8>, MediaError> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(MediaError::Io);
    }
    if meta.len() > max_len {
        return Err(MediaError::TooLarge);
    }
    Ok(std::fs::read(path)?)
}

fn read_private_regular_string(path: &Path, max_len: u64) -> Result<String, MediaError> {
    let bytes = read_private_regular_bytes(path, max_len)?;
    String::from_utf8(bytes).map_err(|_err| MediaError::Io)
}

fn remove_file_best_effort(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort CAS entry cleanup"
    )]
    let _ = std::fs::remove_file(path);
}

fn ensure_private_dir_tree(root: &Path, leaf: &Path) -> Result<(), MediaError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(leaf)?;
    enforce_private_dir_permissions(root);
    let mut cursor = leaf;
    while cursor != root {
        enforce_private_dir_permissions(cursor);
        let Some(parent) = cursor.parent() else {
            break;
        };
        cursor = parent;
    }
    Ok(())
}

fn enforce_private_dir_permissions(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort private permission hardening on CAS directory"
        )]
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

fn temp_file_path(dest: &Path) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cas_obj");
    dest.with_file_name(format!(".{file_name}.{}.{seq}.tmp", std::process::id()))
}

fn write_temp_file(tmp_path: &Path, bytes: &[u8]) -> Result<(), MediaError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn write_atomic_if_absent(dest: &Path, bytes: &[u8]) -> Result<bool, MediaError> {
    if is_regular_non_symlink(dest) {
        return Ok(false);
    }
    let tmp = temp_file_path(dest);
    if let Err(err) = write_temp_file(&tmp, bytes) {
        remove_file_best_effort(&tmp);
        return Err(err);
    }
    match std::fs::rename(&tmp, dest) {
        Ok(()) => Ok(true),
        Err(err) => {
            remove_file_best_effort(&tmp);
            if is_regular_non_symlink(dest) {
                Ok(false)
            } else {
                log_error("CAS blob atomic rename", &err.to_string());
                Err(MediaError::Io)
            }
        }
    }
}

fn write_atomic_replace(dest: &Path, bytes: &[u8]) -> Result<(), MediaError> {
    let tmp = temp_file_path(dest);
    if let Err(err) = write_temp_file(&tmp, bytes) {
        remove_file_best_effort(&tmp);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp, dest) {
        remove_file_best_effort(&tmp);
        log_error("CAS ref atomic rename", &err.to_string());
        return Err(MediaError::Io);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::sync::Barrier;

    #[test]
    fn cas_store_deduplicates_identical_content_writes() {
        let dir = tempfile::tempdir().unwrap();
        let cache = CasDiskCache::new(dir.path());
        let payload = b"zalo-sticker-png-bytes".to_vec();

        let first = cache.put_bytes(&payload).unwrap();
        assert!(first.written_blob);
        assert!(first.path.is_file());
        let prefix = first.hash.get(..2).unwrap();
        assert!(first.path.ends_with(
            Path::new("blobs")
                .join(prefix)
                .join(format!("{}.blob", first.hash))
        ));

        let second = cache.put_bytes(&payload).unwrap();
        assert!(!second.written_blob);
        assert_eq!(second.hash, first.hash);
        assert_eq!(second.path, first.path);

        let different = cache.put_bytes(b"different-media-bytes").unwrap();
        assert!(different.written_blob);
        assert_ne!(different.hash, first.hash);
    }

    #[tokio::test]
    async fn pipeline_caps_concurrent_downloads_with_semaphore() {
        let dir = tempfile::tempdir().unwrap();
        let pipeline = Arc::new(MediaDownloadPipeline::new(dir.path(), 2));
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let start_barrier = Arc::new(Barrier::new(8));

        let mut handles = Vec::new();
        for idx in 0..8_u32 {
            let p = Arc::clone(&pipeline);
            let act = Arc::clone(&active);
            let max_act = Arc::clone(&max_active);
            let barrier = Arc::clone(&start_barrier);
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                let url = format!("https://cdn.example.test/media/{idx}.png");
                p.fetch_or_get(&url, move || {
                    let act = Arc::clone(&act);
                    let max_act = Arc::clone(&max_act);
                    async move {
                        let now = act.fetch_add(1, Ordering::SeqCst) + 1;
                        max_act.fetch_max(now, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        act.fetch_sub(1, Ordering::SeqCst);
                        Ok(format!("payload-{idx}").into_bytes())
                    }
                })
                .await
            }));
        }

        for h in handles {
            let res = h.await.unwrap().unwrap();
            assert!(!res.from_cache);
            assert!(res.written_blob);
        }
        assert!(max_active.load(Ordering::SeqCst) <= 2);
        assert_eq!(max_active.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn pipeline_deduplicates_concurrent_and_repeated_url_fetches() {
        let dir = tempfile::tempdir().unwrap();
        let pipeline = Arc::new(MediaDownloadPipeline::new(dir.path(), 4));
        let fetch_count = Arc::new(AtomicUsize::new(0));
        let start_barrier = Arc::new(Barrier::new(4));
        let url = "https://cdn.example.test/stickers/42.png";

        let mut handles = Vec::new();
        for _ in 0..4 {
            let p = Arc::clone(&pipeline);
            let fc = Arc::clone(&fetch_count);
            let barrier = Arc::clone(&start_barrier);
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                p.fetch_or_get(url, move || {
                    let fc = Arc::clone(&fc);
                    async move {
                        fc.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        Ok(b"shared-sticker-bytes".to_vec())
                    }
                })
                .await
            }));
        }

        for h in handles {
            let res = h.await.unwrap().unwrap();
            assert_eq!(res.bytes, b"shared-sticker-bytes");
        }
        assert_eq!(fetch_count.load(Ordering::SeqCst), 1);

        let repeat = pipeline
            .fetch_or_get(url, || async {
                fetch_count.fetch_add(1, Ordering::SeqCst);
                Ok(b"should-not-run".to_vec())
            })
            .await
            .unwrap();
        assert!(repeat.from_cache);
        assert!(!repeat.written_blob);
        assert_eq!(repeat.bytes, b"shared-sticker-bytes");
        assert_eq!(fetch_count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn pipeline_deduplicates_distinct_urls_with_identical_content() {
        let dir = tempfile::tempdir().unwrap();
        let pipeline = MediaDownloadPipeline::new(dir.path(), 4);
        let shared = b"identical-content-across-urls".to_vec();

        let first = pipeline
            .fetch_or_get("https://cdn.example.test/a.png", || async {
                Ok(shared.clone())
            })
            .await
            .unwrap();
        assert!(!first.from_cache);
        assert!(first.written_blob);

        let second = pipeline
            .fetch_or_get("https://cdn.example.test/b.png", || async {
                Ok(shared.clone())
            })
            .await
            .unwrap();
        assert!(!second.from_cache);
        assert!(!second.written_blob);
        assert_eq!(second.hash, first.hash);
    }

    #[tokio::test]
    async fn pipeline_cleans_up_in_flight_on_cancellation_and_allows_retry_after_error() {
        let dir = tempfile::tempdir().unwrap();
        let pipeline = Arc::new(MediaDownloadPipeline::new(dir.path(), 1));
        let url = "https://cdn.example.test/cancel-retry.png";

        let p_clone = Arc::clone(&pipeline);
        let handle = tokio::spawn(async move {
            p_clone
                .fetch_or_get(url, || async {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    Ok(b"late".to_vec())
                })
                .await
        });
        tokio::time::sleep(Duration::from_millis(15)).await;
        handle.abort();
        assert!(handle.await.unwrap_err().is_cancelled());

        assert!(pipeline.in_flight.lock().unwrap().is_empty());

        let err = pipeline
            .fetch_or_get(url, || async { Err(MediaError::Http(503)) })
            .await
            .unwrap_err();
        assert_eq!(err, MediaError::Http(503));
        assert!(pipeline.in_flight.lock().unwrap().is_empty());
        assert!(pipeline.cache().get_by_url(url).is_none());

        let ok = pipeline
            .fetch_or_get(url, || async { Ok(b"recovered".to_vec()) })
            .await
            .unwrap();
        assert_eq!(ok.bytes, b"recovered");
        assert!(!ok.from_cache);
    }

    #[test]
    fn cas_store_evicts_corrupt_entries_and_enforces_budget() {
        let dir = tempfile::tempdir().unwrap();
        let cache = CasDiskCache::with_budget(dir.path(), 20);
        let url_a = "https://cdn.example.test/old.png";
        let url_b = "https://cdn.example.test/new.png";

        let a = cache.put_for_url(url_a, b"1234567890123").unwrap();
        std::thread::sleep(Duration::from_millis(15));
        let b = cache.put_for_url(url_b, b"abcdefghijklm").unwrap();
        assert!(b.path.is_file());
        assert!(!a.path.is_file());
        assert!(cache.get_by_url(url_a).is_none());

        // Corrupt blob b and verify get_by_url deletes both blob and ref
        std::fs::write(&b.path, b"corrupted").unwrap();
        assert!(cache.get_by_url(url_b).is_none());
        assert!(!b.path.is_file());
        assert!(!cache.url_ref_path(url_b).exists());
    }

    #[test]
    fn cas_store_evicts_least_recently_used_entry_not_oldest_written() {
        let dir = tempfile::tempdir().unwrap();
        // Budget fits two 10-byte blobs (20 bytes) but not three (30 bytes).
        let cache = CasDiskCache::with_budget(dir.path(), 20);
        let url_a = "https://cdn.example.test/a.bin";
        let url_b = "https://cdn.example.test/b.bin";
        let url_c = "https://cdn.example.test/c.bin";

        let a = cache.put_for_url(url_a, b"aaaaaaaaaa").unwrap();
        let b = cache.put_for_url(url_b, b"bbbbbbbbbb").unwrap();

        // Reading `a` promotes it as most-recently-used over `b`.
        assert_eq!(
            cache.get_by_url(url_a).map(|(_, b)| b).as_deref(),
            Some(b"aaaaaaaaaa".as_slice())
        );

        // Writing `c` exceeds the 20-byte budget and must evict `b`, keeping `a` and `c`.
        let c = cache.put_for_url(url_c, b"cccccccccc").unwrap();
        assert!(
            a.path.is_file(),
            "recently read blob `a` should survive LRU eviction"
        );
        assert!(
            !b.path.is_file(),
            "least-recently-used blob `b` should be evicted"
        );
        assert!(c.path.is_file(), "newly written blob `c` should be present");
        assert_eq!(
            cache.get_by_url(url_a).map(|(_, b)| b).as_deref(),
            Some(b"aaaaaaaaaa".as_slice())
        );
        assert!(cache.get_by_url(url_b).is_none());
        assert_eq!(
            cache.get_by_url(url_c).map(|(_, b)| b).as_deref(),
            Some(b"cccccccccc".as_slice())
        );
    }

    #[test]
    fn validate_media_url_blocks_non_http_and_private_hosts() {
        assert!(validate_media_url("https://zdn.vn/sticker.png").is_ok());
        assert!(validate_media_url("file:///etc/passwd").is_err());
        assert!(validate_media_url("http://127.0.0.1:8080/a.png").is_err());
        assert!(validate_media_url("http://169.254.169.254/latest").is_err());
        assert!(validate_media_url("http://10.0.0.1/internal.png").is_err());
        assert!(validate_media_url("http://localhost/local.png").is_err());
    }

    #[tokio::test]
    async fn media_byte_budget_bounds_concurrent_reservations_and_releases_on_drop() {
        let budget = MediaByteBudget::new(16 * 1024);
        assert_eq!(budget.available_bytes(), 16 * 1024);

        let p1 = budget.reserve(12 * 1024).await.unwrap();
        assert_eq!(budget.available_bytes(), 4 * 1024);

        // A single reservation larger than total budget clamps to total budget once freed.
        drop(p1);
        assert_eq!(budget.available_bytes(), 16 * 1024);
        let p2 = budget.reserve(64 * 1024).await.unwrap();
        assert_eq!(budget.available_bytes(), 0);
        drop(p2);
        assert_eq!(budget.available_bytes(), 16 * 1024);
    }

    #[test]
    fn ssrf_guards_reject_ipv4_mapped_ipv6_and_trailing_dot_localhost() {
        use std::net::IpAddr;
        let mapped_loopback: IpAddr = "::ffff:127.0.0.1".parse().unwrap();
        let mapped_metadata: IpAddr = "::ffff:169.254.169.254".parse().unwrap();
        let mapped_private: IpAddr = "::ffff:10.0.0.5".parse().unwrap();
        let mapped_public: IpAddr = "::ffff:1.1.1.1".parse().unwrap();
        assert!(is_non_public_ip(mapped_loopback));
        assert!(is_non_public_ip(mapped_metadata));
        assert!(is_non_public_ip(mapped_private));
        assert!(!is_non_public_ip(mapped_public));
        assert!(validate_media_url("https://localhost./secret").is_err());
        assert!(validate_media_url("https://[::ffff:127.0.0.1]/secret").is_err());
    }
}
