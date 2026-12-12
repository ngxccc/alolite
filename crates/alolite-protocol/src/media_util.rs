use std::io::Cursor;

use anyhow::{bail, Result};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ExtendedColorType, ImageDecoder as _, ImageEncoder as _};
use image::{ImageReader, Limits};

pub const DEFAULT_THUMBNAIL_MAX_WIDTH: u32 = 320;
pub const DEFAULT_THUMBNAIL_MAX_HEIGHT: u32 = 320;

const MAX_PREVIEW_BYTES: usize = 16 * 1024 * 1024;
const MAX_SOURCE_DIMENSION: u32 = 8_192;
const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

/// Reads `(width, height)` from image headers without allocating or decoding pixel buffers.
pub fn probe_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

fn decode_bounded_image(bytes: &[u8]) -> Result<DynamicImage> {
    if bytes.is_empty() {
        bail!("image input is empty");
    }
    if bytes.len() > MAX_PREVIEW_BYTES {
        bail!("image input exceeds maximum preview size");
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);

    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    Ok(img)
}

fn resize_within_bounds(dyn_img: DynamicImage, max_width: u32, max_height: u32) -> DynamicImage {
    if max_width == 0 || max_height == 0 {
        return dyn_img;
    }
    if dyn_img.width() > max_width || dyn_img.height() > max_height {
        dyn_img.resize(max_width, max_height, FilterType::Triangle)
    } else {
        dyn_img
    }
}

/// Synchronously decodes, resizes, and encodes a thumbnail as JPEG alongside original dimensions.
pub fn generate_thumbnail_jpeg_sync(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
    quality: u8,
) -> Result<(Vec<u8>, u32, u32)> {
    if max_width == 0 || max_height == 0 {
        bail!("thumbnail dimensions must be non-zero");
    }
    let img = decode_bounded_image(bytes)?;
    let orig_w = img.width();
    let orig_h = img.height();
    let thumb = resize_within_bounds(img, max_width, max_height);
    let rgb = thumb.into_rgb8();
    let mut jpeg_buf = Vec::new();
    let mut cursor = Cursor::new(&mut jpeg_buf);
    let encoder = JpegEncoder::new_with_quality(&mut cursor, quality);
    encoder.write_image(
        rgb.as_raw(),
        rgb.width(),
        rgb.height(),
        ExtendedColorType::Rgb8,
    )?;
    Ok((jpeg_buf, orig_w, orig_h))
}
