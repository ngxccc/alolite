use std::io::{self, Cursor, Read};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use flate2::read::{DeflateDecoder, GzDecoder};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::ocr::{OcrError, OcrProgressDto};

const RUNTIME_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
const ORT_RUNTIME_VERSION: &str = "v1.20.1";

#[allow(
    dead_code,
    reason = "each target_os cfg constructs only its platform archive variant"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    TarGz,
    Zip,
}

#[derive(Debug, Clone, Copy)]
struct RuntimeSpec {
    archive_name: &'static str,
    url: &'static str,
    sha256: &'static str,
    entry_suffix: &'static str,
    dylib_name: &'static str,
    archive_kind: ArchiveKind,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const CURRENT_RUNTIME: Option<RuntimeSpec> = Some(RuntimeSpec {
    archive_name: "onnxruntime-linux-x64-1.20.1.tgz",
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-linux-x64-1.20.1.tgz",
    sha256: "67db4dc1561f1e3fd42e619575c82c601ef89849afc7ea85a003abbac1a1a105",
    entry_suffix: "/lib/libonnxruntime.so.1.20.1",
    dylib_name: "libonnxruntime.so.1.20.1",
    archive_kind: ArchiveKind::TarGz,
});

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const CURRENT_RUNTIME: Option<RuntimeSpec> = Some(RuntimeSpec {
    archive_name: "onnxruntime-win-x64-1.20.1.zip",
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-win-x64-1.20.1.zip",
    sha256: "78d447051e48bd2e1e778bba378bec4ece11191c9e538cf7b2c4a4565e8f5581",
    entry_suffix: "/lib/onnxruntime.dll",
    dylib_name: "onnxruntime.dll",
    archive_kind: ArchiveKind::Zip,
});

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const CURRENT_RUNTIME: Option<RuntimeSpec> = Some(RuntimeSpec {
    archive_name: "onnxruntime-osx-arm64-1.20.1.tgz",
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-osx-arm64-1.20.1.tgz",
    sha256: "b678fc3c2354c771fea4fba420edeccfba205140088334df801e7fc40e83a57a",
    entry_suffix: "/lib/libonnxruntime.1.20.1.dylib",
    dylib_name: "libonnxruntime.1.20.1.dylib",
    archive_kind: ArchiveKind::TarGz,
});

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const CURRENT_RUNTIME: Option<RuntimeSpec> = Some(RuntimeSpec {
    archive_name: "onnxruntime-osx-x86_64-1.20.1.tgz",
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-osx-x86_64-1.20.1.tgz",
    sha256: "0f73006813af2a1a5d1723ed7dfb694fc629d15037124081bb61b7bf7d99fc78",
    entry_suffix: "/lib/libonnxruntime.1.20.1.dylib",
    dylib_name: "libonnxruntime.1.20.1.dylib",
    archive_kind: ArchiveKind::TarGz,
});

#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "macos", target_arch = "x86_64"),
)))]
const CURRENT_RUNTIME: Option<RuntimeSpec> = None;

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn archive_marker_path_for(dylib_path: &Path) -> Option<PathBuf> {
    let name = dylib_path.file_name()?.to_string_lossy();
    Some(dylib_path.with_file_name(format!("{name}.archive.sha256")))
}

fn dylib_sha256_path_for(dylib_path: &Path) -> Option<PathBuf> {
    let name = dylib_path.file_name()?.to_string_lossy();
    Some(dylib_path.with_file_name(format!("{name}.sha256")))
}

fn ensure_private_dir(dir: &Path) -> Result<(), OcrError> {
    #[cfg(unix)]
    {
        if let Err(err) = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
        {
            if err.kind() != io::ErrorKind::AlreadyExists {
                return Err(OcrError::ExecutionFailed(format!(
                    "Không thể tạo thư mục ONNX Runtime: {err}"
                )));
            }
        }
        let meta = std::fs::symlink_metadata(dir).map_err(|err| {
            OcrError::ExecutionFailed(format!("Không thể kiểm tra thư mục ONNX Runtime: {err}"))
        })?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(OcrError::ExecutionFailed(
                "Đường dẫn thư mục ONNX Runtime không hợp lệ.".to_string(),
            ));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|err| {
            OcrError::ExecutionFailed(format!(
                "Không thể đặt quyền truy cập thư mục ONNX Runtime: {err}"
            ))
        })?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).map_err(|err| {
            OcrError::ExecutionFailed(format!("Không thể tạo thư mục ONNX Runtime: {err}"))
        })
    }
}

