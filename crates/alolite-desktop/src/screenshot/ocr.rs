use std::fmt;
#[cfg(any(target_os = "linux", target_os = "windows", test))]
use std::path::Path;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::path::PathBuf;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::Serialize;

use super::{validate_png_bytes, MAX_SCREENSHOT_BYTES};

#[cfg(any(target_os = "linux", target_os = "windows"))]
const OCR_TIMEOUT: Duration = Duration::from_secs(30);

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OcrResult {
    pub text: String,
    pub engine: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OcrError {
    InvalidImage(String),
    Unsupported(String),
    Timeout,
    ExecutionFailed(String),
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&format_ocr_error_vi(self))
    }
}

pub fn format_ocr_error_vi(err: &OcrError) -> String {
    match err {
        OcrError::InvalidImage(msg) => msg.clone(),
        OcrError::Unsupported(hint) => hint.clone(),
        OcrError::Timeout => "Quá thời gian nhận diện văn bản (30 giây).".to_string(),
        OcrError::ExecutionFailed(msg) => format!("Không thể nhận diện văn bản từ ảnh: {msg}"),
    }
}

pub fn normalize_ocr_text(raw: &str) -> String {
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = Vec::new();
    let mut consecutive_blank = 0usize;

    for line in unified.split('\n') {
        let trimmed_end = line.trim_end();
        if trimmed_end.is_empty() {
            consecutive_blank += 1;
            if consecutive_blank <= 2 {
                lines.push("");
            }
        } else {
            consecutive_blank = 0;
            lines.push(trimmed_end);
        }
    }

    lines.join("\n").trim().to_string()
}

#[cfg(any(target_os = "linux", test))]
pub fn build_tesseract_args(image_path: &Path, lang: &str) -> Vec<std::ffi::OsString> {
    vec![
        image_path.as_os_str().to_os_string(),
        std::ffi::OsString::from("stdout"),
        std::ffi::OsString::from("-l"),
        std::ffi::OsString::from(lang),
        std::ffi::OsString::from("--psm"),
        std::ffi::OsString::from("3"),
    ]
}

#[cfg(any(target_os = "linux", test))]
pub fn is_missing_tesseract_lang(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("error opening data file")
        || lower.contains("failed loading language")
        || lower.contains("tessdata")
}

#[cfg(any(target_os = "windows", test))]
pub const WINDOWS_OCR_IMAGE_ENV: &str = "ALOLITE_OCR_IMAGE_PATH";

#[cfg(any(target_os = "windows", test))]
pub const WINDOWS_OCR_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$imagePath = $env:ALOLITE_OCR_IMAGE_PATH
if ([string]::IsNullOrWhiteSpace($imagePath)) {
    throw 'Missing ALOLITE_OCR_IMAGE_PATH'
}
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.IRandomAccessStream, Windows.Storage.Streams, ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.SoftwareBitmap, Windows.Graphics.Imaging, ContentType=WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Media.Ocr.OcrResult, Windows.Foundation, ContentType=WindowsRuntime]
$null = [Windows.Globalization.Language, Windows.Globalization, ContentType=WindowsRuntime]

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]

function Await-WinRt($op, $resultType) {
    $task = $asTaskGeneric.MakeGenericMethod($resultType).Invoke($null, @($op))
    $task.Wait()
    return $task.Result
}

$file = Await-WinRt ([Windows.Storage.StorageFile]::GetFileFromPathAsync($imagePath)) ([Windows.Storage.StorageFile])
$stream = Await-WinRt ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
$bitmap = $null
try {
    $decoder = Await-WinRt ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
    $bitmap = Await-WinRt ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
    $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
    if ($null -eq $engine) {
        $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage([Windows.Globalization.Language]::new('vi'))
    }
    if ($null -eq $engine) {
        $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage([Windows.Globalization.Language]::new('en-US'))
    }
    if ($null -eq $engine) {
        throw 'Windows OCR engine unavailable'
    }
    $result = Await-WinRt ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
    $lines = $result.Lines | ForEach-Object { $_.Text }
    [Console]::Out.Write(($lines -join "`n"))
} finally {
    if ($null -ne $bitmap) { $bitmap.Dispose() }
    if ($null -ne $stream) { $stream.Dispose() }
}"#;

