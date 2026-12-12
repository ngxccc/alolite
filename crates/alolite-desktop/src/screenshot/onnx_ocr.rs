use std::collections::VecDeque;
use std::ffi::OsString;
use std::future::Future;
use std::io::Cursor;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits, RgbImage};
use ort::session::Session;
use ort::value::Tensor;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::ocr::{
    normalize_ocr_text, validate_ocr_image_dimensions, OcrBackend, OcrError, OcrLineDto,
    OcrProgressDto, OcrResult, MAX_OCR_IMAGE_DIMENSION, MAX_OCR_IMAGE_PIXELS,
};
use super::ort_runtime::{
    ensure_runtime_dylib, find_cached_runtime_dylib, verify_runtime_dylib_before_load,
};
use super::MAX_SCREENSHOT_BYTES;

const MODEL_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_OCR_DECODE_ALLOC_BYTES: u64 = MAX_OCR_IMAGE_PIXELS * 4 * 2;
const DET_MAX_SIDE: u32 = 960;
const DET_BIN_THRESH: f32 = 0.30;
const DET_BOX_THRESH: f32 = 0.50;
const DET_UNCLIP_RATIO: f32 = 1.6;
const REC_HEIGHT: u32 = 32;
const REC_MIN_WIDTH: u32 = 32;
const REC_MAX_WIDTH: u32 = 1600;

struct ModelSpec {
    filename: &'static str,
    url: &'static str,
    sha256: &'static str,
}

const DET_MODEL: ModelSpec = ModelSpec {
    filename: "PP-OCRv6_det_small.onnx",
    url: "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx",
    sha256: "090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f",
};

const REC_MODEL: ModelSpec = ModelSpec {
    filename: "asternet.onnx",
    url: "https://huggingface.co/asterxlabs/asternet-vietnamese-ocr/resolve/main/asternet.onnx",
    sha256: "10c96b533e1f64031d73edfddafd7d4b13595544f11891f0531bcd72cb29be80",
};

const ASTERNET_VOCAB: &[&str] = &[
    "<blank>", "a", "à", "á", "ả", "ã", "ạ", "ă", "ằ", "ắ", "ẳ", "ẵ", "ặ", "â", "ầ", "ấ", "ẩ", "ẫ",
    "ậ", "b", "c", "d", "đ", "e", "è", "é", "ẻ", "ẽ", "ẹ", "ê", "ề", "ế", "ể", "ễ", "ệ", "f", "g",
    "h", "i", "ì", "í", "ỉ", "ĩ", "ị", "j", "k", "l", "m", "n", "o", "ò", "ó", "ỏ", "õ", "ọ", "ô",
    "ồ", "ố", "ổ", "ỗ", "ộ", "ơ", "ờ", "ớ", "ở", "ỡ", "ợ", "p", "q", "r", "s", "t", "u", "ù", "ú",
    "ủ", "ũ", "ụ", "ư", "ừ", "ứ", "ử", "ữ", "ự", "v", "w", "x", "y", "ỳ", "ý", "ỷ", "ỹ", "ỵ", "z",
    "A", "À", "Á", "Ả", "Ã", "Ạ", "Ă", "Ằ", "Ắ", "Ẳ", "Ẵ", "Ặ", "Â", "Ầ", "Ấ", "Ẩ", "Ẫ", "Ậ", "B",
    "C", "D", "Đ", "E", "È", "É", "Ẻ", "Ẽ", "Ẹ", "Ê", "Ề", "Ế", "Ể", "Ễ", "Ệ", "F", "G", "H", "I",
    "Ì", "Í", "Ỉ", "Ĩ", "Ị", "J", "K", "L", "M", "N", "O", "Ò", "Ó", "Ỏ", "Õ", "Ọ", "Ô", "Ồ", "Ố",
    "Ổ", "Ỗ", "Ộ", "Ơ", "Ờ", "Ớ", "Ở", "Ỡ", "Ợ", "P", "Q", "R", "S", "T", "U", "Ù", "Ú", "Ủ", "Ũ",
    "Ụ", "Ư", "Ừ", "Ứ", "Ử", "Ữ", "Ự", "V", "W", "X", "Y", "Ỳ", "Ý", "Ỷ", "Ỹ", "Ỵ", "Z", "0", "1",
    "2", "3", "4", "5", "6", "7", "8", "9", " ", ",", ".", "-", ":", ";", "\"", "'", "?", "!", "(",
    ")", "[", "]", "{", "}", "/", "%", "+", "$", "&", "=", "*", "#", "@", "_", "\\", "<", ">", "°",
];

