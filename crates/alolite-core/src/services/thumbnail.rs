use std::io::Cursor;
use std::path::PathBuf;

use image::{DynamicImage, ExtendedColorType, ImageEncoder as _};

use crate::services::media_resources::MediaError;

pub const DEFAULT_THUMBNAIL_MAX_WIDTH: u32 = 320;
pub const DEFAULT_THUMBNAIL_MAX_HEIGHT: u32 = 320;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedThumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes raw image bytes and downscales to fit within `max_width` x `max_height`
/// while preserving aspect ratio (never upscales smaller images).
pub fn decode_and_resize_thumbnail_sync(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<GeneratedThumbnail, MediaError> {
    let resized = decode_and_resize_dynamic(bytes, max_width, max_height)?;
    let rgba = resized.to_rgba8();
    Ok(GeneratedThumbnail {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Decodes raw image bytes, downscales to fit within `max_width` x `max_height`,
/// and encodes the thumbnail as PNG bytes.
pub fn generate_thumbnail_png_sync(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<(u32, u32, Vec<u8>), MediaError> {
    let resized = decode_and_resize_dynamic(bytes, max_width, max_height)?;
    let rgba = resized.to_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    let mut png_bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(Cursor::new(&mut png_bytes));
    encoder
        .write_image(rgba.as_raw(), width, height, ExtendedColorType::Rgba8)
        .map_err(|_err| MediaError::Decoder)?;
    Ok((width, height, png_bytes))
}

fn decode_and_resize_dynamic(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<DynamicImage, MediaError> {
    if bytes.is_empty() || max_width == 0 || max_height == 0 {
        return Err(MediaError::Decoder);
    }
    let dyn_img = image::load_from_memory(bytes).map_err(|_err| MediaError::Decoder)?;
    Ok(resize_within_bounds(dyn_img, max_width, max_height))
}

pub(crate) fn resize_within_bounds(
    dyn_img: DynamicImage,
    max_width: u32,
    max_height: u32,
) -> DynamicImage {
    if dyn_img.width() > max_width || dyn_img.height() > max_height {
        dyn_img.thumbnail(max_width, max_height)
    } else {
        dyn_img
    }
}

/// Runs thumbnail decode and resize off the Tokio async executor via `spawn_blocking`.
pub async fn decode_and_resize_thumbnail(
    bytes: Vec<u8>,
    max_width: u32,
    max_height: u32,
) -> Result<GeneratedThumbnail, MediaError> {
    tokio::task::spawn_blocking(move || {
        decode_and_resize_thumbnail_sync(&bytes, max_width, max_height)
    })
    .await
    .map_err(|_err| MediaError::Decoder)?
}

/// Runs thumbnail decode, resize, and PNG encoding off the Tokio async executor via `spawn_blocking`.
pub async fn generate_thumbnail_png(
    bytes: Vec<u8>,
    max_width: u32,
    max_height: u32,
) -> Result<(u32, u32, Vec<u8>), MediaError> {
    tokio::task::spawn_blocking(move || generate_thumbnail_png_sync(&bytes, max_width, max_height))
        .await
        .map_err(|_err| MediaError::Decoder)?
}

/// Reads an image file from disk and generates a resized RGBA thumbnail on `spawn_blocking`.
pub async fn generate_thumbnail_from_file(
    src_path: PathBuf,
    max_width: u32,
    max_height: u32,
) -> Result<GeneratedThumbnail, MediaError> {
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&src_path)?;
        decode_and_resize_thumbnail_sync(&bytes, max_width, max_height)
    })
    .await
    .map_err(|_err| MediaError::Decoder)?
}

/// Encodes an RGBA image buffer to PNG bytes (shared test/helper utility).
#[cfg(test)]
fn encode_test_png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(width, height, image::Rgba(color));
    let mut out = Vec::new();
    drop(
        DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn decode_and_resize_thumbnail_downscales_preserving_aspect_ratio() {
        let raw = encode_test_png(800, 400, [10, 120, 240, 255]);
        let thumb = decode_and_resize_thumbnail(raw, 200, 200).await.unwrap();
        assert_eq!(thumb.width, 200);
        assert_eq!(thumb.height, 100);
        assert_eq!(thumb.rgba.len(), (200 * 100 * 4) as usize);
    }

    #[tokio::test]
    async fn decode_and_resize_thumbnail_does_not_upscale_small_images() {
        let raw = encode_test_png(64, 32, [255, 0, 128, 255]);
        let thumb = decode_and_resize_thumbnail(raw, 320, 320).await.unwrap();
        assert_eq!(thumb.width, 64);
        assert_eq!(thumb.height, 32);
        assert_eq!(thumb.rgba.len(), (64 * 32 * 4) as usize);
    }

    #[tokio::test]
    async fn generate_thumbnail_png_produces_valid_resized_png() {
        let raw = encode_test_png(600, 300, [40, 200, 80, 255]);
        let (w, h, png) = generate_thumbnail_png(raw, 150, 150).await.unwrap();
        assert_eq!((w, h), (150, 75));
        let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (150, 75));
    }

    #[tokio::test]
    async fn decode_and_resize_thumbnail_rejects_corrupt_and_zero_bounds() {
        assert_eq!(
            decode_and_resize_thumbnail(Vec::new(), 200, 200).await,
            Err(MediaError::Decoder)
        );
        assert_eq!(
            decode_and_resize_thumbnail(b"not-an-image".to_vec(), 200, 200).await,
            Err(MediaError::Decoder)
        );
        let raw = encode_test_png(100, 100, [0, 0, 0, 255]);
        assert_eq!(
            decode_and_resize_thumbnail(raw, 0, 200).await,
            Err(MediaError::Decoder)
        );
    }

    #[tokio::test]
    async fn generate_thumbnail_from_file_reads_and_resizes_off_executor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.png");
        let raw = encode_test_png(480, 240, [90, 90, 90, 255]);
        std::fs::write(&path, raw).unwrap();

        let thumb = generate_thumbnail_from_file(path, 120, 120).await.unwrap();
        assert_eq!((thumb.width, thumb.height), (120, 60));
        assert_eq!(thumb.rgba.len(), (120 * 60 * 4) as usize);
    }
}
