use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::media_resources::MediaError;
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
