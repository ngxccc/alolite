use super::{StoreError, StoreHandle};
use alolite_common::data_dir::{ensure_parent_dir, write_private_atomic, AppPaths};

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
    Ok(())
}

fn remove_hidden_pin_sync(paths: &AppPaths, uin: &str) {
    let dest = paths.account_hidden_pin_file(uin);
    if let Err(err) = std::fs::remove_file(&dest) {
        if err.kind() != std::io::ErrorKind::NotFound {
            alolite_common::logger::log_error("core::remove_hidden_pin_for", &err.to_string());
        }
    }
}

fn read_hidden_pin_sync(paths: &AppPaths, uin: &str) -> String {
    let dest = paths.account_hidden_pin_file(uin);
    std::fs::read_to_string(&dest)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
}