struct OcrSessions {
    det: Session,
    rec: Session,
}

static DOWNLOAD_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static SESSIONS: OnceLock<Mutex<OcrSessions>> = OnceLock::new();

pub struct OnnxOcrBackend;

impl OnnxOcrBackend {
    pub async fn recognize_png_with_progress(
        &self,
        png_bytes: &[u8],
        cancel: &AtomicBool,
        on_progress: &(dyn Fn(OcrProgressDto) + Send + Sync),
    ) -> Result<OcrResult, OcrError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(OcrError::Cancelled);
        }
        let (runtime_path, det_path, rec_path) =
            ensure_models_with_progress(cancel, on_progress).await?;
        if cancel.load(Ordering::Relaxed) {
            return Err(OcrError::Cancelled);
        }
        on_progress(OcrProgressDto {
            stage: "recognizing".to_string(),
            model: None,
            downloaded_bytes: 0,
            total_bytes: None,
        });
        let owned = png_bytes.to_vec();
        let res = tokio::task::spawn_blocking(move || {
            run_onnx_blocking(&owned, &runtime_path, &det_path, &rec_path)
        })
        .await
        .map_err(|err| OcrError::ExecutionFailed(err.to_string()))??;
        if cancel.load(Ordering::Relaxed) {
            return Err(OcrError::Cancelled);
        }
        Ok(res)
    }
}

impl OcrBackend for OnnxOcrBackend {
    fn recognize_png<'a>(
        &'a self,
        png_bytes: &'a [u8],
    ) -> Pin<Box<dyn Future<Output = Result<OcrResult, OcrError>> + Send + 'a>> {
        Box::pin(async move {
            let never = AtomicBool::new(false);
            self.recognize_png_with_progress(png_bytes, &never, &|_progress| {})
                .await
        })
    }
}

fn non_empty_env(val: Option<OsString>) -> Option<PathBuf> {
    val.filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn resolve_ocr_cache_dir_from_env(
    local_app_data: Option<OsString>,
    user_profile: Option<OsString>,
    xdg_cache_home: Option<OsString>,
    home: Option<OsString>,
) -> Result<PathBuf, OcrError> {
    #[cfg(target_os = "windows")]
    {
        let _ = (&xdg_cache_home, &home);
        if let Some(local) = non_empty_env(local_app_data) {
            return Ok(local.join("alolite").join("cache").join("ocr"));
        }
        if let Some(profile) = non_empty_env(user_profile) {
            return Ok(profile
                .join("AppData")
                .join("Local")
                .join("alolite")
                .join("cache")
                .join("ocr"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (&local_app_data, &user_profile, &xdg_cache_home);
        if let Some(home_dir) = non_empty_env(home) {
            return Ok(home_dir
                .join("Library")
                .join("Caches")
                .join("alolite")
                .join("ocr"));
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (&local_app_data, &user_profile);
        if let Some(xdg) = non_empty_env(xdg_cache_home) {
            return Ok(xdg.join("alolite").join("ocr"));
        }
        if let Some(home_dir) = non_empty_env(home) {
            return Ok(home_dir.join(".cache").join("alolite").join("ocr"));
        }
    }
    Err(OcrError::ExecutionFailed(
        "Không thể xác định thư mục cache riêng của người dùng cho OCR.".to_string(),
    ))
}

pub fn ocr_cache_dir() -> Result<PathBuf, OcrError> {
    resolve_ocr_cache_dir_from_env(
        std::env::var_os("LOCALAPPDATA"),
        std::env::var_os("USERPROFILE"),
        std::env::var_os("XDG_CACHE_HOME"),
        std::env::var_os("HOME"),
    )
}

fn ensure_private_cache_dir(dir: &Path) -> Result<(), OcrError> {
    #[cfg(unix)]
    {
        if let Err(err) = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
        {
            if err.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(OcrError::ExecutionFailed(format!(
                    "Không thể tạo thư mục cache OCR: {err}"
                )));
            }
        }
        let meta = std::fs::symlink_metadata(dir).map_err(|err| {
            OcrError::ExecutionFailed(format!("Không thể kiểm tra thư mục cache OCR: {err}"))
        })?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(OcrError::ExecutionFailed(
                "Đường dẫn thư mục cache OCR không hợp lệ.".to_string(),
            ));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|err| {
            OcrError::ExecutionFailed(format!(
                "Không thể đặt quyền truy cập thư mục cache OCR: {err}"
            ))
        })?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).map_err(|err| {
            OcrError::ExecutionFailed(format!("Không thể tạo thư mục cache OCR: {err}"))
        })
    }
}

async fn ensure_models_with_progress(
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(OcrProgressDto) + Send + Sync),
) -> Result<(PathBuf, PathBuf, PathBuf), OcrError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(OcrError::Cancelled);
    }
    let dir = ocr_cache_dir()?;
    let det_path = dir.join(DET_MODEL.filename);
    let rec_path = dir.join(REC_MODEL.filename);

    // Fast path avoids locking or constructing an HTTP client once runtime and models are cached.
    if let Some(runtime_path) = find_cached_runtime_dylib(&dir).await {
        let det_ok = verify_file_sha256_async(det_path.clone(), DET_MODEL.sha256).await;
        let rec_ok = verify_file_sha256_async(rec_path.clone(), REC_MODEL.sha256).await;
        if det_ok && rec_ok {
            return Ok((runtime_path, det_path, rec_path));
        }
    }

    let _guard = DOWNLOAD_LOCK.lock().await;
    if cancel.load(Ordering::Relaxed) {
        return Err(OcrError::Cancelled);
    }
    ensure_private_cache_dir(&dir)?;

    let runtime_path = ensure_runtime_dylib(&dir, cancel, on_progress).await?;

    let client = reqwest::Client::builder()
        .user_agent("alolite-desktop/1.0")
        .timeout(MODEL_DOWNLOAD_TIMEOUT)
        .build()
        .map_err(|err| OcrError::ExecutionFailed(err.to_string()))?;

    ensure_model_file(&client, &dir, &DET_MODEL, cancel, on_progress).await?;
    ensure_model_file(&client, &dir, &REC_MODEL, cancel, on_progress).await?;

    Ok((runtime_path, det_path, rec_path))
}

