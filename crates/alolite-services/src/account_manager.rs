use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use alolite_common::data_dir::{validate_account_id, AppPaths};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedSessionWireData {
    #[serde(rename = "login")]
    login: Option<PersistedLoginWireData>,
}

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
    fn uin(&self) -> &str {
        self.uin
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }

    fn display_name(&self) -> &str {
        self.display_name
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Người dùng Zalo")
    }

    fn avatar(&self) -> Option<String> {
        self.avatar
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct AccountProfile {
    pub uin: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub last_active_ts: i64,
    pub is_current: bool,
}

pub fn accounts_dir(paths: &AppPaths) -> PathBuf {
    paths.accounts_dir()
}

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
            if file_stem.ends_with("_threads") || file_stem.ends_with("_settings") {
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

pub fn save_current_account_snapshot(paths: &AppPaths, uin: &str) -> Result<()> {
    if uin.is_empty() {
        return Ok(());
    }
    let uin = validate_account_id(uin)?;
    let session_file = paths.session_file();
    let Ok(raw) = std::fs::read(&session_file) else {
        return Ok(());
    };
    let Ok(persisted) = serde_json::from_slice::<PersistedSessionWireData>(&raw) else {
        return Ok(());
    };
    let Some(login) = persisted.login else {
        return Ok(());
    };
    if login.uin() != uin {
        return Ok(());
    }
    let dest = paths.account_session_file(uin);
    alolite_common::data_dir::ensure_parent_dir(&dest)?;
    alolite_common::data_dir::write_private_atomic(&dest, &raw)?;
    Ok(())
}

pub fn switch_to_account(paths: &AppPaths, current_uin: &str, target_uin: &str) -> Result<()> {
    let target_uin = validate_account_id(target_uin)?;
    let target_session = paths.account_session_file(target_uin);
    // Validate the target before touching the live session files: a bad UIN must not
    // leave the app without `session.json`.
    if !target_session.exists() {
        anyhow::bail!("Không tìm thấy dữ liệu phiên của tài khoản {target_uin}");
    }
    if !current_uin.is_empty() && current_uin != target_uin {
        validate_account_id(current_uin)?;
        // Best-effort snapshot of the outgoing account; target switch proceeds even if live session was removed.
        if let Err(err) = save_current_account_snapshot(paths, current_uin) {
            alolite_common::logger::log_error("account_manager", &format!("save snapshot: {err}"));
        }
    }
    let target_bytes = std::fs::read(&target_session)?;
    let session_file = paths.session_file();
    alolite_common::data_dir::ensure_parent_dir(&session_file)?;
    alolite_common::data_dir::write_private_atomic(&session_file, &target_bytes)?;
    // Best-effort cleanup of legacy shared cache so stale threads never surface on empty UIN.
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of legacy shared threads cache"
    )]
    let _ = std::fs::remove_file(paths.threads_cache_file());
    Ok(())
}

fn session_file_belongs_to_uin(session_path: &std::path::Path, uin: &str) -> bool {
    let Ok(raw) = std::fs::read(session_path) else {
        return false;
    };
    let Ok(persisted) = serde_json::from_slice::<PersistedSessionWireData>(&raw) else {
        return false;
    };
    persisted.login.as_ref().is_some_and(|l| l.uin() == uin)
}

