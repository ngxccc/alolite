use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::super::CoreEngine;
use crate::core::events::CoreEvent;
use crate::core::ipc::{DevCryptoInfo, DevDiagnosticsSnapshot, ImportSummaryDto};
use alolite_common::clock::unix_now;
use alolite_common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use alolite_storage::MessageStore;

impl CoreEngine {
    pub async fn export_diagnostic_report(&self) -> std::result::Result<String, String> {
        alolite_common::logger::flush_log_file();
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || build_diagnostic_report(&paths))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn open_diagnostics_dir(
        &self,
    ) -> std::result::Result<(), crate::core::ipc::CoreErrorDto> {
        self.open_path_in_os(self.paths.diagnostics_dir()).await
    }

    pub async fn open_logs_dir(&self) -> std::result::Result<(), crate::core::ipc::CoreErrorDto> {
        let dir = self.paths.logs_dir();
        let dir_to_create = dir.clone();
        tokio::task::spawn_blocking(move || std::fs::create_dir_all(&dir_to_create))
            .await
            .map_err(|e| crate::core::ipc::CoreErrorDto::internal(e.to_string()))?
            .map_err(|e| crate::core::ipc::CoreErrorDto::internal(e.to_string()))?;
        self.open_path_in_os(dir).await
    }

    pub async fn preview_log_cleanup(
        &self,
        req: alolite_common::logger::LogCleanupRequest,
    ) -> std::result::Result<alolite_common::logger::LogCleanupSummary, String> {
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || {
            alolite_common::logger::preview_log_cleanup(&paths, &req)
        })
        .await
        .map_err(|e| e.to_string())
    }

    pub async fn clear_logs(
        &self,
        req: alolite_common::logger::LogCleanupRequest,
    ) -> std::result::Result<alolite_common::logger::LogCleanupSummary, String> {
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || {
            alolite_common::logger::execute_log_cleanup(&paths, &req)
        })
        .await
        .map_err(|e| e.to_string())
    }

    pub async fn import_zl_zip_backup(
        &self,
        archive_path: PathBuf,
    ) -> std::result::Result<
        super::super::zl_zip_importer::ZlZipImportReport,
        crate::core::ipc::CoreErrorDto,
    > {
        if !archive_path.is_file() {
            return Err(crate::core::ipc::CoreErrorDto::from_anyhow(
                TypedCoreError::with_reason(
                    CoreErrorCode::NotFound,
                    CoreErrorReason::BackupArchiveNotFound,
                    format!("backup archive not found: {}", archive_path.display()),
                )
                .with_param("path", archive_path.display())
                .into(),
            ));
        }
        let (uid, dkey) = {
            let s = self.lock_session();
            let uid = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
            let dkey = s.backup_dkey().unwrap_or_default().to_string();
            (uid, dkey)
        };
        if uid.is_empty() || dkey.is_empty() {
            return Err(not_logged_in_dto());
        }
        let opts = super::super::zl_zip_importer::ZlZipImportOptions {
            uid,
            dkey,
            media_cas_dir: self.paths.media_cas_dir(),
            allowed_group_ids: None,
            version_override: None,
        };
        let report = self
            .store
            .import_zl_zip_backup(archive_path, opts)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)?;

        let threads = self.list_threads(MessageStore::PRELOAD_MSGS).await;
        self.emit(CoreEvent::ThreadsUpdated(threads));
        if report.media_restored > 0 {
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đã nhập {} tin nhắn từ {} hội thoại và khôi phục {} tệp media!",
                report.messages_imported, report.threads_imported, report.media_restored
            )));
        } else {
            self.emit(CoreEvent::StatusUpdate(format!(
                "Đã nhập thành công {} tin nhắn từ {} hội thoại!",
                report.messages_imported, report.threads_imported
            )));
        }
        Ok(report)
    }

    pub async fn import_history_from_path(
        &self,
        src_path: PathBuf,
    ) -> std::result::Result<ImportSummaryDto, crate::core::ipc::CoreErrorDto> {
        if !src_path.exists() {
            return Err(crate::core::ipc::CoreErrorDto::from_anyhow(
                TypedCoreError::with_reason(
                    CoreErrorCode::NotFound,
                    CoreErrorReason::ImportPathNotFound,
                    format!("import path not found: {}", src_path.display()),
                )
                .with_param("path", src_path.display())
                .into(),
            ));
        }
        let src_display = src_path.display().to_string();
        if is_zl_zip_backup_file(&src_path) {
            let report = self.import_zl_zip_backup(src_path).await?;
            return Ok(ImportSummaryDto {
                threads_imported: report.threads_imported,
                messages_imported: report.messages_imported,
                source_path: src_display,
            });
        }
        let report = self
            .store
            .import_history_from_path(src_path)
            .await
            .map_err(crate::core::ipc::CoreErrorDto::from_anyhow)?;

        let threads = self.list_threads(MessageStore::PRELOAD_MSGS).await;
        self.emit(CoreEvent::ThreadsUpdated(threads));
        let dto = ImportSummaryDto {
            threads_imported: report.threads_imported,
            messages_imported: report.messages_imported,
            source_path: src_display,
        };
        self.emit(CoreEvent::StatusUpdate(format!(
            "Đã nhập thành công {} tin nhắn từ {} hội thoại!",
            dto.messages_imported, dto.threads_imported
        )));
        Ok(dto)
    }

    pub async fn auto_detect_and_import_history(
        &self,
    ) -> std::result::Result<ImportSummaryDto, crate::core::ipc::CoreErrorDto> {
        for cand in zalo_history_candidates() {
            if cand.exists() {
                return self.import_history_from_path(cand).await;
            }
        }
        Err(crate::core::ipc::CoreErrorDto::from_anyhow(
            TypedCoreError::with_reason(
                CoreErrorCode::NotFound,
                CoreErrorReason::DefaultZaloDirNotFound,
                "default Zalo directory not found",
            )
            .into(),
        ))
    }

    pub fn dev_diagnostics(&self) -> DevDiagnosticsSnapshot {
        DevDiagnosticsSnapshot {
            dev_mode: alolite_common::logger::is_dev_mode(),
            logs: alolite_common::logger::get_entries(),
            findings: alolite_common::logger::scan_logs(),
            crypto: DevCryptoInfo {
                zpw_ver: alolite_protocol::session::ZPW_VER,
                zpw_type: alolite_protocol::session::ZPW_TYPE,
                cipher_algo: "AES-128-CBC / AES-256-CBC (PKCS7, Zero IV)",
                sign_key_formula: "md5('zsecure' + tag + sorted_values)",
                param_cipher_key_len: alolite_protocol::param_cipher::PARAM_CIPHER_KEY.len(),
            },
        }
    }
}

