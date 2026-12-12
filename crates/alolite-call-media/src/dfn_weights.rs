//! On-demand loader and background downloader for DeepFilterNet3 weights (`dfn3.weights`).
//!
//! Keeps the 8.2 MB neural-network weights out of shipped installers by caching them under
//! `<data_dir>/models/dfn3.weights` on first use. Audio capture threads call
//! [`ensure_weights_ready_nonblocking`], which never blocks: while weights are loading or
//! downloading, WebRTC `sonora-ns` continues suppressing noise seamlessly.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use sha2::{Digest, Sha256};

const STATE_IDLE: u8 = 0;
const STATE_LOADING: u8 = 1;

static WEIGHTS_CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();
static LOADER_STATE: AtomicU8 = AtomicU8::new(STATE_IDLE);

/// Registers the `<data_dir>/models/dfn3.weights` cache path once at engine startup.
pub fn set_weights_cache_path(path: PathBuf) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "first engine instance wins; subsequent calls are no-ops"
    )]
    let _ = WEIGHTS_CACHE_PATH.set(path);
}

/// Non-blocking check for real-time audio threads.
///
/// Returns `true` once weights are loaded in memory; otherwise triggers a single background
/// load/download task and returns `false` immediately.
pub fn ensure_weights_ready_nonblocking() -> bool {
    if alolite_deepfilternet::weights_loaded() {
        return true;
    }
    if LOADER_STATE
        .compare_exchange(
            STATE_IDLE,
            STATE_LOADING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return false;
    }

    let spawn_res = std::thread::Builder::new()
        .name("alolite-dfn-weights".to_string())
        .spawn(|| {
            if let Err(err) = load_or_download_weights() {
                alolite_common::logger::log_tag(
                    "call",
                    alolite_common::logger::LogLevel::Warn,
                    &format!(
                        "DeepFilterNet3 weights unavailable (falling back to WebRTC NS): {err}"
                    ),
                );
                // Cooldown before allowing another download attempt so failed networks do not spin.
                std::thread::sleep(Duration::from_secs(30));
                LOADER_STATE.store(STATE_IDLE, Ordering::Release);
            }
        });

    if spawn_res.is_err() {
        LOADER_STATE.store(STATE_IDLE, Ordering::Release);
    }
    false
}

fn load_or_download_weights() -> Result<(), String> {
    if let Some(env_path) = std::env::var_os("ALOLITE_DFN3_WEIGHTS_PATH").filter(|v| !v.is_empty())
    {
        let path = PathBuf::from(env_path);
        return load_verified_file(&path);
    }

    let cache_path = resolve_cache_path()?;
    if cache_path.is_file() {
        match load_verified_file(&cache_path) {
            Ok(()) => return Ok(()),
            Err(err) => {
                alolite_common::logger::log_tag(
                    "call",
                    alolite_common::logger::LogLevel::Warn,
                    &format!(
                        "cached dfn3.weights at {} failed verification ({err}); re-downloading",
                        cache_path.display()
                    ),
                );
            }
        }
    }

    let url = std::env::var("ALOLITE_DFN3_WEIGHTS_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| alolite_deepfilternet::WEIGHTS_DEFAULT_URL.to_string());

    alolite_common::logger::log_tag(
        "call",
        alolite_common::logger::LogLevel::Info,
        &format!("downloading DeepFilterNet3 weights from {url}"),
    );

    let bytes = download_bytes(&url)?;
    verify_weights_bytes(&bytes)?;

    if let Err(err) = alolite_common::data_dir::write_private_atomic(&cache_path, &bytes) {
        alolite_common::logger::log_tag(
            "call",
            alolite_common::logger::LogLevel::Warn,
            &format!(
                "failed to cache dfn3.weights at {}: {err}",
                cache_path.display()
            ),
        );
    }

    alolite_deepfilternet::load_weights_from_bytes(&bytes)?;
    alolite_common::logger::log_tag(
        "call",
        alolite_common::logger::LogLevel::Info,
        "DeepFilterNet3 weights loaded and active",
    );
    Ok(())
}

fn resolve_cache_path() -> Result<PathBuf, String> {
    if let Some(path) = WEIGHTS_CACHE_PATH.get() {
        return Ok(path.clone());
    }
    alolite_common::data_dir::initialize(&[])
        .map(|paths| paths.dfn3_weights_file())
        .map_err(|err| format!("failed to resolve app data dir: {err}"))
}

fn load_verified_file(path: &Path) -> Result<(), String> {
    let bytes =
        std::fs::read(path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    verify_weights_bytes(&bytes)?;
    alolite_deepfilternet::load_weights_from_bytes(&bytes)
}

fn verify_weights_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() != alolite_deepfilternet::WEIGHTS_BYTE_LEN {
        return Err(format!(
            "unexpected length: expected {} bytes, got {}",
            alolite_deepfilternet::WEIGHTS_BYTE_LEN,
            bytes.len()
        ));
    }
    let hex_digest = alolite_common::hex_lower(&Sha256::digest(bytes));
    if hex_digest != alolite_deepfilternet::WEIGHTS_SHA256 {
        return Err(format!(
            "SHA-256 mismatch: expected {}, got {hex_digest}",
            alolite_deepfilternet::WEIGHTS_SHA256
        ));
    }
    Ok(())
}

fn download_bytes(url: &str) -> Result<Vec<u8>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| format!("failed to build download runtime: {err}"))?;

    rt.block_on(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|err| format!("failed to build HTTP client: {err}"))?;
        let resp = client
            .get(url)
            .send()
            .await
            .map_err(|err| format!("HTTP request failed: {err}"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP status {}", resp.status()));
        }
        let body = resp
            .bytes()
            .await
            .map_err(|err| format!("failed to read response body: {err}"))?;
        Ok(body.to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_weights_bytes_rejects_wrong_length_and_hash() {
        assert!(verify_weights_bytes(&[]).is_err());
        let bad = vec![0u8; alolite_deepfilternet::WEIGHTS_BYTE_LEN];
        assert!(verify_weights_bytes(&bad).is_err());
    }
}
