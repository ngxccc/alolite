use super::{StoreError, StoreHandle};
use crate::common::data_dir::{ensure_parent_dir, write_private_atomic, AppPaths};

impl StoreHandle {
    pub(in crate::core::engine) async fn write_hidden_pin_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
        pin_hash: String,
    ) -> Result<(), StoreError> {
        let uin = expected_uin.trim();
        if uin.is_empty() {
            return Err(StoreError::Storage(anyhow::anyhow!(
                "missing active account UIN"
            )));
        }
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, _pool, _tracker| {
                write_hidden_pin_sync(&paths, &uin_owned, &pin_hash).map_err(StoreError::Storage)
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn remove_hidden_pin_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> Result<(), StoreError> {
        let uin = expected_uin.trim();
        if uin.is_empty() {
            return Err(StoreError::Storage(anyhow::anyhow!(
                "missing active account UIN"
            )));
        }
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, _pool, _tracker| {
                remove_hidden_pin_sync(&paths, &uin_owned);
                Ok(())
            },
        )
        .await
    }

    pub(in crate::core::engine) async fn read_hidden_pin_for(
        &self,
        expected_uin: &str,
        expected_epoch: u64,
    ) -> Result<String, StoreError> {
        let uin = expected_uin.trim();
        if uin.is_empty() {
            return Ok(String::new());
        }
        let uin_owned = uin.to_string();
        self.run_epoch_guarded(
            uin,
            expected_epoch,
            move |paths, _db_path, _pool, _tracker| Ok(read_hidden_pin_sync(&paths, &uin_owned)),
        )
        .await
    }
}

fn write_hidden_pin_sync(paths: &AppPaths, uin: &str, pin_hash: &str) -> anyhow::Result<()> {
    let dest = paths.account_hidden_pin_file(uin);
    ensure_parent_dir(&dest)?;
    write_private_atomic(&dest, pin_hash.as_bytes())?;
    if can_claim_legacy_hidden_pin(paths, uin) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of legacy global hidden PIN file after per-account write"
        )]
        let _ = std::fs::remove_file(paths.legacy_hidden_pin_file());
    }
    Ok(())
}

fn remove_hidden_pin_sync(paths: &AppPaths, uin: &str) {
    let dest = paths.account_hidden_pin_file(uin);
    if let Err(err) = std::fs::remove_file(&dest) {
        if err.kind() != std::io::ErrorKind::NotFound {
            crate::logger::log_error("core::remove_hidden_pin_for", &err.to_string());
        }
    }
    if can_claim_legacy_hidden_pin(paths, uin) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of legacy global hidden PIN file on reset"
        )]
        let _ = std::fs::remove_file(paths.legacy_hidden_pin_file());
    }
}

fn read_hidden_pin_sync(paths: &AppPaths, uin: &str) -> String {
    let dest = paths.account_hidden_pin_file(uin);
    if let Ok(content) = std::fs::read_to_string(&dest) {
        let trimmed = content.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let legacy = paths.legacy_hidden_pin_file();
    let Ok(legacy_content) = std::fs::read_to_string(&legacy) else {
        return String::new();
    };
    let trimmed = legacy_content.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // Only migrate the legacy global file when no other saved account exists so
    // Account A's PIN can never be claimed by Account B on multi-account hosts.
    if !can_claim_legacy_hidden_pin(paths, uin) {
        crate::logger::log_tag(
            "core::store",
            crate::logger::LogLevel::Info,
            "skipping legacy hidden PIN migration in multi-account directory",
        );
        return String::new();
    }
    if let Err(err) =
        ensure_parent_dir(&dest).and_then(|()| write_private_atomic(&dest, trimmed.as_bytes()))
    {
        crate::logger::log_error("core::migrate_hidden_pin", &err.to_string());
    } else {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort removal of legacy global hidden PIN file after migration"
        )]
        let _ = std::fs::remove_file(&legacy);
        crate::logger::log_tag(
            "core::store",
            crate::logger::LogLevel::Debug,
            "migrated legacy hidden PIN file to per-account path",
        );
    }
    trimmed.to_string()
}

fn can_claim_legacy_hidden_pin(paths: &AppPaths, expected_uin: &str) -> bool {
    let expected_session = paths.account_session_file(expected_uin);
    let expected_name = expected_session
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(paths.accounts_dir()) else {
        return true;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.ends_with(".json") || name_str.ends_with("_threads.json") {
            continue;
        }
        if name_str != expected_name {
            return false;
        }
    }
    true
}