pub(super) fn not_logged_in_dto() -> crate::core::ipc::CoreErrorDto {
    crate::core::ipc::CoreErrorDto::from_anyhow(
        TypedCoreError::with_reason(
            CoreErrorCode::NotLoggedIn,
            CoreErrorReason::NotLoggedIn,
            "not logged in",
        )
        .into(),
    )
}

fn is_zl_zip_backup_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    lower.ends_with(".zl.zip") || lower.ends_with(".zip")
}

fn read_scrubbed_tail(path: &Path, max_bytes: usize) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let truncated = len > max_bytes as u64;
    if truncated {
        let offset = len.saturating_sub(max_bytes as u64);
        file.seek(SeekFrom::Start(offset)).ok()?;
    }
    let mut buf = Vec::with_capacity(max_bytes.min(len as usize));
    file.read_to_end(&mut buf).ok()?;
    let raw = String::from_utf8_lossy(&buf);
    let trimmed = if truncated {
        raw.split_once('\n').map_or(raw.as_ref(), |(_, rest)| rest)
    } else {
        raw.as_ref()
    };
    let scrubbed = alolite_common::logger::scrub_sensitive_log_text(trimmed);
    if scrubbed.trim().is_empty() {
        None
    } else {
        Some(scrubbed.into_owned())
    }
}