async fn verify_file_sha256_async(path: PathBuf, expected_hex: &'static str) -> bool {
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return false;
    };
    tokio::task::spawn_blocking(move || sha256_hex(&bytes) == expected_hex)
        .await
        .unwrap_or(false)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

async fn remove_temp_file_best_effort(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of partial OCR model download"
    )]
    let _ = tokio::fs::remove_file(path).await;
}

async fn ensure_model_file(
    client: &reqwest::Client,
    dir: &Path,
    spec: &ModelSpec,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(OcrProgressDto) + Send + Sync),
) -> Result<PathBuf, OcrError> {
    let final_path = dir.join(spec.filename);
    if verify_file_sha256_async(final_path.clone(), spec.sha256).await {
        return Ok(final_path);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(OcrError::Cancelled);
    }

    let mut resp = client.get(spec.url).send().await.map_err(|err| {
        OcrError::ExecutionFailed(format!("Tải model {} thất bại: {err}", spec.filename))
    })?;
    if !resp.status().is_success() {
        return Err(OcrError::ExecutionFailed(format!(
            "Tải model {} thất bại (HTTP {})",
            spec.filename,
            resp.status()
        )));
    }

    let total_bytes = resp.content_length();
    on_progress(OcrProgressDto {
        stage: "downloading".to_string(),
        model: Some(spec.filename.to_string()),
        downloaded_bytes: 0,
        total_bytes,
    });

    let tmp_path = dir.join(format!("{}.tmp.{}", spec.filename, std::process::id()));
    let mut file = tokio::fs::File::create(&tmp_path).await.map_err(|err| {
        OcrError::ExecutionFailed(format!("Lưu model {} thất bại: {err}", spec.filename))
    })?;

    let mut hasher = Sha256::new();
    let mut downloaded_bytes: u64 = 0;
    let mut last_emit = Instant::now();

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            remove_temp_file_best_effort(&tmp_path).await;
            return Err(OcrError::Cancelled);
        }

        let chunk = match resp.chunk().await {
            Ok(Some(c)) => c,
            Ok(None) => break,
            Err(err) => {
                drop(file);
                remove_temp_file_best_effort(&tmp_path).await;
                return Err(OcrError::ExecutionFailed(format!(
                    "Đọc model {} thất bại: {err}",
                    spec.filename
                )));
            }
        };

        if let Err(err) = file.write_all(&chunk).await {
            drop(file);
            remove_temp_file_best_effort(&tmp_path).await;
            return Err(OcrError::ExecutionFailed(format!(
                "Lưu model {} thất bại: {err}",
                spec.filename
            )));
        }
        hasher.update(&chunk);
        downloaded_bytes += chunk.len() as u64;

        if last_emit.elapsed() >= Duration::from_millis(120) {
            last_emit = Instant::now();
            on_progress(OcrProgressDto {
                stage: "downloading".to_string(),
                model: Some(spec.filename.to_string()),
                downloaded_bytes,
                total_bytes,
            });
        }
    }

    if let Err(err) = file.flush().await {
        drop(file);
        remove_temp_file_best_effort(&tmp_path).await;
        return Err(OcrError::ExecutionFailed(format!(
            "Lưu model {} thất bại: {err}",
            spec.filename
        )));
    }
    drop(file);

    on_progress(OcrProgressDto {
        stage: "downloading".to_string(),
        model: Some(spec.filename.to_string()),
        downloaded_bytes,
        total_bytes: total_bytes.or(Some(downloaded_bytes)),
    });

    let actual_sha: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual_sha != spec.sha256 {
        remove_temp_file_best_effort(&tmp_path).await;
        return Err(OcrError::ExecutionFailed(format!(
            "Kiểm tra SHA-256 cho {} thất bại.",
            spec.filename
        )));
    }

    tokio::fs::rename(&tmp_path, &final_path)
        .await
        .map_err(|err| {
            OcrError::ExecutionFailed(format!("Đổi tên model {} thất bại: {err}", spec.filename))
        })?;

    Ok(final_path)
}

