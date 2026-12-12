//! System clipboard image pipeline: safe local/remote image loading, decoding, and OS clipboard write.

use std::borrow::Cow;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use alolite_core::core::ipc::{CoreErrorCode, CoreErrorDto, CoreErrorReason};
use alolite_core::CoreEngine;
use image::{DynamicImage, ImageReader, Limits};

static CLIPBOARD_HANDLE: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();

const MAX_CLIPBOARD_IMAGE_BYTES: usize = 25 * 1024 * 1024;
const MAX_CLIPBOARD_IMAGE_DIMENSION: u32 = 16_384;
const MAX_CLIPBOARD_IMAGE_PIXELS: u64 = 64_000_000;
const MAX_CLIPBOARD_DECODE_ALLOC_BYTES: u64 = MAX_CLIPBOARD_IMAGE_PIXELS * 4 * 2;
const CLIPBOARD_IMAGE_MAX_REDIRECTS: usize = 5;

fn validate_clipboard_image_dimensions(width: u32, height: u32) -> Result<(), CoreErrorDto> {
    if width == 0 || height == 0 {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ClipboardImageDecodeFailed,
            "clipboard image has invalid zero dimensions",
        ));
    }
    if width > MAX_CLIPBOARD_IMAGE_DIMENSION || height > MAX_CLIPBOARD_IMAGE_DIMENSION {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ClipboardImageDecodeFailed,
            format!(
                "clipboard image dimensions ({width}x{height}) exceed maximum allowed ({MAX_CLIPBOARD_IMAGE_DIMENSION}x{MAX_CLIPBOARD_IMAGE_DIMENSION})"
            ),
        ));
    }
    let total_pixels = u64::from(width).saturating_mul(u64::from(height));
    if total_pixels > MAX_CLIPBOARD_IMAGE_PIXELS {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ClipboardImageDecodeFailed,
            format!(
                "clipboard image pixel count ({total_pixels}) exceeds maximum allowed ({MAX_CLIPBOARD_IMAGE_PIXELS})"
            ),
        ));
    }
    Ok(())
}

fn decode_clipboard_image(bytes: &[u8]) -> Result<DynamicImage, CoreErrorDto> {
    if bytes.is_empty() {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ClipboardImageDecodeFailed,
            "clipboard image payload is empty",
        ));
    }
    if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ClipboardImageDecodeFailed,
            "clipboard image exceeds maximum size (25 MiB)",
        ));
    }

    if alolite_core::services::heic::is_heif_brand(bytes) {
        let img = alolite_core::services::heic::decode_heic_to_dynamic_image(bytes, 8_192, 8_192)
            .map_err(|heic_err| {
                CoreErrorDto::with_reason(
                    CoreErrorCode::Internal,
                    CoreErrorReason::ClipboardImageDecodeFailed,
                    format!("failed to decode clipboard HEIC image: {heic_err}"),
                )
            })?;
        validate_clipboard_image_dimensions(img.width(), img.height())?;
        return Ok(img);
    }

    let (width, height) = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| {
            CoreErrorDto::with_reason(
                CoreErrorCode::Internal,
                CoreErrorReason::ClipboardImageDecodeFailed,
                format!("failed to inspect clipboard image format: {e}"),
            )
        })?
        .into_dimensions()
        .map_err(|e| {
            CoreErrorDto::with_reason(
                CoreErrorCode::Internal,
                CoreErrorReason::ClipboardImageDecodeFailed,
                format!("failed to read clipboard image dimensions: {e}"),
            )
        })?;
    validate_clipboard_image_dimensions(width, height)?;

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_CLIPBOARD_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_CLIPBOARD_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_CLIPBOARD_DECODE_ALLOC_BYTES);

    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| {
            CoreErrorDto::with_reason(
                CoreErrorCode::Internal,
                CoreErrorReason::ClipboardImageDecodeFailed,
                format!("failed to inspect clipboard image format: {e}"),
            )
        })?;
    reader.limits(limits);

    let img = reader.decode().map_err(|e| {
        CoreErrorDto::with_reason(
            CoreErrorCode::Internal,
            CoreErrorReason::ClipboardImageDecodeFailed,
            format!("failed to decode clipboard image: {e}"),
        )
    })?;
    validate_clipboard_image_dimensions(img.width(), img.height())?;
    Ok(img)
}

fn resolve_local_asset_path(raw: &str) -> Result<Option<PathBuf>, CoreErrorDto> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ImagePathEmpty,
            "image path must not be empty",
        ));
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return Ok(Some(PathBuf::from(trimmed)));
    };
    match parsed.scheme() {
        "file" => parsed.to_file_path().map(Some).map_err(|()| {
            CoreErrorDto::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::InvalidImageFilePath,
                "invalid image file path",
            )
        }),
        "asset" => Ok(Some(PathBuf::from(parsed.path()))),
        "http" | "https" if parsed.host_str() == Some("asset.localhost") => {
            let decoded = parsed
                .path_segments()
                .map(|segs| segs.collect::<Vec<_>>().join("/"))
                .unwrap_or_default();
            let path = if decoded.starts_with('/') {
                PathBuf::from(decoded)
            } else {
                PathBuf::from(format!("/{decoded}"))
            };
            Ok(Some(path))
        }
        "http" | "https" => Ok(None),
        other => Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::UnsupportedImageSourceScheme,
            format!("unsupported image source scheme '{other}:'"),
        )
        .with_param("scheme", other)),
    }
}