pub fn decode_and_validate_base64_png(bytes_base64: &str) -> Result<Vec<u8>, OcrError> {
    let trimmed = bytes_base64.trim();
    if trimmed.is_empty() {
        return Err(OcrError::InvalidImage(
            "Dữ liệu ảnh đầu vào cho OCR bị trống.".to_string(),
        ));
    }
    let max_base64_len = MAX_SCREENSHOT_BYTES.div_ceil(3) * 4 + 16;
    if trimmed.len() > max_base64_len {
        return Err(OcrError::InvalidImage(
            "Ảnh chụp màn hình vượt quá giới hạn 20 MiB.".to_string(),
        ));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|err| OcrError::InvalidImage(format!("Dữ liệu base64 không hợp lệ: {err}")))?;
    validate_png_bytes(&bytes).map_err(OcrError::InvalidImage)?;
    Ok(bytes)
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn build_temp_ocr_png_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("alolite_ocr_{pid}_{nanos}.png"))
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
async fn cleanup_temp_file(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of AloLite-owned temporary OCR image"
    )]
    // Ignore missing-file errors if temp file creation failed earlier.
    let _ = tokio::fs::remove_file(path).await;
}

#[cfg(target_os = "linux")]
async fn run_tesseract(image_path: &Path, lang: &str) -> Result<std::process::Output, OcrError> {
    let mut cmd = tokio::process::Command::new("tesseract");
    cmd.args(build_tesseract_args(image_path, lang))
        .kill_on_drop(true);

    match tokio::time::timeout(OCR_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => Err(OcrError::Unsupported(
            "Chưa cài đặt Tesseract OCR. Chạy: sudo apt install tesseract-ocr tesseract-ocr-vie"
                .to_string(),
        )),
        Ok(Err(err)) => Err(OcrError::ExecutionFailed(err.to_string())),
        Err(_elapsed) => Err(OcrError::Timeout),
    }
}

#[cfg(target_os = "linux")]
async fn run_platform_ocr(image_path: &Path) -> Result<OcrResult, OcrError> {
    let primary = run_tesseract(image_path, "vie+eng").await?;
    if primary.status.success() {
        let text = normalize_ocr_text(&String::from_utf8_lossy(&primary.stdout));
        return Ok(OcrResult {
            text,
            engine: "tesseract (vie+eng)".to_string(),
        });
    }

    let stderr = String::from_utf8_lossy(&primary.stderr);
    if is_missing_tesseract_lang(&stderr) {
        let fallback = run_tesseract(image_path, "eng").await?;
        if fallback.status.success() {
            let text = normalize_ocr_text(&String::from_utf8_lossy(&fallback.stdout));
            return Ok(OcrResult {
                text,
                engine: "tesseract (eng)".to_string(),
            });
        }
        let fb_err = String::from_utf8_lossy(&fallback.stderr).trim().to_string();
        return Err(OcrError::ExecutionFailed(fb_err));
    }

    Err(OcrError::ExecutionFailed(stderr.trim().to_string()))
}

#[cfg(target_os = "windows")]
async fn run_platform_ocr(image_path: &Path) -> Result<OcrResult, OcrError> {
    let mut cmd = tokio::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        WINDOWS_OCR_SCRIPT,
    ])
    .env(WINDOWS_OCR_IMAGE_ENV, image_path)
    .creation_flags(CREATE_NO_WINDOW)
    .kill_on_drop(true);

    let output = match tokio::time::timeout(OCR_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => return Err(OcrError::ExecutionFailed(err.to_string())),
        Err(_elapsed) => return Err(OcrError::Timeout),
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.contains("Windows OCR engine unavailable") {
            return Err(OcrError::Unsupported(
                "Windows OCR chưa khả dụng. Vui lòng cài đặt gói ngôn ngữ OCR trong Windows Settings."
                    .to_string(),
            ));
        }
        return Err(OcrError::ExecutionFailed(stderr));
    }

    let text = normalize_ocr_text(&String::from_utf8_lossy(&output.stdout));
    Ok(OcrResult {
        text,
        engine: "winrt-ocr".to_string(),
    })
}