fn get_or_init_sessions(
    runtime_path: &Path,
    det_path: &Path,
    rec_path: &Path,
) -> Result<&'static Mutex<OcrSessions>, OcrError> {
    if let Some(m) = SESSIONS.get() {
        return Ok(m);
    }
    verify_runtime_dylib_before_load(runtime_path)?;
    let env = ort::init_from(runtime_path)
        .map_err(|err| {
            OcrError::ExecutionFailed(format!("Không thể nạp thư viện ONNX Runtime: {err}"))
        })?
        .with_name("alolite-ocr")
        .build()
        .map_err(|err| OcrError::ExecutionFailed(format!("Không thể khởi tạo ORT: {err}")))?;
    let det = Session::builder(&env)
        .and_then(|b| Ok(b.with_intra_threads(4)?))
        .and_then(|mut b| b.commit_from_file(det_path))
        .map_err(|err| OcrError::ExecutionFailed(format!("Không thể nạp det model: {err}")))?;
    let rec = Session::builder(&env)
        .and_then(|b| Ok(b.with_intra_threads(4)?))
        .and_then(|mut b| b.commit_from_file(rec_path))
        .map_err(|err| OcrError::ExecutionFailed(format!("Không thể nạp rec model: {err}")))?;

    if SESSIONS.set(Mutex::new(OcrSessions { det, rec })).is_err() {
        // Another thread initialized SESSIONS concurrently; reuse the winning instance.
    }
    SESSIONS
        .get()
        .ok_or_else(|| OcrError::ExecutionFailed("Không thể khởi tạo phiên ONNX.".to_string()))
}

fn decode_bounded_ocr_png(png_bytes: &[u8]) -> Result<RgbImage, OcrError> {
    if png_bytes.is_empty() || png_bytes.len() > MAX_SCREENSHOT_BYTES {
        return Err(OcrError::InvalidImage(
            "Ảnh chụp màn hình không hợp lệ hoặc vượt quá giới hạn 20 MiB.".to_string(),
        ));
    }
    let (width, height) = ImageReader::with_format(Cursor::new(png_bytes), ImageFormat::Png)
        .into_dimensions()
        .map_err(|err| OcrError::InvalidImage(format!("Không thể đọc kích thước ảnh PNG: {err}")))?;
    validate_ocr_image_dimensions(width, height)?;

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_OCR_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_OCR_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_OCR_DECODE_ALLOC_BYTES);

    let mut reader = ImageReader::with_format(Cursor::new(png_bytes), ImageFormat::Png);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|err| OcrError::InvalidImage(format!("Không thể giải mã ảnh PNG: {err}")))?;
    validate_ocr_image_dimensions(img.width(), img.height())?;
    Ok(img.to_rgb8())
}