async fn write_private_file_atomic(
    final_path: &Path,
    tmp_path: &Path,
    bytes: &[u8],
    #[cfg_attr(not(unix), allow(unused_variables, reason = "file mode is Unix-only"))]
    executable: bool,
    err_label: &str,
) -> Result<(), OcrError> {
    let mut opts = tokio::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(if executable { 0o700 } else { 0o600 });

    let mut file = opts
        .open(tmp_path)
        .await
        .map_err(|err| OcrError::ExecutionFailed(format!("{err_label}: {err}")))?;
    if let Err(err) = file.write_all(bytes).await {
        drop(file);
        remove_file_best_effort(tmp_path).await;
        return Err(OcrError::ExecutionFailed(format!("{err_label}: {err}")));
    }
    if let Err(err) = file.flush().await {
        drop(file);
        remove_file_best_effort(tmp_path).await;
        return Err(OcrError::ExecutionFailed(format!("{err_label}: {err}")));
    }
    drop(file);

    tokio::fs::rename(tmp_path, final_path).await.map_err(|err| {
        OcrError::ExecutionFailed(format!("Đổi tên tệp ONNX Runtime thất bại: {err}"))
    })?;
    Ok(())
}

/// Verifies a managed ONNX Runtime shared library directly against its recorded SHA-256
/// and archive marker immediately before loading it into the process.
pub fn verify_runtime_dylib_before_load(runtime_path: &Path) -> Result<(), OcrError> {
    if let Some(override_path) = std::env::var_os("ORT_DYLIB_PATH") {
        if Path::new(&override_path) == runtime_path {
            let is_file = std::fs::metadata(runtime_path)
                .map(|m| m.is_file())
                .unwrap_or(false);
            return if is_file {
                Ok(())
            } else {
                Err(OcrError::ExecutionFailed(
                    "Đường dẫn ORT_DYLIB_PATH không phải tệp hợp lệ.".to_string(),
                ))
            };
        }
    }

    let spec = CURRENT_RUNTIME.ok_or_else(|| {
        OcrError::ExecutionFailed("Nền tảng hiện tại không có cấu hình ONNX Runtime.".to_string())
    })?;

    verify_managed_dylib_with_expected_archive_sha(runtime_path, spec.sha256)
}

