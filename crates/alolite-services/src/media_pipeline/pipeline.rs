use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;

use tokio::sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};

use super::cas::{CasDiskCache, CasFetchResult};
use super::ssrf::{build_ssrf_safe_client, validate_media_url};
use crate::media_resources::{read_bounded_response, MediaError};

const MAX_REDIRECTS: usize = 5;
const FETCH_REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const FETCH_TOTAL_TIMEOUT: Duration = Duration::from_secs(30);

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
    pub(super) in_flight: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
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