fn run_onnx_blocking(
    png_bytes: &[u8],
    runtime_path: &Path,
    det_path: &Path,
    rec_path: &Path,
) -> Result<OcrResult, OcrError> {
    let img = decode_bounded_ocr_png(png_bytes)?;

    let (det_input, det_h, det_w, scale_x, scale_y) = preprocess_det(&img);
    let det_tensor = Tensor::from_array(([1usize, 3, det_h as usize, det_w as usize], det_input))
        .map_err(|err| OcrError::ExecutionFailed(err.to_string()))?;

    let sessions_lock = get_or_init_sessions(runtime_path, det_path, rec_path)?;
    let mut sessions = sessions_lock
        .lock()
        .map_err(|_poison| OcrError::ExecutionFailed("ONNX session lock poisoned".to_string()))?;

    let boxes = {
        let outputs = sessions
            .det
            .run(ort::inputs!["x" => det_tensor])
            .map_err(|err| OcrError::ExecutionFailed(format!("Lỗi chạy det ONNX: {err}")))?;
        let (_, prob_map) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|err| OcrError::ExecutionFailed(err.to_string()))?;
        extract_line_boxes(
            prob_map,
            det_h as usize,
            det_w as usize,
            img.width(),
            img.height(),
            scale_x,
            scale_y,
        )
    };

    let mut lines = Vec::with_capacity(boxes.len());
    let mut line_dtos = Vec::with_capacity(boxes.len());
    for (x1, y1, x2, y2) in boxes {
        let crop = crop_rgb(&img, x1, y1, x2, y2);
        let (rec_input, tw) = preprocess_rec(&crop);
        let rec_tensor =
            Tensor::from_array(([1usize, 3, REC_HEIGHT as usize, tw as usize], rec_input))
                .map_err(|err| OcrError::ExecutionFailed(err.to_string()))?;

        let outputs = sessions
            .rec
            .run(ort::inputs!["images" => rec_tensor])
            .map_err(|err| OcrError::ExecutionFailed(format!("Lỗi chạy rec ONNX: {err}")))?;
        let (shape, logits) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|err| OcrError::ExecutionFailed(err.to_string()))?;

        let steps = shape[0].max(0) as usize;
        let classes = ASTERNET_VOCAB.len();
        let text = ctc_greedy_decode(logits, steps, classes);
        let trimmed = normalize_ocr_text(text.trim());
        if !trimmed.is_empty() {
            lines.push(trimmed.clone());
            line_dtos.push(OcrLineDto {
                text: trimmed,
                x: x1 as f32,
                y: y1 as f32,
                width: (x2.saturating_sub(x1)) as f32,
                height: (y2.saturating_sub(y1)) as f32,
            });
        }
    }

    Ok(OcrResult {
        text: normalize_ocr_text(&lines.join("\n")),
        engine: "onnx (ppocrv6-det + asternet)".to_string(),
        image_width: img.width(),
        image_height: img.height(),
        lines: line_dtos,
    })
}

fn preprocess_det(img: &RgbImage) -> (Vec<f32>, u32, u32, f32, f32) {
    let orig_w = img.width().max(1);
    let orig_h = img.height().max(1);
    let max_dim = orig_w.max(orig_h);
    let ratio = if max_dim > DET_MAX_SIDE {
        DET_MAX_SIDE as f32 / max_dim as f32
    } else {
        1.0
    };

    let resized_w = ((orig_w as f32 * ratio).round() as u32).max(1);
    let resized_h = ((orig_h as f32 * ratio).round() as u32).max(1);
    let det_w = resized_w.div_ceil(32) * 32;
    let det_h = resized_h.div_ceil(32) * 32;

    let resized = image::imageops::resize(img, resized_w, resized_h, FilterType::Triangle);
    let plane_size = (det_h * det_w) as usize;
    let mut tensor = vec![0.0f32; 3 * plane_size];

    let mean = [0.485f32, 0.456f32, 0.406f32];
    let std = [0.229f32, 0.224f32, 0.225f32];

    for y in 0..resized_h {
        for x in 0..resized_w {
            let p = resized.get_pixel(x, y);
            let idx = (y * det_w + x) as usize;
            tensor[idx] = (p[0] as f32 / 255.0 - mean[0]) / std[0];
            tensor[plane_size + idx] = (p[1] as f32 / 255.0 - mean[1]) / std[1];
            tensor[2 * plane_size + idx] = (p[2] as f32 / 255.0 - mean[2]) / std[2];
        }
    }

    let scale_x = orig_w as f32 / resized_w as f32;
    let scale_y = orig_h as f32 / resized_h as f32;
    (tensor, det_h, det_w, scale_x, scale_y)
}

