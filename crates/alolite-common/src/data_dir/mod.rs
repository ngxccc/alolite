//! Per-engine data directory layout, path sanitization, platform resolution, and private file I/O.

use anyhow::Result;
use std::path::{Path, PathBuf};

mod fs_ops;
mod resolve;
mod sanitize;
#[cfg(test)]
mod tests;

pub use fs_ops::{
    create_private_temp_file_in, ensure_parent_dir, ensure_private_dir_strict,
    ensure_private_user_temp_dir, is_regular_file, prepare, remove_file_best_effort,
    verify_regular_file_with_sidecar_sha256, write_private_atomic,
};
pub use resolve::{initialize, resolve, StorageEnv, TargetPlatform};
pub use sanitize::{safe_media_cache_stem, validate_account_id};

use fs_ops::ensure_private_dir;
use sanitize::{resolve_core_ipc_socket_file, safe_account_segment};

pub const LEGACY_HISTORY_DB_FILENAME: &str = "zalo_history.db";
pub const THREADS_CACHE_FILENAME: &str = "threads_cache.json";

/// Immutable per-engine storage paths; avoids process-global `cwd` coupling so concurrent instances do not collide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    #[must_use]
    pub fn session_file(&self) -> PathBuf {
        self.data_dir.join("session.json")
    }

    #[must_use]
    pub fn device_file(&self) -> PathBuf {
        self.data_dir.join("device.json")
    }

    #[must_use]
    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("app_settings.json")
    }

    #[must_use]
    pub fn autoreply_file(&self) -> PathBuf {
        self.data_dir.join("autoreply_rules.json")
    }

    #[must_use]
    pub fn custom_stickers_file(&self) -> PathBuf {
        self.data_dir.join("custom_stickers.json")
    }

    #[must_use]
    pub fn threads_cache_file(&self) -> PathBuf {
        self.data_dir.join(THREADS_CACHE_FILENAME)
    }

    #[must_use]
    pub fn legacy_history_db(&self) -> PathBuf {
        self.data_dir.join(LEGACY_HISTORY_DB_FILENAME)
    }

    #[must_use]
    pub fn accounts_dir(&self) -> PathBuf {
        self.data_dir.join("accounts")
    }

    #[must_use]
    pub fn account_session_file(&self, uin: &str) -> PathBuf {
        let safe = safe_account_segment(uin);
        self.accounts_dir().join(format!("{safe}.json"))
    }

    #[must_use]
    pub fn account_settings_file(&self, uin: &str) -> PathBuf {
        if uin.trim().is_empty() {
            return self.settings_file();
        }
        let safe = safe_account_segment(uin);
        self.accounts_dir().join(format!("{safe}_settings.json"))
    }

    #[must_use]
    pub fn account_threads_cache_file(&self, uin: &str) -> PathBuf {
        let safe = safe_account_segment(uin);
        self.accounts_dir().join(format!("{safe}_threads.json"))
    }

    #[must_use]
    pub fn legacy_hidden_pin_file(&self) -> PathBuf {
        self.data_dir.join("hidden_pin.sha256")
    }

    #[must_use]
    pub fn account_hidden_pin_file(&self, uin: &str) -> PathBuf {
        let safe = safe_account_segment(uin);
        self.accounts_dir()
            .join(format!("{safe}_hidden_pin.sha256"))
    }

    /// Returns the legacy DB path when `uin` is empty.
    #[must_use]
    pub fn account_history_db(&self, uin: &str) -> PathBuf {
        if uin.is_empty() {
            self.legacy_history_db()
        } else {
            let safe = safe_account_segment(uin);
            self.accounts_dir().join(format!("{safe}_history.db"))
        }
    }

    #[must_use]
    pub fn stickers_cache_dir(&self) -> PathBuf {
        self.data_dir.join("stickers_cache")
    }

    /// Versioned directory holding re-encoded PNGs served to the WebView via Tauri's asset protocol.
    /// Kept separate from legacy raw bytes and JSON catalogs in `stickers_cache/`.
    #[must_use]
    pub fn rendered_media_cache_dir(&self) -> PathBuf {
        self.stickers_cache_dir().join("v2")
    }

    /// Ensures `rendered_media_cache_dir()` exists with owner-only permissions (`0o700` on Unix)
    /// so Tauri's `asset_protocol_scope().allow_directory(..., false)` succeeds on first launch.
    pub fn ensure_rendered_media_cache_dir(&self) -> Result<PathBuf> {
        let dir = self.rendered_media_cache_dir();
        ensure_private_dir(&dir)?;
        Ok(dir)
    }

    /// Returns a guaranteed direct-child `.png` path inside `rendered_media_cache_dir()`.
    /// Any key containing traversal sequences, separators, leading dots, Windows reserved device
    /// names, or non-allowlisted characters is deterministically SHA-256 hashed.
    #[must_use]
    pub fn rendered_media_cache_file(&self, key: &str) -> PathBuf {
        let safe = safe_media_cache_stem(key);
        self.rendered_media_cache_dir().join(format!("{safe}.png"))
    }

    #[must_use]
    pub fn media_cas_dir(&self) -> PathBuf {
        self.data_dir.join("media_cas")
    }

    #[must_use]
    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    #[must_use]
    pub fn dfn3_weights_file(&self) -> PathBuf {
        self.models_dir().join("dfn3.weights")
    }

    #[must_use]
    pub fn resettable_app_data_dirs(&self) -> Vec<PathBuf> {
        vec![
            self.accounts_dir(),
            self.stickers_cache_dir(),
            self.logs_dir(),
            self.legacy_dump_dir(),
            self.legacy_diagnostics_dir(),
        ]
    }

    #[must_use]
    pub fn resettable_app_data_files(&self) -> Vec<PathBuf> {
        vec![
            self.device_file(),
            self.settings_file(),
            self.legacy_hidden_pin_file(),
            self.data_dir.join("autoreply_rules.json"),
            self.data_dir.join("custom_stickers.json"),
            self.data_dir.join("qr.png"),
            self.data_dir.join("crash.log"),
            self.data_dir.join("call-debug.log"),
            self.data_dir.join("alolite.log"),
            self.data_dir.join("alolite.log.1"),
            self.data_dir.join("sync_v2_message.bin"),
            self.data_dir.join("sync_v2_session.bin"),
            self.data_dir.join("sync_v2_keys.json"),
        ]
    }

    #[must_use]
    pub fn core_owner_lock_file(&self) -> PathBuf {
        self.data_dir.join("core-owner.lock")
    }

    #[must_use]
    pub fn core_ipc_socket_file(&self) -> PathBuf {
        let xdg_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let xdg_cache_home = std::env::var_os("XDG_CACHE_HOME")
            .or_else(|| std::env::var_os("LOCALAPPDATA"))
            .map(PathBuf::from);
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        resolve_core_ipc_socket_file(
            &self.data_dir,
            xdg_runtime_dir.as_deref(),
            xdg_cache_home.as_deref(),
            home.as_deref(),
        )
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    #[must_use]
    pub fn app_logs_dir(&self) -> PathBuf {
        self.logs_dir().join("app")
    }

    #[must_use]
    pub fn call_logs_dir(&self) -> PathBuf {
        self.logs_dir().join("call")
    }

    #[must_use]
    pub fn crash_logs_dir(&self) -> PathBuf {
        self.logs_dir().join("crash")
    }

    #[must_use]
    pub fn diagnostics_dir(&self) -> PathBuf {
        self.logs_dir().join("diagnostics")
    }

    pub const DUMP_DIR_NAME: &'static str = "dump";

    #[must_use]
    pub fn dump_dir(&self) -> PathBuf {
        self.logs_dir().join(Self::DUMP_DIR_NAME)
    }

    #[must_use]
    pub fn dump_session_dir(&self, date_slug: &str, time_slug: &str, pid: u32) -> PathBuf {
        self.dump_dir()
            .join(date_slug)
            .join(format!("{time_slug}-pid{pid}"))
    }

    #[must_use]
    pub fn latest_app_log_file(&self) -> PathBuf {
        self.logs_dir().join("latest.log")
    }

    #[must_use]
    pub fn app_session_log_file(&self, app_name: &str, timestamp_slug: &str, pid: u32) -> PathBuf {
        self.app_logs_dir()
            .join(format!("{app_name}-{timestamp_slug}-pid{pid}.log"))
    }

    #[must_use]
    pub fn call_session_log_file(&self, timestamp_slug: &str, pid: u32) -> PathBuf {
        self.call_logs_dir()
            .join(format!("call-{timestamp_slug}-pid{pid}.log"))
    }

    #[must_use]
    pub fn crash_session_log_file(&self, timestamp_slug: &str, pid: u32) -> PathBuf {
        self.crash_logs_dir()
            .join(format!("crash-{timestamp_slug}-pid{pid}.log"))
    }

    #[must_use]
    pub fn legacy_diagnostics_dir(&self) -> PathBuf {
        self.data_dir.join("diagnostics")
    }

    #[must_use]
    pub fn legacy_dump_dir(&self) -> PathBuf {
        self.data_dir.join("dump")
    }

    #[must_use]
    pub fn legacy_app_log_files(&self) -> [PathBuf; 2] {
        [
            self.data_dir.join("alolite.log"),
            self.data_dir.join("alolite.log.1"),
        ]
    }

    #[must_use]
    pub fn legacy_call_debug_log_file(&self) -> PathBuf {
        self.data_dir.join("call-debug.log")
    }

    #[must_use]
    pub fn legacy_crash_log_file(&self) -> PathBuf {
        self.data_dir.join("crash.log")
    }

    #[must_use]
    pub fn qr_image_file(&self) -> PathBuf {
        self.data_dir.join("qr.png")
    }

    #[must_use]
    pub fn crash_log_file(&self) -> PathBuf {
        self.crash_logs_dir().join("crash.log")
    }

    #[must_use]
    pub fn call_debug_log_file(&self) -> PathBuf {
        self.call_logs_dir().join("call-debug.log")
    }

    #[must_use]
    pub fn app_log_file(&self) -> PathBuf {
        self.latest_app_log_file()
    }

    #[must_use]
    pub fn rotated_log_file(path: &Path) -> PathBuf {
        let mut os = path.as_os_str().to_os_string();
        os.push(".1");
        PathBuf::from(os)
    }

    #[must_use]
    pub fn sync_v2_temp_files(&self) -> [PathBuf; 3] {
        [
            self.data_dir.join("sync_v2_message.bin"),
            self.data_dir.join("sync_v2_session.bin"),
            self.data_dir.join("sync_v2_keys.json"),
        ]
    }
}