pub fn delete_saved_account(paths: &AppPaths, uin: &str) -> Result<()> {
    let uin = validate_account_id(uin)?;
    let db_path = paths.account_history_db(uin)?;
    let mut wal = db_path.as_os_str().to_os_string();
    wal.push("-wal");
    let mut shm = db_path.as_os_str().to_os_string();
    shm.push("-shm");
    let mut journal = db_path.as_os_str().to_os_string();
    journal.push("-journal");
    let active_session_path = paths.session_file();
    let clear_active_session = session_file_belongs_to_uin(&active_session_path, uin);
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort account artifact removal; missing files are expected"
    )]
    {
        let _ = std::fs::remove_file(paths.account_session_file(uin));
        let _ = std::fs::remove_file(paths.account_settings_file(uin));
        let _ = std::fs::remove_file(paths.account_threads_cache_file(uin));
        let _ = std::fs::remove_file(paths.account_hidden_pin_file(uin));
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(wal);
        let _ = std::fs::remove_file(shm);
        let _ = std::fs::remove_file(journal);
        if clear_active_session {
            let _ = std::fs::remove_file(&active_session_path);
            let _ = std::fs::remove_file(paths.threads_cache_file());
        }
    }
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
            assert!(paths.account_history_db("").is_err());
            if !bad.trim().is_empty() {
                assert!(paths
                    .account_history_db(bad)
                    .unwrap()
                    .starts_with(paths.accounts_dir()));
            }
        }

        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep-me");
    }

    #[test]
    fn save_current_account_snapshot_ignores_legacy_globals_and_mismatched_session() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::create_dir_all(paths.accounts_dir()).unwrap();

        std::fs::write(
            paths.session_file(),
            r#"{"login":{"uin":"111","display_name":"Acc A"}}"#,
        )
        .unwrap();
        std::fs::write(paths.threads_cache_file(), r#"[{"id":"t_a","name":"A"}]"#).unwrap();

        // Mismatched UIN must not overwrite accounts/222.json with Acc A's session.json.
        save_current_account_snapshot(&paths, "222").unwrap();
        assert!(!paths.account_session_file("222").exists());
        assert!(!paths.account_threads_cache_file("222").exists());
        assert!(!paths.account_history_db("222").unwrap().exists());

        // Matching UIN saves only the session snapshot and never copies legacy global files.
        save_current_account_snapshot(&paths, "111").unwrap();
        assert!(paths.account_session_file("111").exists());
        assert!(!paths.account_threads_cache_file("111").exists());
        assert!(!paths.account_history_db("111").unwrap().exists());
    }

    #[test]
    fn switch_to_account_isolates_per_account_db_and_cache_without_creating_legacy_globals() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::create_dir_all(paths.accounts_dir()).unwrap();

        let sess_a = r#"{"login":{"uin":"111","display_name":"Acc A"}}"#;
        let sess_b = r#"{"login":{"uin":"222","display_name":"Acc B"}}"#;
        std::fs::write(paths.session_file(), sess_a).unwrap();
        std::fs::write(paths.account_session_file("111"), sess_a).unwrap();
        std::fs::write(paths.account_session_file("222"), sess_b).unwrap();
        std::fs::write(paths.account_threads_cache_file("111"), b"threads-a").unwrap();
        std::fs::write(paths.account_threads_cache_file("222"), b"threads-b").unwrap();
        std::fs::write(paths.account_history_db("111").unwrap(), b"db-a").unwrap();
        std::fs::write(paths.account_history_db("222").unwrap(), b"db-b").unwrap();
        std::fs::write(paths.threads_cache_file(), b"stale-global-threads").unwrap();

        switch_to_account(&paths, "111", "222").unwrap();

        assert_eq!(
            std::fs::read_to_string(paths.session_file()).unwrap(),
            sess_b
        );
        assert!(!paths.threads_cache_file().exists());
        assert_eq!(
            std::fs::read(paths.account_threads_cache_file("111")).unwrap(),
            b"threads-a"
        );
        assert_eq!(
            std::fs::read(paths.account_threads_cache_file("222")).unwrap(),
            b"threads-b"
        );
        assert_eq!(
            std::fs::read(paths.account_history_db("111").unwrap()).unwrap(),
            b"db-a"
        );
        assert_eq!(
            std::fs::read(paths.account_history_db("222").unwrap()).unwrap(),
            b"db-b"
        );
    }

    #[test]
    fn delete_saved_account_removes_settings_sidecars_and_matching_active_session() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::create_dir_all(paths.accounts_dir()).unwrap();

        let sess_a = r#"{"login":{"uin":"111","display_name":"Acc A"}}"#;
        let sess_b = r#"{"login":{"uin":"222","display_name":"Acc B"}}"#;
        std::fs::write(paths.session_file(), sess_a).unwrap();
        std::fs::write(paths.threads_cache_file(), b"global-threads").unwrap();
        std::fs::write(paths.account_session_file("111"), sess_a).unwrap();
        std::fs::write(paths.account_settings_file("111"), b"{}").unwrap();
        std::fs::write(paths.account_threads_cache_file("111"), b"threads-a").unwrap();
        std::fs::write(paths.account_hidden_pin_file("111"), b"pin-a").unwrap();
        let db_a = paths.account_history_db("111").unwrap();
        std::fs::write(&db_a, b"db-a").unwrap();
        let mut wal_a = db_a.as_os_str().to_os_string();
        wal_a.push("-wal");
        let mut shm_a = db_a.as_os_str().to_os_string();
        shm_a.push("-shm");
        std::fs::write(&wal_a, b"wal-a").unwrap();
        std::fs::write(&shm_a, b"shm-a").unwrap();

        std::fs::write(paths.account_session_file("222"), sess_b).unwrap();
        std::fs::write(paths.account_settings_file("222"), b"{}").unwrap();

        // Deleting account 222 leaves active session.json (which belongs to 111) intact.
        delete_saved_account(&paths, "222").unwrap();
        assert!(!paths.account_session_file("222").exists());
        assert!(!paths.account_settings_file("222").exists());
        assert!(paths.session_file().exists());

        // Deleting account 111 removes all per-account artifacts and matching active session.json.
        delete_saved_account(&paths, "111").unwrap();
        assert!(!paths.account_session_file("111").exists());
        assert!(!paths.account_settings_file("111").exists());
        assert!(!paths.account_threads_cache_file("111").exists());
        assert!(!paths.account_hidden_pin_file("111").exists());
        assert!(!db_a.exists());
        assert!(!std::path::Path::new(&wal_a).exists());
        assert!(!std::path::Path::new(&shm_a).exists());
        assert!(!paths.session_file().exists());
        assert!(!paths.threads_cache_file().exists());
    }
}
