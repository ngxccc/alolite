//! Bounded, decompression-bomb-safe thumbnail generation offloaded onto `tokio::task::spawn_blocking`.
//! Shares `MediaJobQueue` admission control so media bursts cannot starve `StoreHandle` or OS Keyring IPC.

use std::io::{Cursor, Read as _};
use std::path::PathBuf;
use std::sync::LazyLock;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder as _, ImageEncoder as _, ImageError};
use image::{ImageFormat, ImageReader, Limits};

use crate::services::media_resources::{MediaError, MediaJobQueue, PREVIEW_LIMIT};

pub const DEFAULT_THUMBNAIL_MAX_WIDTH: u32 = 320;
pub const DEFAULT_THUMBNAIL_MAX_HEIGHT: u32 = 320;

const MAX_SOURCE_DIMENSION: u32 = 8_192;
const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

static THUMBNAIL_QUEUE: LazyLock<MediaJobQueue> = LazyLock::new(MediaJobQueue::default);

/// Decoded RGBA thumbnail buffer with resulting dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedThumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn map_image_err(err: ImageError) -> MediaError {
    match err {
        ImageError::Limits(_) => MediaError::TooLarge,
        _ => MediaError::Decoder,
    }
}

fn map_join_err(err: tokio::task::JoinError) -> MediaError {
    if err.is_cancelled() {
        MediaError::Cancelled
    } else {
        crate::logger::log_error(
            "services::thumbnail",
            &format!("blocking task failed: {err}"),
        );
        MediaError::Decoder
    }
}

fn bounded_reader(bytes: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Decoder);
    }
    if bytes.len() > PREVIEW_LIMIT {
        return Err(MediaError::TooLarge);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);

    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    Ok(reader)
}

/// Decodes an image with strict dimension/allocation limits and applies EXIF orientation.
pub fn decode_bounded_image(bytes: &[u8]) -> Result<DynamicImage, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Decoder);
    }
    if bytes.len() > PREVIEW_LIMIT {
        return Err(MediaError::TooLarge);
    }
    if crate::services::heic::is_heif_brand(bytes) {
        return crate::services::heic::decode_heic_to_dynamic_image(
            bytes,
            MAX_SOURCE_DIMENSION,
            MAX_SOURCE_DIMENSION,
        );
    }
    let reader = bounded_reader(bytes)?;
    let mut decoder = reader.into_decoder().map_err(map_image_err)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(map_image_err)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Reads `(width, height)` from image headers without allocating or decoding pixel buffers.
pub(crate) fn probe_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// Resizes `dyn_img` to fit within `(max_width, max_height)` while preserving aspect ratio
/// and avoiding upscaling or zero-bound 1x1 collapse.
pub(crate) fn resize_within_bounds(
    dyn_img: DynamicImage,
    max_width: u32,
    max_height: u32,
) -> DynamicImage {
    if max_width == 0 || max_height == 0 {
        return dyn_img;
    }
    if dyn_img.width() > max_width || dyn_img.height() > max_height {
        dyn_img.resize(max_width, max_height, FilterType::Triangle)
    } else {
        dyn_img
    }
}