fn clipboard_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= CLIPBOARD_IMAGE_MAX_REDIRECTS {
                return attempt.stop();
            }
            if alolite_core::services::media_pipeline::validate_media_url(attempt.url().as_str())
                .is_err()
            {
                return attempt.error("blocked redirect target");
            }
            attempt.follow()
        });
        reqwest::Client::builder()
            .redirect(policy)
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_err| reqwest::Client::new())
    })
}

async fn ensure_allowed_clipboard_local_path(
    path: &Path,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, CoreErrorDto> {
    let canonical_path = tokio::fs::canonicalize(path).await.map_err(|e| {
        CoreErrorDto::with_reason(
            CoreErrorCode::Storage,
            CoreErrorReason::ClipboardImageReadFailed,
            format!("failed to resolve image file path: {e}"),
        )
    })?;
    let mut is_allowed = false;
    for root in allowed_roots {
        if let Ok(canon_root) = tokio::fs::canonicalize(root).await {
            if canonical_path.starts_with(&canon_root) {
                is_allowed = true;
                break;
            }
        }
    }
    if !is_allowed {
        return Err(CoreErrorDto::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidImageFilePath,
            "image file path is outside allowed AloLite directories",
        ));
    }
    Ok(canonical_path)
}

pub async fn copy_image_to_clipboard(engine: &CoreEngine, url: &str) -> Result<(), CoreErrorDto> {
    let bytes = match resolve_local_asset_path(url)? {
        Some(path) => {
            let paths = engine.paths();
            let mut allowed_roots = vec![
                paths.rendered_media_cache_dir(),
                paths.stickers_cache_dir(),
                paths.media_cas_dir(),
            ];
            let dl_dir = engine.settings().download_dir;
            if !dl_dir.trim().is_empty() {
                allowed_roots.push(PathBuf::from(dl_dir.trim()));
            }
            let safe_path = ensure_allowed_clipboard_local_path(&path, &allowed_roots).await?;
            let meta = tokio::fs::metadata(&safe_path).await.map_err(|e| {
                CoreErrorDto::with_reason(
                    CoreErrorCode::Storage,
                    CoreErrorReason::ClipboardImageReadFailed,
                    format!("failed to inspect image file: {e}"),
                )
            })?;
            if meta.len() > MAX_CLIPBOARD_IMAGE_BYTES as u64 {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::InvalidInput,
                    CoreErrorReason::ClipboardImageReadFailed,
                    "image file exceeds maximum clipboard size (25 MiB)",
                ));
            }
            tokio::fs::read(&safe_path).await.map_err(|e| {
                CoreErrorDto::with_reason(
                    CoreErrorCode::Storage,
                    CoreErrorReason::ClipboardImageReadFailed,
                    format!("failed to read image file: {e}"),
                )
            })?
        }
        None => {
            let trimmed = url.trim();
            if let Err(err) = alolite_core::services::media_pipeline::validate_media_url(trimmed) {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::InvalidInput,
                    CoreErrorReason::UnsupportedImageSourceScheme,
                    format!("blocked clipboard image URL: {err}"),
                ));
            }
            let mut resp = clipboard_http_client()
                .get(trimmed)
                .send()
                .await
                .map_err(|e| {
                    CoreErrorDto::with_reason(
                        CoreErrorCode::Network,
                        CoreErrorReason::ClipboardImageDownloadFailed,
                        format!("failed to download image for clipboard: {e}"),
                    )
                })?;
            if !resp.status().is_success() {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::ClipboardImageHttpError,
                    format!("clipboard image request failed with HTTP {}", resp.status()),
                )
                .with_param("status", resp.status().as_u16()));
            }
            if resp
                .content_length()
                .is_some_and(|len| len > MAX_CLIPBOARD_IMAGE_BYTES as u64)
            {
                return Err(CoreErrorDto::with_reason(
                    CoreErrorCode::Protocol,
                    CoreErrorReason::ClipboardImageDownloadFailed,
                    "clipboard image exceeds maximum size (25 MiB)",
                ));
            }
            let mut buf = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(|e| {
                CoreErrorDto::with_reason(
                    CoreErrorCode::Network,
                    CoreErrorReason::ClipboardImageDownloadFailed,
                    format!("failed to read clipboard image response bytes: {e}"),
                )
            })? {
                if buf.len().saturating_add(chunk.len()) > MAX_CLIPBOARD_IMAGE_BYTES {
                    return Err(CoreErrorDto::with_reason(
                        CoreErrorCode::Protocol,
                        CoreErrorReason::ClipboardImageDownloadFailed,
                        "clipboard image exceeds maximum size (25 MiB)",
                    ));
                }
                buf.extend_from_slice(&chunk);
            }
            buf
        }
    };

    tokio::task::spawn_blocking(move || {
        let img = decode_clipboard_image(&bytes)?;
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let raw_pixels = rgba.into_raw();
        let lock = CLIPBOARD_HANDLE.get_or_init(|| Mutex::new(None));
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let write_attempt = |slot: &mut Option<arboard::Clipboard>, pixels: &[u8]| {
            if slot.is_none() {
                *slot = Some(arboard::Clipboard::new()?);
            }
            let Some(cb) = slot.as_mut() else {
                return Err(arboard::Error::Unknown {
                    description: "system clipboard handle unavailable".to_string(),
                });
            };
            cb.set_image(arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: Cow::Borrowed(pixels),
            })
        };
        if let Err(first_err) = write_attempt(&mut guard, &raw_pixels) {
            *guard = None;
            write_attempt(&mut guard, &raw_pixels).map_err(|retry_err| {
                *guard = None;
                CoreErrorDto::with_reason(
                    CoreErrorCode::Internal,
                    CoreErrorReason::ClipboardWriteFailed,
                    format!(
                        "failed to write image to clipboard: {retry_err} (initial: {first_err})"
                    ),
                )
            })
        } else {
            Ok(())
        }
    })
    .await
    .map_err(|e| {
        CoreErrorDto::with_reason(
            CoreErrorCode::Internal,
            CoreErrorReason::ClipboardWriteFailed,
            format!("clipboard copy task failed: {e}"),
        )
    })?
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{
        decode_clipboard_image, resolve_local_asset_path, validate_clipboard_image_dimensions,
        MAX_CLIPBOARD_IMAGE_BYTES, MAX_CLIPBOARD_IMAGE_DIMENSION,
    };

    fn png_crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn make_png_header_with_dimensions(width: u32, height: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::DynamicImage::new_rgba8(1, 1)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode 1x1 png");
        // Overwrite IHDR width (bytes 16..20), height (bytes 20..24), and IHDR CRC32 (bytes 29..33).
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = png_crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    #[test]
    fn resolve_local_asset_path_handles_remote_and_local_urls() {
        assert_eq!(
            resolve_local_asset_path("https://example.com/a.jpg").unwrap(),
            None
        );
        assert_eq!(
            resolve_local_asset_path("asset://localhost/tmp/photo.png").unwrap(),
            Some(std::path::PathBuf::from("/tmp/photo.png"))
        );
        assert!(resolve_local_asset_path("   ").is_err());
        assert!(resolve_local_asset_path("javascript:alert(1)").is_err());
    }

    #[test]
    fn validate_clipboard_image_dimensions_enforces_bounds() {
        assert!(validate_clipboard_image_dimensions(1, 1).is_ok());
        assert!(validate_clipboard_image_dimensions(8_000, 8_000).is_ok());
        assert!(validate_clipboard_image_dimensions(0, 1).is_err());
        assert!(validate_clipboard_image_dimensions(1, 0).is_err());
        assert!(validate_clipboard_image_dimensions(MAX_CLIPBOARD_IMAGE_DIMENSION + 1, 1).is_err());
        assert!(validate_clipboard_image_dimensions(10_000, 10_000).is_err());
    }

    #[test]
    fn decode_clipboard_image_accepts_valid_png_and_rejects_oversized_headers() {
        let mut valid_png = Vec::new();
        image::DynamicImage::new_rgba8(2, 3)
            .write_to(&mut Cursor::new(&mut valid_png), image::ImageFormat::Png)
            .expect("encode 2x3 png");
        let decoded = decode_clipboard_image(&valid_png).expect("decode 2x3 png");
        assert_eq!(decoded.width(), 2);
        assert_eq!(decoded.height(), 3);

        assert!(decode_clipboard_image(&[]).is_err());
        let oversized_bytes = vec![0u8; MAX_CLIPBOARD_IMAGE_BYTES + 1];
        assert!(decode_clipboard_image(&oversized_bytes).is_err());

        let wide_bomb = make_png_header_with_dimensions(MAX_CLIPBOARD_IMAGE_DIMENSION + 1, 1);
        let wide_err = decode_clipboard_image(&wide_bomb).expect_err("reject oversized width");
        assert!(wide_err.message.contains("exceed maximum allowed"));

        let pixel_bomb = make_png_header_with_dimensions(10_000, 10_000);
        let pixel_err = decode_clipboard_image(&pixel_bomb).expect_err("reject oversized pixels");
        assert!(pixel_err.message.contains("exceeds maximum allowed"));
    }
}
