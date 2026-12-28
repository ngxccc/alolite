//! Storage usage inspection, safe cache clearing, and chat history export (Refs #334).

use std::path::Path;

use anyhow::{bail, Context, Result};

use super::CoreEngine;
use alolite_storage::export::{
    export_messages_csv, export_messages_json, export_messages_markdown,
};
use alolite_storage::usage::{clear_cache_dir, compute_storage_usage, StorageUsageBreakdown};
use alolite_storage::StoredMessage;

/// Upper bound of messages exported per call to keep memory bounded.
pub const MAX_EXPORT_MESSAGES: usize = 50_000;

impl CoreEngine {
    /// Computes disk usage breakdown for the active account without blocking the UI thread.
    pub async fn get_storage_usage(&self) -> Result<StorageUsageBreakdown> {
        let (paths, _uin, db_path, _epoch) = self.store.snapshot_location();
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
        if dest_path.as_os_str().is_empty() {
            bail!("export destination path must not be empty");
        }
        let fmt_lower = format.trim().to_ascii_lowercase();
        if !matches!(fmt_lower.as_str(), "json" | "csv" | "md" | "markdown") {
            bail!("unsupported export format: {format}");
        }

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
                    .unwrap_or_default();
                all.append(&mut batch);
            }
            all
        };

        let title = normalized_tid.map_or_else(
            || "Lịch sử trò chuyện AloLite".to_string(),
            |tid| format!("Cuộc trò chuyện {tid}"),
        );
        let serialized = match fmt_lower.as_str() {
            "json" => export_messages_json(&messages)?,
            "csv" => export_messages_csv(&messages)?,
            _ => export_messages_markdown(&title, &messages),
        };
        let count = messages.len();
        let dest = dest_path.to_path_buf();

        tokio::task::spawn_blocking(move || {
            if let Some(parent) = dest.parent() {
                if !parent.as_os_str().is_empty() && !parent.exists() {
                    bail!(
                        "export destination directory does not exist: {}",
                        parent.display()
                    );
                }
            }
            std::fs::write(&dest, serialized.as_bytes())
                .with_context(|| format!("failed to write export file: {}", dest.display()))?;
            Ok::<(), anyhow::Error>(())
        })
        .await
        .context("join export_chat_history write")??;

        Ok(count)
    }
}