fn decode_and_resize_dynamic(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<DynamicImage, MediaError> {
    if max_width == 0 || max_height == 0 {
        return Err(MediaError::Decoder);
    }
    let dyn_img = decode_bounded_image(bytes)?;
    Ok(resize_within_bounds(dyn_img, max_width, max_height))
}

/// Synchronously decodes `bytes` and resizes to fit within `(max_width, max_height)`.
pub fn decode_and_resize_thumbnail_sync(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<GeneratedThumbnail, MediaError> {
    let resized = decode_and_resize_dynamic(bytes, max_width, max_height)?;
    let rgba = resized.into_rgba8();
    Ok(GeneratedThumbnail {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Synchronously decodes, resizes, and encodes a thumbnail as PNG preserving native color type.
pub fn generate_thumbnail_png_sync(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<Vec<u8>, MediaError> {
    let resized = decode_and_resize_dynamic(bytes, max_width, max_height)?;
    let mut png_bytes = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .map_err(map_image_err)?;
    Ok(png_bytes)
}

/// Synchronously decodes, resizes, and encodes a thumbnail as JPEG alongside original dimensions.
pub(crate) fn generate_thumbnail_jpeg_sync(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
    quality: u8,
) -> Result<(Vec<u8>, u32, u32), MediaError> {
    if max_width == 0 || max_height == 0 {
        return Err(MediaError::Decoder);
    }
    let img = decode_bounded_image(bytes)?;
    let orig_w = img.width();
    let orig_h = img.height();
    let thumb = resize_within_bounds(img, max_width, max_height);
    let rgb = thumb.into_rgb8();
    let mut jpeg_buf = Vec::new();
    let mut cursor = Cursor::new(&mut jpeg_buf);
    let encoder = JpegEncoder::new_with_quality(&mut cursor, quality);
    encoder
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(map_image_err)?;
    Ok((jpeg_buf, orig_w, orig_h))
}

/// Decodes and resizes a thumbnail on `tokio::task::spawn_blocking` under `MediaJobQueue`.
pub async fn decode_and_resize_thumbnail(
    bytes: Vec<u8>,
    max_width: u32,
    max_height: u32,
) -> Result<GeneratedThumbnail, MediaError> {
    if bytes.is_empty() || max_width == 0 || max_height == 0 {
        return Err(MediaError::Decoder);
    }
    if bytes.len() > PREVIEW_LIMIT {
        return Err(MediaError::TooLarge);
    }
    let _permit = THUMBNAIL_QUEUE
        .acquire()
        .await
        .ok_or(MediaError::Cancelled)?;
    tokio::task::spawn_blocking(move || {
        let _keep = _permit;
        decode_and_resize_thumbnail_sync(&bytes, max_width, max_height)
    })
    .await
    .map_err(map_join_err)?
}

/// Generates a PNG thumbnail on `tokio::task::spawn_blocking` under `MediaJobQueue`.
pub async fn generate_thumbnail_png(
    bytes: Vec<u8>,
    max_width: u32,
    max_height: u32,
) -> Result<Vec<u8>, MediaError> {
    if bytes.is_empty() || max_width == 0 || max_height == 0 {
        return Err(MediaError::Decoder);
    }
    if bytes.len() > PREVIEW_LIMIT {
        return Err(MediaError::TooLarge);
    }
    let _permit = THUMBNAIL_QUEUE
        .acquire()
        .await
        .ok_or(MediaError::Cancelled)?;
    tokio::task::spawn_blocking(move || {
        let _keep = _permit;
        generate_thumbnail_png_sync(&bytes, max_width, max_height)
    })
    .await
    .map_err(map_join_err)?
}

/// Reads a bounded regular file and generates a PNG thumbnail on `tokio::task::spawn_blocking`.
pub async fn generate_thumbnail_from_file(
    src_path: PathBuf,
    max_width: u32,
    max_height: u32,
) -> Result<Vec<u8>, MediaError> {
    if max_width == 0 || max_height == 0 {
        return Err(MediaError::Decoder);
    }
    let _permit = THUMBNAIL_QUEUE
        .acquire()
        .await
        .ok_or(MediaError::Cancelled)?;
    tokio::task::spawn_blocking(move || {
        let _keep = _permit;
        let file = std::fs::File::open(&src_path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(MediaError::Io);
        }
        if meta.len() > PREVIEW_LIMIT as u64 {
            return Err(MediaError::TooLarge);
        }
        let mut bytes = Vec::with_capacity((meta.len() as usize).min(PREVIEW_LIMIT));
        file.take(PREVIEW_LIMIT as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > PREVIEW_LIMIT {
            return Err(MediaError::TooLarge);
        }
        generate_thumbnail_png_sync(&bytes, max_width, max_height)
    })
    .await
    .map_err(map_join_err)?
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn encode_test_png(width: u32, height: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(width, height, image::Rgba([40, 120, 220, 255]));
        let mut bytes = Vec::new();
        DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("encode test png");
        bytes
    }

    #[tokio::test]
    async fn downscales_landscape_and_portrait_preserving_aspect_ratio() {
        let raw = encode_test_png(1200, 600);
        let thumb = decode_and_resize_thumbnail(raw, 320, 320).await.unwrap();
        assert_eq!(thumb.width, 320);
        assert_eq!(thumb.height, 160);
        assert_eq!(thumb.rgba.len(), (320 * 160 * 4) as usize);

        let portrait = encode_test_png(400, 1000);
        let p_thumb = decode_and_resize_thumbnail(portrait, 300, 200)
            .await
            .unwrap();
        assert_eq!(p_thumb.width, 80);
        assert_eq!(p_thumb.height, 200);
    }

    #[tokio::test]
    async fn does_not_upscale_small_images() {
        let raw = encode_test_png(120, 80);
        let thumb = decode_and_resize_thumbnail(raw, 320, 320).await.unwrap();
        assert_eq!(thumb.width, 120);
        assert_eq!(thumb.height, 80);
    }

    #[tokio::test]
    async fn generates_valid_png_and_jpeg_thumbnails() {
        let raw = encode_test_png(800, 400);
        let png = generate_thumbnail_png(raw.clone(), 200, 200).await.unwrap();
        let decoded = image::load_from_memory(&png).unwrap();
        assert_eq!(decoded.width(), 200);
        assert_eq!(decoded.height(), 100);

        let (jpeg, ow, oh) = generate_thumbnail_jpeg_sync(&raw, 320, 320, 80).unwrap();
        assert_eq!((ow, oh), (800, 400));
        let j_decoded = image::load_from_memory(&jpeg).unwrap();
        assert_eq!(j_decoded.width(), 320);
        assert_eq!(j_decoded.height(), 160);
    }

    #[tokio::test]
    async fn rejects_corrupt_empty_zero_bound_and_oversized_inputs() {
        assert_eq!(
            decode_and_resize_thumbnail(Vec::new(), 320, 320).await,
            Err(MediaError::Decoder)
        );
        assert_eq!(
            decode_and_resize_thumbnail(b"not an image".to_vec(), 320, 320).await,
            Err(MediaError::Decoder)
        );
        let raw = encode_test_png(64, 64);
        assert_eq!(
            decode_and_resize_thumbnail(raw.clone(), 0, 320).await,
            Err(MediaError::Decoder)
        );
        assert_eq!(
            decode_and_resize_thumbnail(raw, 320, 0).await,
            Err(MediaError::Decoder)
        );

        let oversized = vec![0u8; PREVIEW_LIMIT + 1];
        assert_eq!(
            decode_and_resize_thumbnail(oversized, 320, 320).await,
            Err(MediaError::TooLarge)
        );
    }

    #[test]
    fn resize_within_bounds_guards_zero_and_probe_reads_dimensions() {
        let raw = encode_test_png(123, 45);
        assert_eq!(probe_image_dimensions(&raw), Some((123, 45)));
        let img = decode_bounded_image(&raw).unwrap();
        let unchanged = resize_within_bounds(img, 0, 100);
        assert_eq!((unchanged.width(), unchanged.height()), (123, 45));
    }

    #[tokio::test]
    async fn generate_thumbnail_from_file_enforces_limits_and_handles_missing_file() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("alolite_thumb_test_{nonce}"));
        std::fs::create_dir_all(&dir).unwrap();

        let src = dir.join("sample.png");
        std::fs::write(&src, encode_test_png(640, 320)).unwrap();
        let png = generate_thumbnail_from_file(src, 160, 160).await.unwrap();
        let decoded = image::load_from_memory(&png).unwrap();
        assert_eq!(decoded.width(), 160);
        assert_eq!(decoded.height(), 80);

        let missing = dir.join("does_not_exist.png");
        assert_eq!(
            generate_thumbnail_from_file(missing, 160, 160).await,
            Err(MediaError::Io)
        );

        let huge = dir.join("huge.bin");
        let file = std::fs::File::create(&huge).unwrap();
        file.set_len(PREVIEW_LIMIT as u64 + 1).unwrap();
        assert_eq!(
            generate_thumbnail_from_file(huge, 160, 160).await,
            Err(MediaError::TooLarge)
        );

        drop(std::fs::remove_dir_all(dir));
    }
}
