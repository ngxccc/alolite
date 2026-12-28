use std::path::{Path, PathBuf};

use super::media::MAX_ATTACHMENT_DOWNLOAD_BYTES;
use super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::CoreErrorDto;
use alolite_protocol::messaging::links::parse_link_metadata;

impl CoreEngine {
    pub async fn parse_link_preview(&self, url: &str) {
        let s = self.session_snapshot();
        if let Ok(meta) = parse_link_metadata(&s, url).await {
            self.emit(CoreEvent::LinkPreviewReady(meta));
        }
    }

    pub async fn download_file(
        &self,
        url: String,
        file_name: String,
        download_dir: String,
    ) -> std::result::Result<(), CoreErrorDto> {
        let Ok(_permit) = self.media_pipeline.acquire_permit().await else {
            let err = "Tác vụ tải tệp đã bị hủy".to_string();
            self.emit(CoreEvent::FileDownloaded {
                result: Err(err.clone()),
                reason: None,
                params: None,
            });
            return Err(CoreErrorDto::from_error(err));
        };
        let client = alolite_services::media_pipeline::build_ssrf_safe_client(
            Some(std::time::Duration::from_secs(120)),
            5,
        );
        let res = match client {
            Ok(client) => {
                download_attachment_with_original_name(&client, &url, &file_name, &download_dir)
                    .await
            }
            Err(err) => Err(anyhow::anyhow!(
                "failed to initialize download client: {err}"
            )),
        };
        match res {
            Ok(saved) => {
                self.emit(CoreEvent::FileDownloaded {
                    result: Ok(saved),
                    reason: None,
                    params: None,
                });
                Ok(())
            }
            Err(err) => {
                let dto = CoreErrorDto::from_anyhow_ref(&err);
                self.emit(CoreEvent::FileDownloaded {
                    result: Err(dto.message.clone()),
                    reason: dto.reason,
                    params: dto.params.clone(),
                });
                Err(dto)
            }
        }
    }
}

pub(super) fn sanitize_download_filename(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let segment = normalized
        .rsplit('/')
        .find(|part| !part.trim().is_empty())
        .unwrap_or("");
    let cleaned: String = segment
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "download".to_string()
    } else {
        trimmed.to_string()
    }
}

fn create_download_part_file(dir: &Path) -> anyhow::Result<(PathBuf, PathBuf, std::fs::File)> {
    std::fs::create_dir_all(dir).map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Storage,
            alolite_common::error::CoreErrorReason::FileDownloadWriteError,
            format!("failed creating download directory: {e}"),
        )
    })?;
    let canon_dir = std::fs::canonicalize(dir).map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Storage,
            alolite_common::error::CoreErrorReason::FileDownloadWriteError,
            format!("failed resolving download directory: {e}"),
        )
    })?;
    for _ in 0..16 {
        let mut rand_bytes = [0u8; 8];
        getrandom::fill(&mut rand_bytes).map_err(|e| {
            alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("failed generating temp download filename: {e}"),
            )
        })?;
        let part_path = canon_dir.join(format!(
            ".alolite_dl_{}.part",
            alolite_common::hex_lower(&rand_bytes)
        ));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&part_path) {
            Ok(file) => return Ok((canon_dir, part_path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(alolite_common::error::TypedCoreError::with_reason(
                    alolite_common::error::CoreErrorCode::Storage,
                    alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                    format!("failed creating temporary download file: {e}"),
                )
                .into());
            }
        }
    }
    Err(alolite_common::error::TypedCoreError::with_reason(
        alolite_common::error::CoreErrorCode::Storage,
        alolite_common::error::CoreErrorReason::FileDownloadWriteError,
        "failed allocating unique temporary download file",
    )
    .into())
}