fn verify_managed_dylib_with_expected_archive_sha(
    dylib_path: &Path,
    expected_archive_sha256: &str,
) -> Result<(), OcrError> {
    let meta = std::fs::symlink_metadata(dylib_path).map_err(|err| {
        OcrError::ExecutionFailed(format!("Không thể kiểm tra thư viện ONNX Runtime: {err}"))
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(OcrError::ExecutionFailed(
            "Thư viện ONNX Runtime không phải tệp thường hợp lệ.".to_string(),
        ));
    }

    let archive_marker_path = archive_marker_path_for(dylib_path).ok_or_else(|| {
        OcrError::ExecutionFailed("Đường dẫn dấu kiểm tra ONNX Runtime không hợp lệ.".to_string())
    })?;
    let archive_marker_meta = std::fs::symlink_metadata(&archive_marker_path).map_err(|err| {
        OcrError::ExecutionFailed(format!("Thiếu dấu kiểm tra gói ONNX Runtime: {err}"))
    })?;
    if archive_marker_meta.file_type().is_symlink() || !archive_marker_meta.is_file() {
        return Err(OcrError::ExecutionFailed(
            "Dấu kiểm tra gói ONNX Runtime không hợp lệ.".to_string(),
        ));
    }
    let archive_marker = std::fs::read_to_string(&archive_marker_path).map_err(|err| {
        OcrError::ExecutionFailed(format!("Không thể đọc dấu kiểm tra gói ONNX Runtime: {err}"))
    })?;
    if archive_marker.trim() != expected_archive_sha256 {
        return Err(OcrError::ExecutionFailed(
            "Dấu kiểm tra gói ONNX Runtime không khớp.".to_string(),
        ));
    }

    let dylib_sha_path = dylib_sha256_path_for(dylib_path).ok_or_else(|| {
        OcrError::ExecutionFailed("Đường dẫn SHA-256 thư viện ONNX Runtime không hợp lệ.".to_string())
    })?;
    let dylib_sha_meta = std::fs::symlink_metadata(&dylib_sha_path).map_err(|err| {
        OcrError::ExecutionFailed(format!("Thiếu tệp SHA-256 cho thư viện ONNX Runtime: {err}"))
    })?;
    if dylib_sha_meta.file_type().is_symlink() || !dylib_sha_meta.is_file() {
        return Err(OcrError::ExecutionFailed(
            "Tệp SHA-256 thư viện ONNX Runtime không hợp lệ.".to_string(),
        ));
    }
    let expected_dylib_sha = std::fs::read_to_string(&dylib_sha_path).map_err(|err| {
        OcrError::ExecutionFailed(format!("Không thể đọc SHA-256 thư viện ONNX Runtime: {err}"))
    })?;
    let expected_dylib_sha = expected_dylib_sha.trim();
    if !is_valid_sha256_hex(expected_dylib_sha) {
        return Err(OcrError::ExecutionFailed(
            "Giá trị SHA-256 thư viện ONNX Runtime không hợp lệ.".to_string(),
        ));
    }

    let dylib_bytes = std::fs::read(dylib_path).map_err(|err| {
        OcrError::ExecutionFailed(format!("Không thể đọc thư viện ONNX Runtime để xác minh: {err}"))
    })?;
    let actual_dylib_sha = sha256_hex(&dylib_bytes);
    if actual_dylib_sha != expected_dylib_sha {
        return Err(OcrError::ExecutionFailed(
            "Kiểm tra toàn vẹn SHA-256 cho thư viện ONNX Runtime thất bại.".to_string(),
        ));
    }

    Ok(())
}

/// Returns the cached ONNX Runtime shared library path if already present and SHA-256 verified,
/// or if `ORT_DYLIB_PATH` explicitly points to an existing library file.
pub async fn find_cached_runtime_dylib(ocr_dir: &Path) -> Option<PathBuf> {
    if let Some(override_path) = std::env::var_os("ORT_DYLIB_PATH") {
        let candidate = PathBuf::from(override_path);
        if tokio::fs::metadata(&candidate)
            .await
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            return Some(candidate);
        }
    }

    let spec = CURRENT_RUNTIME?;
    let runtime_dir = ocr_dir.join("runtime").join(ORT_RUNTIME_VERSION);
    let dylib_path = runtime_dir.join(spec.dylib_name);
    let verify_path = dylib_path.clone();
    let verified = tokio::task::spawn_blocking(move || {
        verify_managed_dylib_with_expected_archive_sha(&verify_path, spec.sha256).is_ok()
    })
    .await
    .unwrap_or(false);

    if verified {
        Some(dylib_path)
    } else {
        None
    }
}

