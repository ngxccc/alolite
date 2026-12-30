//! Storage usage inspection, safe cache clearing, and chat history export (Refs #334).

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use super::CoreEngine;
use alolite_storage::export::{
    export_messages_csv, export_messages_json, export_messages_markdown,
};
use alolite_storage::usage::{clear_cache_dir, compute_storage_usage, StorageUsageBreakdown};
use alolite_storage::StoredMessage;

/// Upper bound of messages exported per call to keep memory bounded.
pub const MAX_EXPORT_MESSAGES: usize = 50_000;

fn expected_extension_for_format(fmt_lower: &str) -> Result<&'static str> {
    match fmt_lower {
        "json" => Ok("json"),
        "csv" => Ok("csv"),
        "md" | "markdown" => Ok("md"),
        other => bail!("unsupported export format: {other}"),
    }
}

fn validate_export_destination(dest: &Path, fmt_lower: &str, data_dir: &Path) -> Result<()> {
    if dest.as_os_str().is_empty() {
        bail!("export destination path must not be empty");
    }
    if !dest.is_absolute() {
        bail!("export destination path must be absolute");
    }
    let expected_ext = expected_extension_for_format(fmt_lower)?;
    let actual_ext = dest
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if actual_ext.as_deref() != Some(expected_ext) {
        bail!("export destination extension must be .{expected_ext}");
    }
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| anyhow::anyhow!("export destination has no parent directory"))?;
    if !parent.is_dir() {
        bail!(
            "export destination directory does not exist: {}",
            parent.display()
        );
    }
    let canon_parent = parent
        .canonicalize()
        .with_context(|| format!("failed to resolve parent directory: {}", parent.display()))?;
    if let Ok(canon_data_dir) = data_dir.canonicalize() {
        if canon_parent.starts_with(&canon_data_dir) {
            bail!("export destination must not be inside AloLite data directory");
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(dest) {
        if meta.file_type().is_symlink() {
            bail!("refusing to overwrite symlink: {}", dest.display());
        }
        if meta.is_dir() {
            bail!("export destination is a directory: {}", dest.display());
        }
    }
    Ok(())
}

fn write_file_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| anyhow::anyhow!("export destination has no parent directory"))?;
    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export");
    let tmp_name = format!(".{file_name}.alolite-tmp-{}", std::process::id());
    let tmp_path: PathBuf = parent.join(tmp_name);
    let write_res = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .with_context(|| {
                format!("failed to create temp export file: {}", tmp_path.display())
            })?;
        file.write_all(bytes)
            .with_context(|| format!("failed to write temp export file: {}", tmp_path.display()))?;
        file.sync_all()
            .with_context(|| format!("failed to flush temp export file: {}", tmp_path.display()))?;
        drop(file);
        std::fs::rename(&tmp_path, dest).with_context(|| {
            format!("failed to move export file into place: {}", dest.display())
        })?;
        Ok(())
    })();
    if write_res.is_err() {
        if let Err(err) = std::fs::remove_file(&tmp_path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                return write_res.with_context(|| {
                    format!(
                        "additionally failed to remove temp export file {}: {err}",
                        tmp_path.display()
                    )
                });
            }
        }
    }
    write_res
}

impl CoreEngine {
    /// Computes disk usage breakdown for the active account without blocking the UI thread.
    pub async fn get_storage_usage(&self) -> Result<StorageUsageBreakdown> {
        let (paths, uin, db_path, _epoch) = self.store.snapshot_location();
        if uin.trim().is_empty() || db_path.as_os_str().is_empty() {
            bail!("cannot compute storage usage without an active account session");
        }
        tokio::task::spawn_blocking(move || {
            compute_storage_usage(
                &db_path,
                &paths.media_cas_dir(),
                &paths.rendered_media_cache_dir(),
                &paths.logs_dir(),
            )
        })
        .await
        .context("join get_storage_usage")
    }

    /// Clears media CAS and rendered thumbnail caches without touching SQLite history or credentials.
    /// Returns total reclaimed bytes.
    pub async fn clear_storage_cache(&self) -> Result<u64> {
        let (paths, _uin, _db_path, _epoch) = self.store.snapshot_location();
        tokio::task::spawn_blocking(move || {
            let cas_freed = clear_cache_dir(&paths.media_cas_dir());
            let rendered_freed = clear_cache_dir(&paths.rendered_media_cache_dir());
            cas_freed.saturating_add(rendered_freed)
        })
        .await
        .context("join clear_storage_cache")
    }

