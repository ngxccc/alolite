use super::*;
use crate::core::engine::media_files::sanitize_download_filename;
use alolite_protocol::session::Session;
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

    prune_rendered_media_cache_with_limits(&dir, u64::MAX, 2, std::time::Duration::from_secs(0));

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
    let src_write = src.clone();
    tokio::task::spawn_blocking(move || std::fs::write(&src_write, png_bytes))
        .await
        .unwrap()
        .unwrap();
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
        .filter(|e| matches!(e, CoreEvent::StickerImageReady { key, .. } if key == "ava_coalesce"))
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
        .filter(|e| matches!(e, CoreEvent::StickerImageReady { key, .. } if key == "ava_coalesce"))
        .count();
    assert_eq!(ready_count_after, 2);

    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&dir))
        .await
        .unwrap()
        .unwrap();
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