/// Ensures the platform ONNX Runtime shared library is downloaded, SHA-256 verified, and extracted.
pub async fn ensure_runtime_dylib(
    ocr_dir: &Path,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(OcrProgressDto) + Send + Sync),
) -> Result<PathBuf, OcrError> {
    if let Some(existing) = find_cached_runtime_dylib(ocr_dir).await {
        return Ok(existing);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(OcrError::Cancelled);
    }

    let spec = CURRENT_RUNTIME.ok_or_else(|| {
        OcrError::ExecutionFailed(
            "Nền tảng hiện tại chưa hỗ trợ tải tự động ONNX Runtime. Hãy đặt biến môi trường ORT_DYLIB_PATH."
                .to_string(),
        )
    })?;

    let runtime_dir = ocr_dir.join("runtime").join(ORT_RUNTIME_VERSION);
    ensure_private_dir(&runtime_dir)?;

    let client = reqwest::Client::builder()
        .user_agent("alolite-desktop/1.0")
        .timeout(RUNTIME_DOWNLOAD_TIMEOUT)
        .build()
        .map_err(|err| OcrError::ExecutionFailed(err.to_string()))?;

    let mut resp = client.get(spec.url).send().await.map_err(|err| {
        OcrError::ExecutionFailed(format!(
            "Tải ONNX Runtime {} thất bại: {err}",
            spec.archive_name
        ))
    })?;
    if !resp.status().is_success() {
        return Err(OcrError::ExecutionFailed(format!(
            "Tải ONNX Runtime {} thất bại (HTTP {})",
            spec.archive_name,
            resp.status()
        )));
    }

    let total_bytes = resp.content_length();
    on_progress(OcrProgressDto {
        stage: "downloading".to_string(),
        model: Some(spec.archive_name.to_string()),
        downloaded_bytes: 0,
        total_bytes,
    });

    let tmp_archive = runtime_dir.join(format!("{}.tmp.{}", spec.archive_name, std::process::id()));
    let mut archive_opts = tokio::fs::OpenOptions::new();
    archive_opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    archive_opts.mode(0o600);
    let mut file = archive_opts
        .open(&tmp_archive)
        .await
        .map_err(|err| OcrError::ExecutionFailed(format!("Lưu ONNX Runtime thất bại: {err}")))?;

    let mut hasher = Sha256::new();
    let mut downloaded_bytes: u64 = 0;
    let mut last_emit = Instant::now();

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            remove_file_best_effort(&tmp_archive).await;
            return Err(OcrError::Cancelled);
        }

        let chunk = match resp.chunk().await {
            Ok(Some(c)) => c,
            Ok(None) => break,
            Err(err) => {
                drop(file);
                remove_file_best_effort(&tmp_archive).await;
                return Err(OcrError::ExecutionFailed(format!(
                    "Đọc gói ONNX Runtime thất bại: {err}"
                )));
            }
        };

        if let Err(err) = file.write_all(&chunk).await {
            drop(file);
            remove_file_best_effort(&tmp_archive).await;
            return Err(OcrError::ExecutionFailed(format!(
                "Ghi gói ONNX Runtime thất bại: {err}"
            )));
        }
        hasher.update(&chunk);
        downloaded_bytes += chunk.len() as u64;

        if last_emit.elapsed() >= Duration::from_millis(120) {
            last_emit = Instant::now();
            on_progress(OcrProgressDto {
                stage: "downloading".to_string(),
                model: Some(spec.archive_name.to_string()),
                downloaded_bytes,
                total_bytes,
            });
        }
    }

    if let Err(err) = file.flush().await {
        drop(file);
        remove_file_best_effort(&tmp_archive).await;
        return Err(OcrError::ExecutionFailed(format!(
            "Lưu gói ONNX Runtime thất bại: {err}"
        )));
    }
    drop(file);

    on_progress(OcrProgressDto {
        stage: "downloading".to_string(),
        model: Some(spec.archive_name.to_string()),
        downloaded_bytes,
        total_bytes: total_bytes.or(Some(downloaded_bytes)),
    });

    let actual_sha: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual_sha != spec.sha256 {
        remove_file_best_effort(&tmp_archive).await;
        return Err(OcrError::ExecutionFailed(format!(
            "Kiểm tra SHA-256 cho {} thất bại.",
            spec.archive_name
        )));
    }

    let archive_bytes = tokio::fs::read(&tmp_archive).await.map_err(|err| {
        OcrError::ExecutionFailed(format!("Đọc lại gói ONNX Runtime thất bại: {err}"))
    })?;
    remove_file_best_effort(&tmp_archive).await;

    let (dylib_bytes, dylib_sha256) = tokio::task::spawn_blocking(move || {
        if sha256_hex(&archive_bytes) != spec.sha256 {
            return Err(format!(
                "Kiểm tra SHA-256 cho {} thất bại trước khi giải nén.",
                spec.archive_name
            ));
        }
        let extracted = match spec.archive_kind {
            ArchiveKind::TarGz => extract_tgz_entry(&archive_bytes, spec.entry_suffix),
            ArchiveKind::Zip => extract_zip_entry(&archive_bytes, spec.entry_suffix),
        }?;
        let digest = sha256_hex(&extracted);
        Ok((extracted, digest))
    })
    .await
    .map_err(|err| OcrError::ExecutionFailed(err.to_string()))?
    .map_err(|err| OcrError::ExecutionFailed(format!("Giải nén ONNX Runtime thất bại: {err}")))?;

    let dylib_path = runtime_dir.join(spec.dylib_name);
    let tmp_dylib = runtime_dir.join(format!("{}.tmp.{}", spec.dylib_name, std::process::id()));
    write_private_file_atomic(
        &dylib_path,
        &tmp_dylib,
        &dylib_bytes,
        true,
        "Ghi thư viện ONNX Runtime thất bại",
    )
    .await?;

    let dylib_sha_path = runtime_dir.join(format!("{}.sha256", spec.dylib_name));
    let tmp_dylib_sha =
        runtime_dir.join(format!("{}.sha256.tmp.{}", spec.dylib_name, std::process::id()));
    write_private_file_atomic(
        &dylib_sha_path,
        &tmp_dylib_sha,
        dylib_sha256.as_bytes(),
        false,
        "Ghi SHA-256 thư viện ONNX Runtime thất bại",
    )
    .await?;

    let marker_path = runtime_dir.join(format!("{}.archive.sha256", spec.dylib_name));
    let tmp_marker = runtime_dir.join(format!(
        "{}.archive.sha256.tmp.{}",
        spec.dylib_name,
        std::process::id()
    ));
    write_private_file_atomic(
        &marker_path,
        &tmp_marker,
        spec.sha256.as_bytes(),
        false,
        "Ghi dấu kiểm tra ONNX Runtime thất bại",
    )
    .await?;

    Ok(dylib_path)
}

