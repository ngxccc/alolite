//! Multi-account management for AloLite.
//!
//! Stores isolated account sessions, thread caches, and history databases in `accounts/<uin>.*`.

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::common::data_dir::{validate_account_id, AppPaths};

/// `login` object of a persisted `session.json` (one per Zalo account).
///
/// # Wire Response Example
/// ```json
/// {
///   "login": {
///     "uin": "1234567890",
///     "display_name": "Ngọc Trần",
///     "avatar": "https://avatar.example/240"
///   }
/// }
/// ```
///
/// # Core Transformation
/// Feeds [`AccountProfile`]; an empty `uin` means the file is not a usable account session and is
/// skipped by the caller.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedSessionWireData {
    #[serde(rename = "login")]
    login: Option<PersistedLoginWireData>,
}

/// `login` block of a persisted `session.json`.
///
/// # Wire Response Example
/// ```json
/// { "uin": "1234567890", "display_name": "Ngọc Trần", "avatar": "https://avatar.example/240" }
/// ```
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedLoginWireData {
    #[serde(rename = "uin")]
    uin: Option<serde_json::Value>,
    #[serde(rename = "display_name")]
    display_name: Option<serde_json::Value>,
    #[serde(rename = "avatar")]
    avatar: Option<serde_json::Value>,
}

impl PersistedLoginWireData {
    /// Account id (`uin`), empty when absent.
    fn uin(&self) -> &str {
        self.uin
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }

    /// Display name, defaulting to the Vietnamese fallback label.
    fn display_name(&self) -> &str {
        self.display_name
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Người dùng Zalo")
    }

    /// Avatar URL, when present.
    fn avatar(&self) -> Option<String> {
        self.avatar
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
pub struct AccountProfile {
    pub uin: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub last_active_ts: i64,
    pub is_current: bool,
}

/// Return the per-account isolation directory (`<data_dir>/accounts/`).
pub fn accounts_dir(paths: &AppPaths) -> PathBuf {
    paths.accounts_dir()
}

/// List all saved accounts in the `accounts/` directory under `paths`.
pub fn list_saved_accounts(paths: &AppPaths, current_uin: &str) -> Vec<AccountProfile> {
    let dir = accounts_dir(paths);
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("json") {
            let file_stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if file_stem.ends_with("_threads") {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    let persisted: PersistedSessionWireData =
                        serde_json::from_value(val).unwrap_or_default();
                    if let Some(login) = persisted.login {
                        let uin = login.uin().to_string();
                        if !uin.is_empty() {
                            let display_name = login.display_name().to_string();
                            let avatar = login.avatar();
                            let is_current = uin == current_uin;
                            let last_active_ts = entry
                                .metadata()
                                .and_then(|m| m.modified())
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            out.push(AccountProfile {
                                uin,
                                display_name,
                                avatar,
                                last_active_ts,
                                is_current,
                            });
                        }
                    }
                }
            }
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.last_active_ts));
    out
}

/// Save the current session and caches into `<data_dir>/accounts/<uin>.*`.
pub fn save_current_account_snapshot(paths: &AppPaths, uin: &str) -> Result<()> {
    if uin.is_empty() {
        return Ok(());
    }
    let uin = validate_account_id(uin)?;
    let dir = accounts_dir(paths);
    std::fs::create_dir_all(&dir)?;
    let session_file = paths.session_file();
    if session_file.exists() {
        let _ = std::fs::copy(&session_file, paths.account_session_file(uin));
    }
    let threads_cache = paths.threads_cache_file();
    if threads_cache.exists() {
        let _ = std::fs::copy(&threads_cache, paths.account_threads_cache_file(uin));
    }
    let legacy_db = paths.legacy_history_db();
    if legacy_db.exists() {
        let _ = std::fs::copy(&legacy_db, paths.account_history_db(uin));
    }
    Ok(())
}

/// Switch to a target account:
/// 1. Saves current account snapshot to `<data_dir>/accounts/<current_uin>.*`
/// 2. Restores `<data_dir>/accounts/<target_uin>.*` into active session, thread cache, and DB paths
pub fn switch_to_account(paths: &AppPaths, current_uin: &str, target_uin: &str) -> Result<()> {
    let target_uin = validate_account_id(target_uin)?;
    let target_session = paths.account_session_file(target_uin);
    // Validate the target before touching the live session files: a bad UIN must not
    // leave the app without `session.json`.
    if !target_session.exists() {
        anyhow::bail!("Không tìm thấy dữ liệu phiên của tài khoản {target_uin}");
    }
    if !current_uin.is_empty() {
        validate_account_id(current_uin)?;
        let _ = save_current_account_snapshot(paths, current_uin);
    }
    let session_file = paths.session_file();
    let threads_cache = paths.threads_cache_file();
    let legacy_db = paths.legacy_history_db();
    let _ = std::fs::remove_file(&session_file);
    let _ = std::fs::remove_file(&threads_cache);
    let _ = std::fs::remove_file(&legacy_db);

    std::fs::copy(&target_session, &session_file)?;

    let target_threads = paths.account_threads_cache_file(target_uin);
    if target_threads.exists() {
        let _ = std::fs::copy(&target_threads, &threads_cache);
    }

    let target_db = paths.account_history_db(target_uin);
    if target_db.exists() {
        let _ = std::fs::copy(&target_db, &legacy_db);
    }
    Ok(())
}

/// Delete a saved account from `<data_dir>/accounts/`.
pub fn delete_saved_account(paths: &AppPaths, uin: &str) -> Result<()> {
    let uin = validate_account_id(uin)?;
    let _ = std::fs::remove_file(paths.account_session_file(uin));
    let _ = std::fs::remove_file(paths.account_threads_cache_file(uin));
    let _ = std::fs::remove_file(paths.account_history_db(uin));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_manager_rejects_path_traversal_and_empty_uin() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::create_dir_all(paths.accounts_dir()).unwrap();
        let sentinel = dir.path().join("outside.json");
        std::fs::write(&sentinel, b"keep-me").unwrap();

        assert!(delete_saved_account(&paths, "").is_err());
        for bad in ["../outside", "..\\outside", "a/b", "a\\b", "..", "."] {
            assert!(
                delete_saved_account(&paths, bad).is_err(),
                "delete_saved_account accepted {bad:?}"
            );
            assert!(
                switch_to_account(&paths, "100", bad).is_err(),
                "switch_to_account accepted target {bad:?}"
            );
            assert!(
                save_current_account_snapshot(&paths, bad).is_err(),
                "save_current_account_snapshot accepted {bad:?}"
            );
            assert!(paths
                .account_session_file(bad)
                .starts_with(paths.accounts_dir()));
            assert!(paths
                .account_threads_cache_file(bad)
                .starts_with(paths.accounts_dir()));
            assert!(paths
                .account_history_db(bad)
                .starts_with(paths.accounts_dir()));
        }

        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep-me");
    }
}