    /// Exports messages for a single thread (or the active account when `thread_id` is `None`)
    /// to `dest_path` as `json`, `csv`, or `md`/`markdown`. Returns exported message count.
    pub async fn export_chat_history(
        &self,
        thread_id: Option<&str>,
        format: &str,
        dest_path: &Path,
    ) -> Result<usize> {
        let fmt_lower = format.trim().to_ascii_lowercase();
        expected_extension_for_format(&fmt_lower)?;
        let (paths, uin, _db_path, _epoch) = self.store.snapshot_location();
        if uin.trim().is_empty() {
            bail!("cannot export chat history without an active account session");
        }
        let data_dir = paths.data_dir().to_path_buf();
        let dest = dest_path.to_path_buf();
        validate_export_destination(&dest, &fmt_lower, &data_dir)?;

        let normalized_tid = thread_id.map(str::trim).filter(|s| !s.is_empty());
        let messages: Vec<StoredMessage> = if let Some(tid) = normalized_tid {
            self.store
                .messages_for(tid, MAX_EXPORT_MESSAGES)
                .await
                .context("load thread messages for export")?
        } else {
            let threads = self.store.list_threads(0).await;
            let mut all = Vec::new();
            for t in threads {
                if all.len() >= MAX_EXPORT_MESSAGES {
                    break;
                }
                let remaining = MAX_EXPORT_MESSAGES - all.len();
                let mut batch = self
                    .store
                    .messages_for(&t.id, remaining)
                    .await
                    .with_context(|| format!("load messages for thread {} during export", t.id))?;
                all.append(&mut batch);
            }
            all
        };

        let title = normalized_tid.map_or_else(
            || "Lịch sử trò chuyện AloLite".to_string(),
            |tid| format!("Cuộc trò chuyện {tid}"),
        );
        let count = messages.len();

        tokio::task::spawn_blocking(move || {
            validate_export_destination(&dest, &fmt_lower, &data_dir)?;
            let serialized = match fmt_lower.as_str() {
                "json" => export_messages_json(&messages)?,
                "csv" => export_messages_csv(&messages)?,
                _ => export_messages_markdown(&title, &messages),
            };
            write_file_atomic(&dest, serialized.as_bytes())?;
            Ok::<(), anyhow::Error>(())
        })
        .await
        .context("join export_chat_history write")??;

        Ok(count)
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn validate_export_destination_rejects_bad_paths() {
        let base =
            std::env::temp_dir().join(format!("alolite-export-val-test-{}", std::process::id()));
        let data_dir = base.join("app-data");
        let out_dir = base.join("exports");
        if base.exists() {
            std::fs::remove_dir_all(&base).unwrap();
        }
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();

        assert!(validate_export_destination(Path::new(""), "json", &data_dir).is_err());
        assert!(validate_export_destination(Path::new("rel.json"), "json", &data_dir).is_err());
        assert!(validate_export_destination(&out_dir.join("out.txt"), "json", &data_dir).is_err());
        assert!(validate_export_destination(&out_dir.join("out.csv"), "xml", &data_dir).is_err());
        assert!(
            validate_export_destination(&base.join("missing/out.json"), "json", &data_dir).is_err()
        );
        assert!(
            validate_export_destination(&data_dir.join("out.json"), "json", &data_dir).is_err()
        );

        assert!(validate_export_destination(&out_dir.join("out.json"), "json", &data_dir).is_ok());
        assert!(validate_export_destination(&out_dir.join("out.csv"), "csv", &data_dir).is_ok());
        assert!(
            validate_export_destination(&out_dir.join("out.md"), "markdown", &data_dir).is_ok()
        );

        let dest = out_dir.join("atomic.json");
        write_file_atomic(&dest, b"[]").unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "[]");

        #[cfg(unix)]
        {
            let link = out_dir.join("link.json");
            std::os::unix::fs::symlink(&dest, &link).unwrap();
            assert!(validate_export_destination(&link, "json", &data_dir).is_err());
        }

        std::fs::remove_dir_all(&base).unwrap();
    }
}
