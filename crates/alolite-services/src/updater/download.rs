use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct DownloadLimits {
    pub min_bytes: u64,
    pub max_bytes: u64,
    pub timeout: Duration,
}

impl Default for DownloadLimits {
    fn default() -> Self {
        Self {
            min_bytes: 512 * 1024,
            max_bytes: 512 * 1024 * 1024,
            timeout: Duration::from_secs(240),
        }
    }
}

pub struct DownloadRequest<'a> {
    /// Cookie-free HTTP asset URL.
    pub url: &'a str,
    pub asset_name: &'a str,
    pub expected_sha256: Option<&'a str>,
    pub expected_size: Option<u64>,
    pub limits: DownloadLimits,
}

pub fn validate_release_download_url(raw_url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(raw_url)
        .map_err(|_err| "URL tải gói cập nhật không hợp lệ".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Chỉ cho phép tải gói cập nhật qua HTTPS".into());
    }
    let Some(host) = parsed.host_str() else {
        return Err("URL tải gói cập nhật thiếu tên miền".into());
    };
    let host_lower = host.to_ascii_lowercase();
    let host_lower = host_lower.trim_end_matches('.');
    let allowed = match host_lower {
        "github.com" => parsed.path().starts_with("/ngxccc/alolite/releases/"),
        "objects.githubusercontent.com"
        | "release-assets.githubusercontent.com"
        | "github-releases.githubusercontent.com" => true,
        _ => false,
    };
    if !allowed {
        return Err(format!(
            "Từ chối tải gói cập nhật từ máy chủ không tin cậy: {host_lower}"
        ));
    }
    Ok(())
}

pub fn validate_asset_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':', '\0'])
        || name.chars().any(char::is_control)
    {
        return Err("Tên gói cập nhật không hợp lệ".into());
    }
    Ok(())
}

/// Caller must supply a cookie-free client; validates URL, size, mandatory SHA-256, and PE/ELF signature before returning.
pub async fn download_release(
    client: &reqwest::Client,
    request: &DownloadRequest<'_>,
    mut progress: impl FnMut(u64, u64),
) -> Result<Vec<u8>, String> {
    validate_asset_name(request.asset_name)?;
    let limits = request.limits;
    if limits.min_bytes > limits.max_bytes || limits.max_bytes > usize::MAX as u64 {
        return Err("Giới hạn dung lượng cập nhật không hợp lệ".into());
    }
    let Some(expected_hash) = request.expected_sha256 else {
        return Err("Thiếu mã kiểm tra toàn vẹn SHA-256 của gói cập nhật".into());
    };
    if expected_hash.len() != 64 || !expected_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Mã SHA-256 của gói cập nhật không hợp lệ".into());
    }
    if request
        .expected_size
        .is_some_and(|size| size > limits.max_bytes)
    {
        return Err("Gói cập nhật vượt giới hạn dung lượng".into());
    }
    let transfer = async {
        let mut response = client
            .get(request.url)
            .timeout(limits.timeout)
            .send()
            .await
            .map_err(|e| format!("Tải gói cập nhật thất bại: {e}"))?
            .error_for_status()
            .map_err(|e| format!("Máy chủ cập nhật trả về lỗi: {e}"))?;
        let length = response.content_length();
        if length.is_some_and(|size| size > limits.max_bytes) {
            return Err("Gói cập nhật vượt giới hạn dung lượng".into());
        }
        if let (Some(expected), Some(actual)) = (request.expected_size, length) {
            if expected != actual {
                return Err("Dung lượng gói cập nhật không khớp metadata".into());
            }
        }
        let total = request.expected_size.or(length).unwrap_or(0);
        let mut bytes = Vec::new();
        let mut hasher = Sha256::new();
        let mut last_progress = std::time::Instant::now();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("Ngắt kết nối khi đang tải cập nhật: {e}"))?
        {
            if (chunk.len() as u64) > limits.max_bytes.saturating_sub(bytes.len() as u64) {
                return Err("Gói cập nhật vượt giới hạn dung lượng".into());
            }
            hasher.update(&chunk);
            bytes.extend_from_slice(&chunk);
            if last_progress.elapsed() >= Duration::from_millis(80) {
                progress(bytes.len() as u64, total);
                last_progress = std::time::Instant::now();
            }
        }
        let actual = bytes.len() as u64;
        if actual < limits.min_bytes {
            return Err("Gói cập nhật tải về quá nhỏ".into());
        }
        if length.is_some_and(|size| size != actual)
            || request.expected_size.is_some_and(|size| size != actual)
        {
            return Err("Gói cập nhật tải về chưa hoàn tất".into());
        }
        if let Some(expected) = request.expected_sha256 {
            let actual = alolite_common::hex_lower(&hasher.finalize());
            if !actual.eq_ignore_ascii_case(expected) {
                return Err("Mã kiểm tra toàn vẹn SHA-256 không khớp".into());
            }
        }
        let name = request.asset_name.to_ascii_lowercase();
        if name.ends_with(".exe") && !bytes.starts_with(b"MZ") {
            return Err("File cập nhật không có chữ ký PE hợp lệ".into());
        }
        if name.ends_with(".appimage") && !bytes.starts_with(b"\x7fELF") {
            return Err("File cập nhật không có chữ ký ELF hợp lệ".into());
        }
        progress(actual, total.max(actual));
        Ok(bytes)
    };
    tokio::time::timeout(limits.timeout, transfer)
        .await
        .map_err(|err| format!("Tải gói cập nhật quá thời gian cho phép: {err}"))?
}

#[cfg(test)]
mod tests {
    use super::validate_release_download_url;

    #[test]
    fn release_download_url_allowlist_blocks_untrusted_origins() {
        assert!(validate_release_download_url(
            "https://github.com/ngxccc/alolite/releases/download/v0.6.3/AloLite.AppImage"
        )
        .is_ok());
        assert!(validate_release_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        )
        .is_ok());
        assert!(validate_release_download_url(
            "http://github.com/ngxccc/alolite/releases/download/v0.6.3/AloLite.AppImage"
        )
        .is_err());
        assert!(validate_release_download_url(
            "https://github.com/attacker/alolite/releases/download/v0.6.3/AloLite.AppImage"
        )
        .is_err());
        assert!(
            validate_release_download_url("https://evil.example.com/AloLite.AppImage").is_err()
        );
    }
}