async fn remove_file_best_effort(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of partial ONNX Runtime download"
    )]
    let _ = tokio::fs::remove_file(path).await;
}

fn extract_tgz_entry(tgz_bytes: &[u8], entry_suffix: &str) -> Result<Vec<u8>, String> {
    let mut reader = GzDecoder::new(Cursor::new(tgz_bytes));
    let mut header = [0u8; 512];
    let mut pending_long_name: Option<String> = None;

    loop {
        match read_exact_or_eof(&mut reader, &mut header) {
            Ok(false) => break,
            Ok(true) => {}
            Err(err) => return Err(format!("đọc header tar lỗi: {err}")),
        }

        if header.iter().all(|&b| b == 0) {
            break;
        }

        let size = parse_tar_octal(header.get(124..136).unwrap_or_default())?;
        let typeflag = header.get(156).copied().unwrap_or(0);

        let entry_name = if let Some(long_name) = pending_long_name.take() {
            long_name
        } else {
            let name = parse_c_str(header.get(0..100).unwrap_or_default());
            let prefix = parse_c_str(header.get(345..500).unwrap_or_default());
            if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            }
        };

        let padded_rem = (512 - (size % 512)) % 512;

        if typeflag == b'L' {
            let mut name_buf = vec![0u8; size as usize];
            reader
                .read_exact(&mut name_buf)
                .map_err(|err| format!("đọc GNU longname lỗi: {err}"))?;
            skip_exact(&mut reader, padded_rem)?;
            pending_long_name = Some(parse_c_str(&name_buf));
            continue;
        }

        let is_regular = typeflag == 0 || typeflag == b'0';
        if is_regular && entry_name.ends_with(entry_suffix) {
            let mut out = vec![0u8; size as usize];
            reader
                .read_exact(&mut out)
                .map_err(|err| format!("đọc nội dung `{entry_name}` lỗi: {err}"))?;
            return Ok(out);
        }

        skip_exact(&mut reader, size.saturating_add(padded_rem))?;
    }

    Err(format!(
        "không tìm thấy tệp kết thúc bằng `{entry_suffix}` trong gói tar.gz"
    ))
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> io::Result<bool> {
    let mut filled = 0usize;
    while filled < buf.len() {
        let n = reader.read(&mut buf[filled..])?;
        if n == 0 {
            return if filled == 0 {
                Ok(false)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated tar header",
                ))
            };
        }
        filled += n;
    }
    Ok(true)
}

fn skip_exact<R: Read>(reader: &mut R, bytes: u64) -> Result<(), String> {
    if bytes == 0 {
        return Ok(());
    }
    let skipped = io::copy(&mut reader.take(bytes), &mut io::sink())
        .map_err(|err| format!("bỏ qua dữ liệu tar lỗi: {err}"))?;
    if skipped != bytes {
        return Err("gói tar.gz bị cắt cụt".to_string());
    }
    Ok(())
}