fn extract_line_boxes(
    prob_map: &[f32],
    h: usize,
    w: usize,
    orig_w: u32,
    orig_h: u32,
    scale_x: f32,
    scale_y: f32,
) -> Vec<(u32, u32, u32, u32)> {
    let total = h * w;
    if prob_map.len() < total {
        return Vec::new();
    }

    let mut visited = vec![false; total];
    let mut queue = VecDeque::new();
    let mut boxes: Vec<(u32, u32, u32, u32)> = Vec::new();

    for sy in 0..h {
        for sx in 0..w {
            let sidx = sy * w + sx;
            if visited[sidx] || prob_map[sidx] <= DET_BIN_THRESH {
                continue;
            }
            visited[sidx] = true;
            queue.push_back((sx, sy));

            let mut min_x = sx;
            let mut max_x = sx;
            let mut min_y = sy;
            let mut max_y = sy;
            let mut count = 0usize;
            let mut score_sum = 0.0f32;

            while let Some((cx, cy)) = queue.pop_front() {
                let cidx = cy * w + cx;
                count += 1;
                score_sum += prob_map[cidx];
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);

                let neighbors = [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ];
                for (nx, ny) in neighbors {
                    if nx < w && ny < h {
                        let nidx = ny * w + nx;
                        if !visited[nidx] && prob_map[nidx] > DET_BIN_THRESH {
                            visited[nidx] = true;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }

            let bw = (max_x - min_x + 1) as f32;
            let bh = (max_y - min_y + 1) as f32;
            if bw < 4.0 || bh < 4.0 || (score_sum / count as f32) < DET_BOX_THRESH {
                continue;
            }

            let area = bw * bh;
            let perim = 2.0 * (bw + bh);
            let expand = (area * DET_UNCLIP_RATIO / perim).clamp(1.5, 18.0);

            let x1 = (((min_x as f32 - expand) * scale_x).floor() - 2.0).max(0.0) as u32;
            let y1 = (((min_y as f32 - expand) * scale_y).floor() - 2.0).max(0.0) as u32;
            let x2 =
                (((max_x as f32 + 1.0 + expand) * scale_x).ceil() + 2.0).min(orig_w as f32) as u32;
            let y2 =
                (((max_y as f32 + 1.0 + expand) * scale_y).ceil() + 2.0).min(orig_h as f32) as u32;

            if x2 > x1 + 2 && y2 > y1 + 2 {
                boxes.push((x1, y1, x2, y2));
            }
        }
    }

    // Order boxes top-to-bottom, then left-to-right within the same visual line.
    boxes.sort_by(|a, b| {
        let min_h = (a.3 - a.1).min(b.3 - b.1).max(1) as i64;
        let dy = a.1 as i64 - b.1 as i64;
        if dy.abs() <= min_h / 2 {
            a.0.cmp(&b.0)
        } else {
            a.1.cmp(&b.1)
        }
    });
    boxes
}

fn crop_rgb(img: &RgbImage, x1: u32, y1: u32, x2: u32, y2: u32) -> RgbImage {
    let w = (x2 - x1).max(1);
    let h = (y2 - y1).max(1);
    image::imageops::crop_imm(img, x1, y1, w, h).to_image()
}

pub fn preprocess_rec(crop: &RgbImage) -> (Vec<f32>, u32) {
    let w = crop.width().max(1) as f32;
    let h = crop.height().max(1) as f32;
    let raw_tw = ((REC_HEIGHT as f32 * w / h) / 4.0).ceil() as u32 * 4;
    let tw = raw_tw.clamp(REC_MIN_WIDTH, REC_MAX_WIDTH);

    // AsterNet was trained on dark text over light backgrounds; invert dark-mode crops.
    let total_bytes = crop.as_raw().len().max(1) as u64;
    let mean_luma = crop.as_raw().iter().map(|&v| v as u64).sum::<u64>() / total_bytes;
    let invert = mean_luma < 128;

    let resized = image::imageops::resize(crop, tw, REC_HEIGHT, FilterType::Triangle);
    let plane = (REC_HEIGHT * tw) as usize;
    let mut tensor = vec![0.0f32; 3 * plane];

    for y in 0..REC_HEIGHT {
        for x in 0..tw {
            let p = resized.get_pixel(x, y);
            let idx = (y * tw + x) as usize;
            let r = if invert { 255 - p[0] } else { p[0] };
            let g = if invert { 255 - p[1] } else { p[1] };
            let b = if invert { 255 - p[2] } else { p[2] };
            tensor[idx] = (r as f32 / 255.0 - 0.5) / 0.5;
            tensor[plane + idx] = (g as f32 / 255.0 - 0.5) / 0.5;
            tensor[2 * plane + idx] = (b as f32 / 255.0 - 0.5) / 0.5;
        }
    }

    (tensor, tw)
}

pub fn ctc_greedy_decode(logits: &[f32], steps: usize, classes: usize) -> String {
    let mut out = String::new();
    let mut prev = 0usize;
    for t in 0..steps {
        let start = t * classes;
        let end = start + classes;
        if end > logits.len() {
            break;
        }
        let slice = &logits[start..end];
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (i, &v) in slice.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_idx = i;
            }
        }
        if best_idx != 0 && best_idx != prev && best_idx < ASTERNET_VOCAB.len() {
            out.push_str(ASTERNET_VOCAB[best_idx]);
        }
        prev = best_idx;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_ocr_cache_dir_fails_closed_without_tmp_fallback() {
        assert!(resolve_ocr_cache_dir_from_env(None, None, None, None).is_err());
        assert!(resolve_ocr_cache_dir_from_env(
            Some(OsString::from("")),
            Some(OsString::from("")),
            Some(OsString::from("")),
            Some(OsString::from("")),
        )
        .is_err());

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let xdg = resolve_ocr_cache_dir_from_env(
                None,
                None,
                Some(OsString::from("/home/alice/.cache")),
                Some(OsString::from("/home/alice")),
            );
            assert_eq!(xdg, Ok(PathBuf::from("/home/alice/.cache/alolite/ocr")));
        }
    }

    #[test]
    fn ctc_greedy_decode_collapses_repeats_and_skips_blanks() {
        let classes = ASTERNET_VOCAB.len();
        // Token indices: 'a' (1), 'a' (1), <blank> (0), 'b' (19), accented 'a' (2)
        let sequence = [1usize, 1, 0, 19, 2];
        let mut logits = vec![-10.0f32; sequence.len() * classes];
        for (t, &idx) in sequence.iter().enumerate() {
            logits[t * classes + idx] = 5.0;
        }
        assert_eq!(ctc_greedy_decode(&logits, sequence.len(), classes), "abà");
    }

    #[test]
    fn preprocess_rec_inverts_dark_mode_crops_and_aligns_width() {
        let dark = RgbImage::from_pixel(50, 20, image::Rgb([20, 20, 20]));
        let (tensor, tw) = preprocess_rec(&dark);
        assert_eq!(tw, 80);
        assert_eq!(tensor.len(), 3 * 32 * 80);
        // Dark pixel (20) inverted -> 235 -> (235/255 - 0.5)/0.5 > 0.8
        assert!(tensor[0] > 0.8);
    }

    #[test]
    fn extract_line_boxes_orders_top_to_bottom_and_left_to_right() {
        let h = 64usize;
        let w = 128usize;
        let mut map = vec![0.0f32; h * w];
        for y in 8..16 {
            for x in 60..90 {
                map[y * w + x] = 0.9;
            }
            for x in 10..40 {
                map[y * w + x] = 0.9;
            }
        }
        for y in 36..44 {
            for x in 20..70 {
                map[y * w + x] = 0.9;
            }
        }
        let boxes = extract_line_boxes(&map, h, w, 128, 64, 1.0, 1.0);
        assert_eq!(boxes.len(), 3);
        assert!(boxes[0].0 < boxes[1].0);
        assert!(boxes[1].1 < boxes[2].1);
    }
}