async fn download_attachment_with_original_name(
    client: &reqwest::Client,
    url: &str,
    file_name: &str,
    download_dir: &str,
) -> anyhow::Result<(String, String)> {
    alolite_services::media_pipeline::validate_media_url(url).map_err(|_err| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::InvalidInput,
            alolite_common::error::CoreErrorReason::FileDownloadNetworkError,
            "blocked attachment download URL",
        )
    })?;
    let mut resp = client.get(url).send().await.map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Network,
            alolite_common::error::CoreErrorReason::FileDownloadNetworkError,
            format!("network error downloading attachment: {}", e.without_url()),
        )
    })?;
    if !resp.status().is_success() {
        return Err(alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Network,
            alolite_common::error::CoreErrorReason::FileDownloadHttpError,
            format!("file download failed with HTTP {}", resp.status()),
        )
        .with_param("status", resp.status().as_u16())
        .into());
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_ATTACHMENT_DOWNLOAD_BYTES)
    {
        return Err(alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::InvalidInput,
            alolite_common::error::CoreErrorReason::FileDownloadReadError,
            "attachment exceeds maximum allowed download size",
        )
        .into());
    }

    let mut resolved_name = file_name.to_string();
    if let Some(cd) = resp.headers().get(reqwest::header::CONTENT_DISPOSITION) {
        if let Ok(cd_str) = cd.to_str() {
            for part in cd_str.split(';') {
                let part = part.trim();
                if let Some(val) = part
                    .strip_prefix("filename*=")
                    .or_else(|| part.strip_prefix("filename="))
                {
                    let clean = val
                        .trim_matches('"')
                        .trim_matches('\'')
                        .split("''")
                        .last()
                        .unwrap_or(val)
                        .trim();
                    if !clean.is_empty() {
                        resolved_name = clean.to_string();
                        break;
                    }
                }
            }
        }
    }

    let dir = PathBuf::from(download_dir);
    let safe_name = sanitize_download_filename(&resolved_name);
    let (canon_dir, part_path, part_file) =
        tokio::task::spawn_blocking(move || create_download_part_file(&dir))
            .await
            .map_err(|e| {
                alolite_common::error::TypedCoreError::with_reason(
                    alolite_common::error::CoreErrorCode::Storage,
                    alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                    format!("file prepare task failed: {e}"),
                )
            })??;

    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(4);
    let writer_task = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write;
        let mut writer = std::io::BufWriter::new(part_file);
        while let Some(chunk) = rx.blocking_recv() {
            writer.write_all(&chunk)?;
        }
        writer.flush()?;
        writer.get_ref().sync_all()?;
        Ok(())
    });

    let mut total_bytes: u64 = 0;
    let mut stream_err: Option<anyhow::Error> = None;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                if total_bytes > MAX_ATTACHMENT_DOWNLOAD_BYTES {
                    stream_err = Some(
                        alolite_common::error::TypedCoreError::with_reason(
                            alolite_common::error::CoreErrorCode::InvalidInput,
                            alolite_common::error::CoreErrorReason::FileDownloadReadError,
                            "attachment exceeds maximum allowed download size",
                        )
                        .into(),
                    );
                    break;
                }
                if tx.send(chunk.to_vec()).await.is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                stream_err = Some(
                    alolite_common::error::TypedCoreError::with_reason(
                        alolite_common::error::CoreErrorCode::Network,
                        alolite_common::error::CoreErrorReason::FileDownloadReadError,
                        format!("failed reading attachment bytes: {}", e.without_url()),
                    )
                    .into(),
                );
                break;
            }
        }
    }
    drop(tx);

    let write_res = writer_task.await;
    if let Some(err) = stream_err {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort temp file cleanup on download stream error"
        )]
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&part_path)).await;
        return Err(err);
    }
    match write_res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on download write error"
            )]
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&part_path)).await;
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("failed writing downloaded file: {e}"),
            )
            .into());
        }
        Err(e) => {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on download writer join error"
            )]
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&part_path)).await;
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("file write task failed: {e}"),
            )
            .into());
        }
    }

    tokio::task::spawn_blocking(move || {
        let mut dest_path = canon_dir.join(&safe_name);
        let mut counter = 1u64;
        let file_stem = Path::new(&safe_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("file");
        let extension = Path::new(&safe_name).extension().and_then(|e| e.to_str());

        while dest_path.exists() {
            let next_name = match extension {
                Some(ext) => format!("{file_stem}_{counter}.{ext}"),
                None => format!("{file_stem}_{counter}"),
            };
            dest_path = canon_dir.join(next_name);
            counter = counter.saturating_add(1);
        }

        if dest_path.parent() != Some(canon_dir.as_path()) || !dest_path.starts_with(&canon_dir) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on blocked destination"
            )]
            let _ = std::fs::remove_file(&part_path);
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::InvalidInput,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                "blocked path traversal in download destination",
            )
            .into());
        }

        let final_name = dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&safe_name)
            .to_string();

        if let Err(e) = std::fs::rename(&part_path, &dest_path) {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort temp file cleanup on rename error"
            )]
            let _ = std::fs::remove_file(&part_path);
            return Err(alolite_common::error::TypedCoreError::with_reason(
                alolite_common::error::CoreErrorCode::Storage,
                alolite_common::error::CoreErrorReason::FileDownloadWriteError,
                format!("failed finalizing downloaded file: {e}"),
            )
            .into());
        }
        Ok((final_name, dest_path.display().to_string()))
    })
    .await
    .map_err(|e| {
        alolite_common::error::TypedCoreError::with_reason(
            alolite_common::error::CoreErrorCode::Storage,
            alolite_common::error::CoreErrorReason::FileDownloadWriteError,
            format!("file save task failed: {e}"),
        )
    })?
}