fn parse_c_str(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(slice.get(..end).unwrap_or_default()).into_owned()
}

fn parse_tar_octal(slice: &[u8]) -> Result<u64, String> {
    let raw = parse_c_str(slice);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(trimmed, 8)
        .map_err(|err| format!("kích thước tar không hợp lệ `{trimmed}`: {err}"))
}

fn extract_zip_entry(zip_bytes: &[u8], entry_suffix: &str) -> Result<Vec<u8>, String> {
    const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
    const LOCAL_SIG: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];

    if zip_bytes.len() < 22 {
        return Err("tệp zip quá ngắn".to_string());
    }

    let search_start = zip_bytes.len().saturating_sub(22 + 65_535);
    let eocd_pos = (search_start..=zip_bytes.len() - 22)
        .rev()
        .find(|&pos| zip_bytes.get(pos..pos + 4) == Some(EOCD_SIG.as_slice()))
        .ok_or_else(|| "không tìm thấy End of Central Directory trong tệp zip".to_string())?;

    let total_entries = read_le_u16(zip_bytes, eocd_pos + 10)? as usize;
    let cd_offset = read_le_u32(zip_bytes, eocd_pos + 16)? as usize;

    let mut pos = cd_offset;
    for _ in 0..total_entries {
        if zip_bytes.get(pos..pos + 4) != Some(CD_SIG.as_slice()) {
            return Err("header Central Directory zip không hợp lệ".to_string());
        }
        let method = read_le_u16(zip_bytes, pos + 10)?;
        let compressed_size = read_le_u32(zip_bytes, pos + 20)? as usize;
        let uncompressed_size = read_le_u32(zip_bytes, pos + 24)? as usize;
        let name_len = read_le_u16(zip_bytes, pos + 28)? as usize;
        let extra_len = read_le_u16(zip_bytes, pos + 30)? as usize;
        let comment_len = read_le_u16(zip_bytes, pos + 32)? as usize;
        let local_offset = read_le_u32(zip_bytes, pos + 42)? as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let name_bytes = zip_bytes
            .get(name_start..name_end)
            .ok_or_else(|| "tên tệp trong zip vượt biên".to_string())?;
        let name = String::from_utf8_lossy(name_bytes);

        pos = name_end + extra_len + comment_len;

        if !name.ends_with(entry_suffix) {
            continue;
        }

        if zip_bytes.get(local_offset..local_offset + 4) != Some(LOCAL_SIG.as_slice()) {
            return Err("local file header zip không hợp lệ".to_string());
        }
        let local_name_len = read_le_u16(zip_bytes, local_offset + 26)? as usize;
        let local_extra_len = read_le_u16(zip_bytes, local_offset + 28)? as usize;
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let data_end = data_start + compressed_size;
        let compressed = zip_bytes
            .get(data_start..data_end)
            .ok_or_else(|| "dữ liệu nén trong zip vượt biên".to_string())?;

        return match method {
            0 => Ok(compressed.to_vec()),
            8 => {
                let mut decoder = DeflateDecoder::new(compressed);
                let mut out = Vec::with_capacity(uncompressed_size);
                decoder
                    .read_to_end(&mut out)
                    .map_err(|err| format!("giải nén deflate zip lỗi: {err}"))?;
                Ok(out)
            }
            other => Err(format!("phương thức nén zip không được hỗ trợ: {other}")),
        };
    }

    Err(format!(
        "không tìm thấy tệp kết thúc bằng `{entry_suffix}` trong gói zip"
    ))
}