pub async fn extract_text_from_base64_png(bytes_base64: &str) -> Result<OcrResult, String> {
    let png_bytes = decode_and_validate_base64_png(bytes_base64).map_err(|err| err.to_string())?;

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        let tmp_path = build_temp_ocr_png_path();
        if let Err(err) = tokio::fs::write(&tmp_path, &png_bytes).await {
            cleanup_temp_file(&tmp_path).await;
            return Err(format!("Không thể tạo tệp ảnh tạm cho OCR: {err}"));
        }
        let result = run_platform_ocr(&tmp_path).await;
        cleanup_temp_file(&tmp_path).await;
        result.map_err(|err| err.to_string())
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = png_bytes;
        Err(
            OcrError::Unsupported("OCR chưa được hỗ trợ trên hệ điều hành này.".to_string())
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_and_validate_base64_png_rejects_empty_invalid_and_non_png() {
        assert!(decode_and_validate_base64_png("").is_err());
        assert!(decode_and_validate_base64_png("!!!not-base64!!!").is_err());
        let plain = base64::engine::general_purpose::STANDARD.encode(b"plain text");
        assert!(decode_and_validate_base64_png(&plain).is_err());
    }

    #[test]
    fn build_tesseract_args_emits_expected_flags() {
        let args = build_tesseract_args(Path::new("/tmp/sample.png"), "vie+eng");
        let strs: Vec<String> = args
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            strs,
            vec!["/tmp/sample.png", "stdout", "-l", "vie+eng", "--psm", "3"]
        );
    }

    #[test]
    fn is_missing_tesseract_lang_detects_missing_traineddata() {
        assert!(is_missing_tesseract_lang(
            "Error opening data file /usr/share/tesseract-ocr/5/tessdata/vie.traineddata"
        ));
        assert!(is_missing_tesseract_lang("Failed loading language 'vie'"));
        assert!(!is_missing_tesseract_lang("Invalid resolution 0 dpi"));
    }

    #[test]
    fn windows_ocr_script_reads_env_path_loads_winrt_types_and_disposes_resources() {
        assert!(WINDOWS_OCR_SCRIPT.contains(WINDOWS_OCR_IMAGE_ENV));
        assert!(WINDOWS_OCR_SCRIPT.contains("Windows.Storage.Streams.IRandomAccessStream"));
        assert!(WINDOWS_OCR_SCRIPT.contains("Windows.Graphics.Imaging.SoftwareBitmap"));
        assert!(WINDOWS_OCR_SCRIPT.contains("Windows.Media.Ocr.OcrResult"));
        assert!(WINDOWS_OCR_SCRIPT.contains("Windows.Media.Ocr.OcrEngine"));
        assert!(WINDOWS_OCR_SCRIPT.contains("[System.Text.Encoding]::UTF8"));
        assert!(WINDOWS_OCR_SCRIPT.contains("$bitmap.Dispose()"));
        assert!(WINDOWS_OCR_SCRIPT.contains("$stream.Dispose()"));
    }

    #[test]
    fn normalize_ocr_text_preserves_vietnamese_and_collapses_blank_lines() {
        let raw = "  Xin chào   \r\n\r\n\r\n\r\nTiếng Việt có dấu  \r\n  ";
        assert_eq!(normalize_ocr_text(raw), "Xin chào\n\n\nTiếng Việt có dấu");
    }

    #[test]
    fn format_ocr_error_vi_returns_install_hint_for_unsupported() {
        let err = OcrError::Unsupported(
            "Chưa cài đặt Tesseract OCR. Chạy: sudo apt install tesseract-ocr tesseract-ocr-vie"
                .to_string(),
        );
        assert!(format_ocr_error_vi(&err).contains("tesseract-ocr-vie"));
    }
}