fn build_diagnostic_report(
    paths: &alolite_common::data_dir::AppPaths,
) -> std::result::Result<String, String> {
    let ts = unix_now();
    let instant = jiff::Timestamp::from_millisecond(ts.saturating_mul(1000)).unwrap_or_default();
    let dt = instant.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let utc_str = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
    );

    let mut report = String::new();
    report.push_str("=== AloLite Diagnostic Report ===\n");
    report.push_str(&format!("version: {}\n", env!("CARGO_PKG_VERSION")));
    report.push_str(&format!(
        "platform: {}/{}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    report.push_str(&format!("generated_utc: {utc_str}\n"));
    report.push_str(&format!(
        "dev_mode: {}\n",
        alolite_common::logger::is_dev_mode()
    ));
    report.push_str(&format!(
        "dropped_log_lines: {}\n\n",
        alolite_common::logger::dropped_log_lines()
    ));

    let mut candidates: Vec<(PathBuf, usize)> = Vec::new();
    let collect_newest =
        |out: &mut Vec<(PathBuf, usize)>, dir: PathBuf, limit: usize, max_bytes: usize| {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            let mut items: Vec<(PathBuf, std::time::SystemTime)> = entries
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if !e.file_type().ok()?.is_file() {
                        return None;
                    }
                    let mtime = e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    Some((p, mtime))
                })
                .collect();
            items.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.0.file_name().cmp(&a.0.file_name()))
            });
            for (p, _) in items.into_iter().take(limit).rev() {
                out.push((p, max_bytes));
            }
        };
    collect_newest(&mut candidates, paths.crash_logs_dir(), 2, 128 * 1024);
    if paths.legacy_crash_log_file().is_file() {
        candidates.push((paths.legacy_crash_log_file(), 128 * 1024));
    }
    collect_newest(&mut candidates, paths.app_logs_dir(), 2, 512 * 1024);
    let log_file = paths.app_log_file();
    let rotated_log = alolite_common::data_dir::AppPaths::rotated_log_file(&log_file);
    for (p, limit) in [
        (rotated_log, 256 * 1024),
        (log_file, 512 * 1024),
        (paths.legacy_app_log_files()[1].clone(), 256 * 1024),
        (paths.legacy_app_log_files()[0].clone(), 512 * 1024),
    ] {
        if p.is_file() {
            candidates.push((p, limit));
        }
    }

    let mut seen_canonical: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut sections = 0usize;
    for (path, max_bytes) in candidates {
        let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen_canonical.insert(key) {
            continue;
        }
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("diagnostic.log");
        if let Some(body) = read_scrubbed_tail(&path, max_bytes) {
            sections += 1;
            report.push_str(&format!("--- {label} ---\n"));
            report.push_str(&body);
            if !body.ends_with('\n') {
                report.push('\n');
            }
            report.push('\n');
        }
    }
    if sections == 0 {
        report.push_str("(Chưa có nhật ký lỗi hoặc sự cố nào được ghi nhận)\n");
    }

    let dest = paths
        .diagnostics_dir()
        .join(format!("alolite-diagnostics-{ts}.log"));
    alolite_common::data_dir::ensure_parent_dir(&dest).map_err(|e| e.to_string())?;
    alolite_common::data_dir::write_private_atomic(&dest, report.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(dest.display().to_string())
}

fn zalo_history_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut out = Vec::new();
        if let Some(app_data) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(app_data);
            out.push(p.join("ZaloData"));
            out.push(p.join("Zalo"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            out.push(PathBuf::from(local).join("ZaloPC"));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            let p = PathBuf::from(profile);
            out.push(p.join(alolite_common::data_dir::LEGACY_HISTORY_DB_FILENAME));
            out.push(p.join(alolite_common::data_dir::THREADS_CACHE_FILENAME));
        }
        out
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let home_p = PathBuf::from(home);
        vec![
            home_p.join(".local/share/zalo"),
            home_p.join(".local/share/Zalo"),
            home_p.join(".config/zalo"),
            home_p.join(".config/Zalo"),
            home_p.join(".var/app/com.vng.zalo/data/zalo"),
            home_p.join(".var/app/com.vng.zalo/config/zalo"),
            home_p
                .join(".wine/drive_c/users")
                .join(std::env::var("USER").unwrap_or_default())
                .join("AppData/Roaming/Zalo"),
            home_p.join(alolite_common::data_dir::LEGACY_HISTORY_DB_FILENAME),
            home_p.join(alolite_common::data_dir::THREADS_CACHE_FILENAME),
        ]
    }
}