fn read_le_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "tệp zip bị cắt cụt (u16)".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_le_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "tệp zip bị cắt cụt (u32)".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::write::{DeflateEncoder, GzEncoder};
    use flate2::Compression;

    use super::{
        archive_marker_path_for, dylib_sha256_path_for, extract_tgz_entry, extract_zip_entry,
        sha256_hex, verify_managed_dylib_with_expected_archive_sha,
    };

    fn make_tar_entry(name: &str, data: &[u8]) -> Vec<u8> {
        let mut header = [0u8; 512];
        let name_bytes = name.as_bytes();
        header[..name_bytes.len()].copy_from_slice(name_bytes);
        let size_oct = format!("{:011o}\0", data.len());
        header[124..136].copy_from_slice(size_oct.as_bytes());
        header[156] = b'0';

        let mut out = Vec::new();
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        out.resize(out.len() + pad, 0);
        out
    }

    #[test]
    fn extracts_target_dylib_from_tgz() {
        let mut tar = Vec::new();
        tar.extend_from_slice(&make_tar_entry("ort/README.txt", b"hello"));
        tar.extend_from_slice(&make_tar_entry(
            "onnxruntime-linux-x64-1.20.1/lib/libonnxruntime.so.1.20.1",
            b"ELF-ORT-BINARY",
        ));
        tar.resize(tar.len() + 1024, 0);

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&tar).unwrap();
        let tgz = gz.finish().unwrap();

        let extracted = extract_tgz_entry(&tgz, "/lib/libonnxruntime.so.1.20.1").unwrap();
        assert_eq!(extracted, b"ELF-ORT-BINARY");
    }

    #[test]
    fn extracts_deflated_dll_from_zip() {
        let name = b"onnxruntime-win-x64-1.20.1/lib/onnxruntime.dll";
        let payload = b"MZ-ORT-WINDOWS-DLL-PAYLOAD-REPEATED-REPEATED";
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(payload).unwrap();
        let compressed = encoder.finish().unwrap();

        let mut zip = Vec::new();
        // Local file header
        zip.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        zip.extend_from_slice(&20u16.to_le_bytes()); // version
        zip.extend_from_slice(&0u16.to_le_bytes()); // flags
        zip.extend_from_slice(&8u16.to_le_bytes()); // deflate
        zip.extend_from_slice(&0u32.to_le_bytes()); // mtime/mdate
        zip.extend_from_slice(&0u32.to_le_bytes()); // crc32
        zip.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes()); // extra len
        zip.extend_from_slice(name);
        zip.extend_from_slice(&compressed);

        let cd_offset = zip.len() as u32;
        // Central directory header
        zip.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        zip.extend_from_slice(&20u16.to_le_bytes()); // version made by
        zip.extend_from_slice(&20u16.to_le_bytes()); // version needed
        zip.extend_from_slice(&0u16.to_le_bytes()); // flags
        zip.extend_from_slice(&8u16.to_le_bytes()); // deflate
        zip.extend_from_slice(&0u32.to_le_bytes()); // time/date
        zip.extend_from_slice(&0u32.to_le_bytes()); // crc32
        zip.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes()); // extra len
        zip.extend_from_slice(&0u16.to_le_bytes()); // comment len
        zip.extend_from_slice(&0u16.to_le_bytes()); // disk
        zip.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        zip.extend_from_slice(&0u32.to_le_bytes()); // external attr
        zip.extend_from_slice(&0u32.to_le_bytes()); // local header offset
        zip.extend_from_slice(name);

        let cd_size = zip.len() as u32 - cd_offset;
        // EOCD
        zip.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());

        let extracted = extract_zip_entry(&zip, "/lib/onnxruntime.dll").unwrap();
        assert_eq!(extracted, payload);
    }

    #[test]
    fn verify_managed_dylib_detects_tampering_and_missing_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let dylib = dir.path().join("libonnxruntime.so.1.20.1");
        let archive_sha = "67db4dc1561f1e3fd42e619575c82c601ef89849afc7ea85a003abbac1a1a105";
        let payload = b"legitimate-ort-dylib-bytes";
        std::fs::write(&dylib, payload).unwrap();
        std::fs::write(archive_marker_path_for(&dylib).unwrap(), archive_sha).unwrap();

        // Missing dylib .sha256 sidecar must fail closed.
        assert!(verify_managed_dylib_with_expected_archive_sha(&dylib, archive_sha).is_err());

        // Matching sidecar succeeds.
        std::fs::write(dylib_sha256_path_for(&dylib).unwrap(), sha256_hex(payload)).unwrap();
        assert!(verify_managed_dylib_with_expected_archive_sha(&dylib, archive_sha).is_ok());

        // Tampered dylib fails immediately even when archive marker still matches.
        std::fs::write(&dylib, b"tampered-dylib-bytes").unwrap();
        assert!(verify_managed_dylib_with_expected_archive_sha(&dylib, archive_sha).is_err());
    }
}
