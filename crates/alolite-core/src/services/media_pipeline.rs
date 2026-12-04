use std::collections::HashMap;
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

use crate::services::media_resources::{read_bounded_response, MediaError};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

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
pub struct CasDiskCache {
    root: PathBuf,
}

impl CasDiskCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn content_hash(bytes: &[u8]) -> String {
        crate::common::hex_lower(&Sha256::digest(bytes))
    }

    pub fn blob_path(&self, content_hash: &str) -> PathBuf {
        let prefix = content_hash.get(..2).unwrap_or("00");
        self.root
            .join("blobs")
            .join(prefix)
            .join(format!("{content_hash}.blob"))
    }

    pub fn url_ref_path(&self, url: &str) -> PathBuf {
        let url_hash = Self::content_hash(url.as_bytes());
        self.root.join("urls").join(format!("{url_hash}.ref"))
    }

    pub fn get_by_url(&self, url: &str) -> Option<(String, Vec<u8>)> {
        let ref_path = self.url_ref_path(url);
        let raw_hash = std::fs::read_to_string(&ref_path).ok()?;
        let hash = raw_hash.trim();
        if !is_valid_sha256_hex(hash) {
            return None;
        }
        let blob_path = self.blob_path(hash);
        let bytes = std::fs::read(&blob_path).ok()?;
        if Self::content_hash(&bytes) != hash {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort cleanup of corrupted CAS blob"
            )]
            let _ = std::fs::remove_file(&blob_path);
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort cleanup of stale CAS url ref"
            )]
            let _ = std::fs::remove_file(&ref_path);
            return None;
        }
        Some((hash.to_owned(), bytes))
    }

    pub fn put_bytes(&self, bytes: &[u8]) -> Result<CasStoreOutcome, MediaError> {
        let hash = Self::content_hash(bytes);
        let blob_path = self.blob_path(&hash);
        if blob_path.is_file() {
            return Ok(CasStoreOutcome {
                hash,
                path: blob_path,
                written_blob: false,
            });
        }

        if let Some(parent) = blob_path.parent() {
            std::fs::create_dir_all(parent)?;
            enforce_private_dir_permissions(parent);
        }

        let written_blob = write_atomic_if_absent(&blob_path, bytes)?;
        Ok(CasStoreOutcome {
            hash,
            path: blob_path,
            written_blob,
        })
    }

    pub fn put_for_url(&self, url: &str, bytes: &[u8]) -> Result<CasStoreOutcome, MediaError> {
        let outcome = self.put_bytes(bytes)?;
        let ref_path = self.url_ref_path(url);
        if let Some(parent) = ref_path.parent() {
            std::fs::create_dir_all(parent)?;
            enforce_private_dir_permissions(parent);
        }
        write_atomic_replace(&ref_path, outcome.hash.as_bytes())?;
        Ok(outcome)
    }
}

/// Semaphore-bounded async download pipeline with singleflight URL deduplication and CAS disk cache.
pub struct MediaDownloadPipeline {
    cache: Arc<CasDiskCache>,
    semaphore: Arc<Semaphore>,
    in_flight: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

impl MediaDownloadPipeline {
    pub fn new(cache_root: impl Into<PathBuf>, max_concurrent: usize) -> Self {
        Self {
            cache: Arc::new(CasDiskCache::new(cache_root)),
            semaphore: Arc::new(Semaphore::new(max_concurrent.max(1))),
            in_flight: StdMutex::new(HashMap::new()),
        }
    }

    pub fn cache(&self) -> &Arc<CasDiskCache> {
        &self.cache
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
        if let Some(hit) = self.read_cached_by_url(url).await {
            return Ok(hit);
        }

        let lock = self.url_lock(url);
        let result = {
            let _url_guard = lock.lock().await;
            if let Some(hit) = self.read_cached_by_url(url).await {
                Ok(hit)
            } else {
                let _permit = self
                    .semaphore
                    .acquire()
                    .await
                    .map_err(|_err| MediaError::Cancelled)?;
                let bytes = fetcher().await?;
                let cache = Arc::clone(&self.cache);
                let url_owned = url.to_owned();
                let bytes_for_write = bytes.clone();
                let outcome = tokio::task::spawn_blocking(move || {
                    cache.put_for_url(&url_owned, &bytes_for_write)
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
        };
        self.prune_url_lock(url, &lock);
        result
    }

    pub async fn fetch_bytes(
        &self,
        client: &reqwest::Client,
        url: &str,
        limit: usize,
    ) -> Result<Vec<u8>, MediaError> {
        let res = self
            .fetch_or_get(url, || async {
                let resp = client
                    .get(url)
                    .timeout(Duration::from_secs(20))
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
            })
            .await?;
        Ok(res.bytes)
    }

    async fn read_cached_by_url(&self, url: &str) -> Option<CasFetchResult> {
        let cache = Arc::clone(&self.cache);
        let url_owned = url.to_owned();
        let cached = tokio::task::spawn_blocking(move || cache.get_by_url(&url_owned))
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

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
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
    if dest.is_file() {
        return Ok(false);
    }
    let tmp = temp_file_path(dest);
    if let Err(err) = write_temp_file(&tmp, bytes) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of failed CAS temp file"
        )]
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    match std::fs::rename(&tmp, dest) {
        Ok(()) => Ok(true),
        Err(err) => {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort cleanup of CAS temp file after rename failure"
            )]
            let _ = std::fs::remove_file(&tmp);
            if dest.is_file() {
                Ok(false)
            } else {
                let _ = err;
                Err(MediaError::Io)
            }
        }
    }
}

fn write_atomic_replace(dest: &Path, bytes: &[u8]) -> Result<(), MediaError> {
    let tmp = temp_file_path(dest);
    if let Err(err) = write_temp_file(&tmp, bytes) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of failed CAS ref temp file"
        )]
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp, dest) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of CAS ref temp file after rename failure"
        )]
        let _ = std::fs::remove_file(&tmp);
        let _ = err;
        return Err(MediaError::Io);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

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

        let mut handles = Vec::new();
        for idx in 0..8_u32 {
            let p = Arc::clone(&pipeline);
            let act = Arc::clone(&active);
            let max_act = Arc::clone(&max_active);
            handles.push(tokio::spawn(async move {
                let url = format!("https://cdn.example.test/media/{idx}.png");
                p.fetch_or_get(&url, move || {
                    let act = Arc::clone(&act);
                    let max_act = Arc::clone(&max_act);
                    async move {
                        let now = act.fetch_add(1, Ordering::SeqCst) + 1;
                        max_act.fetch_max(now, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(25)).await;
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
        let url = "https://cdn.example.test/stickers/42.png";

        let mut handles = Vec::new();
        for _ in 0..4 {
            let p = Arc::clone(&pipeline);
            let fc = Arc::clone(&fetch_count);
            handles.push(tokio::spawn(async move {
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
}
