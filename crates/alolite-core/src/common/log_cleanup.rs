use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{bail, Context, Result};

use crate::common::data_dir::AppPaths;
use crate::common::logger;

pub const DEFAULT_LOG_RETENTION_MAX_SESSIONS: usize = 20;
pub const DEFAULT_LOG_RETENTION_MAX_AGE_SECS: u64 = 7 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum LogCategory {
    App,
    Call,
    Crash,
    Diagnostics,
    Dump,
}

impl LogCategory {
    #[must_use]
    pub const fn default_cleanup() -> [Self; 3] {
        [Self::App, Self::Call, Self::Crash]
    }

    #[must_use]
    pub const fn all() -> [Self; 5] {
        [
            Self::App,
            Self::Call,
            Self::Crash,
            Self::Diagnostics,
            Self::Dump,
        ]
    }

    pub fn parse_one(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "app" | "desktop" | "mcp" => Ok(Self::App),
            "call" | "call-debug" | "call_debug" => Ok(Self::Call),
            "crash" | "panic" => Ok(Self::Crash),
            "diagnostics" | "diagnostic" | "diag" => Ok(Self::Diagnostics),
            AppPaths::DUMP_DIR_NAME | "http" | "http-dump" => Ok(Self::Dump),
            other => bail!(
                "Loại log không hợp lệ '{other}'. Hỗ trợ: app, call, crash, diagnostics, dump, all"
            ),
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct LogCleanupRequest {
    /// Categories to clean. Empty defaults to `[App, Call, Crash]`.
    pub categories: Vec<LogCategory>,
    /// Delete files modified strictly older than `now - older_than_secs`.
    pub older_than_secs: Option<u64>,
    /// Delete files modified strictly before this Unix timestamp (seconds).
    pub before_unix_secs: Option<i64>,
    /// When true and active session logs match the filter, rotate handles cleanly before deleting
    /// and clear in-memory DevTools HTTP entries.
    pub clear_active_session: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct LogCleanupSummary {
    pub matched_files: u32,
    pub deleted_files: u32,
    pub skipped_files: u32,
    pub freed_bytes: u64,
    pub rotated_active_session: bool,
    pub cleared_memory_entries: bool,
}

pub fn parse_duration_spec(raw: &str) -> Result<u64> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.len() < 2 {
        bail!("Thời lượng không hợp lệ '{raw}'. Ví dụ hợp lệ: 30m, 6h, 1d, 7d");
    }
    let (num_str, unit) = trimmed.split_at(trimmed.len() - 1);
    let value: u64 = num_str
        .parse()
        .with_context(|| format!("Số thời lượng không hợp lệ trong '{raw}'"))?;
    if value == 0 {
        bail!("Thời lượng phải lớn hơn 0 (nhận '{raw}')");
    }
    let multiplier = match unit {
        "s" => 1u64,
        "m" => 60u64,
        "h" => 3600u64,
        "d" => 86_400u64,
        "w" => 7 * 86_400u64,
        _ => bail!("Đơn vị thời lượng không hợp lệ trong '{raw}'. Hỗ trợ: s, m, h, d, w"),
    };
    value
        .checked_mul(multiplier)
        .context("Giá trị thời lượng quá lớn")
}

pub fn parse_before_timestamp(raw: &str) -> Result<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Mốc thời gian --before không được để trống");
    }
    if let Ok(ts) = trimmed.parse::<jiff::Timestamp>() {
        return Ok(ts.as_second());
    }
    if let Ok(dt) = trimmed.parse::<jiff::civil::DateTime>() {
        let zoned = dt
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .with_context(|| {
                format!("Không chuyển đổi được mốc thời gian '{raw}' sang múi giờ máy")
            })?;
        return Ok(zoned.timestamp().as_second());
    }
    if let Ok(date) = trimmed.parse::<jiff::civil::Date>() {
        let zoned = date
            .at(0, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .with_context(|| format!("Không chuyển đổi được ngày '{raw}' sang múi giờ máy"))?;
        return Ok(zoned.timestamp().as_second());
    }
    bail!(
        "Định dạng --before không hợp lệ '{raw}'. Dùng YYYY-MM-DD hoặc ISO 8601 (vd: 2026-12-09T12:00:00+07:00)"
    )
}

pub fn parse_log_categories(raw: &str) -> Result<Vec<LogCategory>> {
    let mut out = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if part.eq_ignore_ascii_case("all") {
            return Ok(LogCategory::all().to_vec());
        }
        let cat = LogCategory::parse_one(part)?;
        if !out.contains(&cat) {
            out.push(cat);
        }
    }
    if out.is_empty() {
        bail!(
            "--log-types yêu cầu ít nhất một loại log (app, call, crash, diagnostics, dump, all)"
        );
    }
    Ok(out)
}

pub fn parse_clear_logs_cli_args(args: &[String]) -> Result<Option<LogCleanupRequest>> {
    if !args.iter().any(|a| a == "--clear-logs") {
        return Ok(None);
    }

    let mut categories: Option<Vec<LogCategory>> = None;
    let mut all_flag = false;
    let mut older_than_secs: Option<u64> = None;
    let mut before_unix_secs: Option<i64> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--all" {
            all_flag = true;
            i += 1;
            continue;
        }
        if arg == "--older-than" {
            let next = args
                .get(i + 1)
                .filter(|v| !v.is_empty() && !v.starts_with('-'))
                .context("--older-than yêu cầu giá trị thời lượng (vd: 1h, 7d)")?;
            older_than_secs = Some(parse_duration_spec(next)?);
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--older-than=") {
            older_than_secs = Some(parse_duration_spec(val)?);
            i += 1;
            continue;
        }
        if arg == "--before" {
            let next = args
                .get(i + 1)
                .filter(|v| !v.is_empty() && !v.starts_with('-'))
                .context("--before yêu cầu mốc thời gian (vd: 2026-12-01)")?;
            before_unix_secs = Some(parse_before_timestamp(next)?);
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--before=") {
            before_unix_secs = Some(parse_before_timestamp(val)?);
            i += 1;
            continue;
        }
        if arg == "--log-types" {
            let next = args
                .get(i + 1)
                .filter(|v| !v.is_empty() && !v.starts_with('-'))
                .context(
                    "--log-types yêu cầu danh sách loại log (app,call,crash,diagnostics,dump|all)",
                )?;
            categories = Some(parse_log_categories(next)?);
            i += 2;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--log-types=") {
            categories = Some(parse_log_categories(val)?);
            i += 1;
            continue;
        }
        i += 1;
    }

    if older_than_secs.is_some() && before_unix_secs.is_some() {
        bail!("Không thể dùng đồng thời --older-than và --before");
    }

    let resolved_categories = if all_flag {
        LogCategory::all().to_vec()
    } else {
        categories.unwrap_or_else(|| LogCategory::default_cleanup().to_vec())
    };

    Ok(Some(LogCleanupRequest {
        categories: resolved_categories,
        older_than_secs,
        before_unix_secs,
        clear_active_session: false,
    }))
}

fn effective_categories(req: &LogCleanupRequest) -> Vec<LogCategory> {
    if req.categories.is_empty() {
        LogCategory::default_cleanup().to_vec()
    } else {
        let mut out = Vec::new();
        for &c in &req.categories {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }
}

fn compute_cutoff_secs(req: &LogCleanupRequest, now_secs: i64) -> Option<i64> {
    if let Some(older) = req.older_than_secs {
        Some(now_secs.saturating_sub(older.min(i64::MAX as u64) as i64))
    } else {
        req.before_unix_secs
    }
}

fn file_mtime_secs(path: &Path) -> Option<i64> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let dur = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(dur.as_secs() as i64)
}

fn prune_empty_subdirs(dir: &Path, remove_self: bool) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            prune_empty_subdirs(&path, true);
        }
    }
    if remove_self && std::fs::remove_dir(dir).is_err() {}
}

fn collect_files_in_dir(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file() {
            out.push(path);
        } else if recursive && ft.is_dir() {
            collect_files_in_dir(&path, true, out);
        }
    }
}

fn collect_category_files(paths: &AppPaths, categories: &[LogCategory]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for &cat in categories {
        match cat {
            LogCategory::App => {
                collect_files_in_dir(&paths.app_logs_dir(), false, &mut files);
                for legacy in paths.legacy_app_log_files() {
                    if legacy.is_file() {
                        files.push(legacy);
                    }
                }
            }
            LogCategory::Call => {
                collect_files_in_dir(&paths.call_logs_dir(), false, &mut files);
                let legacy = paths.legacy_call_debug_log_file();
                if legacy.is_file() {
                    files.push(legacy);
                }
            }
            LogCategory::Crash => {
                collect_files_in_dir(&paths.crash_logs_dir(), false, &mut files);
                let legacy = paths.legacy_crash_log_file();
                if legacy.is_file() {
                    files.push(legacy);
                }
            }
            LogCategory::Diagnostics => {
                collect_files_in_dir(&paths.diagnostics_dir(), false, &mut files);
                collect_files_in_dir(&paths.legacy_diagnostics_dir(), false, &mut files);
            }
            LogCategory::Dump => {
                collect_files_in_dir(&paths.dump_dir(), true, &mut files);
                collect_files_in_dir(&paths.legacy_dump_dir(), true, &mut files);
            }
        }
    }

    let mut seen = HashSet::new();
    files.retain(|p| seen.insert(p.clone()));
    files
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn matches_cutoff(path: &Path, cutoff_secs: Option<i64>) -> bool {
    let Some(cutoff) = cutoff_secs else {
        return true;
    };
    file_mtime_secs(path).is_some_and(|mtime| mtime < cutoff)
}

pub fn preview_log_cleanup(paths: &AppPaths, req: &LogCleanupRequest) -> LogCleanupSummary {
    preview_log_cleanup_at(paths, req, crate::common::clock::unix_now())
}

pub fn preview_log_cleanup_at(
    paths: &AppPaths,
    req: &LogCleanupRequest,
    now_secs: i64,
) -> LogCleanupSummary {
    let categories = effective_categories(req);
    let cutoff = compute_cutoff_secs(req, now_secs);
    let active_app = logger::active_app_log_path();
    let active_call = logger::active_call_log_path();

    let mut summary = LogCleanupSummary::default();
    for path in collect_category_files(paths, &categories) {
        if !matches_cutoff(&path, cutoff) {
            continue;
        }
        let is_active = active_app
            .as_deref()
            .is_some_and(|active| same_path(&path, active))
            || active_call
                .as_deref()
                .is_some_and(|active| same_path(&path, active));
        if is_active && !req.clear_active_session {
            continue;
        }
        summary.matched_files = summary.matched_files.saturating_add(1);
        if let Ok(meta) = std::fs::metadata(&path) {
            summary.freed_bytes = summary.freed_bytes.saturating_add(meta.len());
        }
    }
    summary
}

pub fn execute_log_cleanup(paths: &AppPaths, req: &LogCleanupRequest) -> LogCleanupSummary {
    execute_log_cleanup_at(paths, req, crate::common::clock::unix_now())
}

pub fn execute_log_cleanup_at(
    paths: &AppPaths,
    req: &LogCleanupRequest,
    now_secs: i64,
) -> LogCleanupSummary {
    let categories = effective_categories(req);
    let cutoff = compute_cutoff_secs(req, now_secs);
    let mut summary = LogCleanupSummary::default();
    let mut protected_active: Vec<PathBuf> = Vec::new();

    if req.clear_active_session {
        if categories.contains(&LogCategory::App) {
            if let Some(active_app) = logger::active_app_log_path() {
                if matches_cutoff(&active_app, cutoff) {
                    if let Some(new_active) = logger::rotate_active_app_log_for_clear(paths) {
                        summary.rotated_active_session = true;
                        protected_active.push(new_active);
                    }
                } else {
                    protected_active.push(active_app);
                }
            }
            if cutoff.is_none() {
                logger::clear_entries();
                summary.cleared_memory_entries = true;
            }
        }
        if categories.contains(&LogCategory::Call) {
            if let Some(active_call) = logger::active_call_log_path() {
                if matches_cutoff(&active_call, cutoff) {
                    if let Some(new_active) = logger::rotate_active_call_log_for_clear(paths) {
                        summary.rotated_active_session = true;
                        protected_active.push(new_active);
                    }
                } else {
                    protected_active.push(active_call);
                }
            }
        }
    } else {
        if let Some(active_app) = logger::active_app_log_path() {
            protected_active.push(active_app);
        }
        if let Some(active_call) = logger::active_call_log_path() {
            protected_active.push(active_call);
        }
    }

    for path in collect_category_files(paths, &categories) {
        if protected_active
            .iter()
            .any(|active| same_path(&path, active))
        {
            continue;
        }
        if !matches_cutoff(&path, cutoff) {
            continue;
        }
        summary.matched_files = summary.matched_files.saturating_add(1);
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        match std::fs::remove_file(&path) {
            Ok(()) => {
                summary.deleted_files = summary.deleted_files.saturating_add(1);
                summary.freed_bytes = summary.freed_bytes.saturating_add(size);
            }
            Err(_) => {
                summary.skipped_files = summary.skipped_files.saturating_add(1);
            }
        }
    }

    if categories.contains(&LogCategory::Dump) {
        prune_empty_subdirs(&paths.dump_dir(), false);
        prune_empty_subdirs(&paths.legacy_dump_dir(), false);
    }

    // Remove dangling `logs/latest.log` if all app logs were removed and no active app sink exists.
    if categories.contains(&LogCategory::App) && protected_active.is_empty() {
        let mut remaining = Vec::new();
        collect_files_in_dir(&paths.app_logs_dir(), false, &mut remaining);
        if remaining.is_empty() {
            let latest = paths.latest_app_log_file();
            if latest.symlink_metadata().is_ok() && std::fs::remove_file(&latest).is_err() {}
        }
    }

    summary
}

pub fn prune_old_session_logs(
    paths: &AppPaths,
    max_sessions: usize,
    max_age_secs: u64,
    active_paths: &[PathBuf],
) -> LogCleanupSummary {
    prune_old_session_logs_at(
        paths,
        max_sessions,
        max_age_secs,
        active_paths,
        crate::common::clock::unix_now(),
    )
}

pub fn prune_old_session_logs_at(
    paths: &AppPaths,
    max_sessions: usize,
    max_age_secs: u64,
    active_paths: &[PathBuf],
    now_secs: i64,
) -> LogCleanupSummary {
    let mut summary = LogCleanupSummary::default();
    let age_cutoff = if max_age_secs > 0 {
        Some(now_secs.saturating_sub(max_age_secs.min(i64::MAX as u64) as i64))
    } else {
        None
    };

    for dir in [
        paths.app_logs_dir(),
        paths.call_logs_dir(),
        paths.crash_logs_dir(),
    ] {
        let mut entries: Vec<(PathBuf, i64, u64)> = Vec::new();
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in read_dir.flatten() {
            let path = item.path();
            if !item.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            let mtime = file_mtime_secs(&path).unwrap_or(now_secs);
            let size = item.metadata().map(|m| m.len()).unwrap_or(0);
            entries.push((path, mtime, size));
        }

        // Newest first (tie-break by filename descending because filenames carry YYYYMMDD-HHMMSS).
        entries.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| b.0.file_name().cmp(&a.0.file_name()))
        });

        for (idx, (path, mtime, size)) in entries.into_iter().enumerate() {
            if active_paths.iter().any(|active| same_path(&path, active)) {
                continue;
            }
            let exceeds_count = max_sessions > 0 && idx >= max_sessions;
            let exceeds_age = age_cutoff.is_some_and(|cutoff| mtime < cutoff);
            if !exceeds_count && !exceeds_age {
                continue;
            }
            summary.matched_files = summary.matched_files.saturating_add(1);
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    summary.deleted_files = summary.deleted_files.saturating_add(1);
                    summary.freed_bytes = summary.freed_bytes.saturating_add(size);
                }
                Err(_) => {
                    summary.skipped_files = summary.skipped_files.saturating_add(1);
                }
            }
        }
    }

    summary
}

#[must_use]
pub fn format_bytes_human(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[must_use]
pub fn format_clear_logs_cli_summary(summary: &LogCleanupSummary) -> String {
    if summary.matched_files == 0 {
        return "Không có tệp log nào khớp bộ lọc cần xóa.".to_string();
    }
    let mut line = format!(
        "Đã xóa {}/{} tệp log (giải phóng {}).",
        summary.deleted_files,
        summary.matched_files,
        format_bytes_human(summary.freed_bytes)
    );
    if summary.skipped_files > 0 {
        line.push_str(&format!(
            " Đã bỏ qua {} tệp đang được tiến trình khác mở.",
            summary.skipped_files
        ));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_duration_spec() {
        assert_eq!(parse_duration_spec("30s").unwrap(), 30);
        assert_eq!(parse_duration_spec("15m").unwrap(), 900);
        assert_eq!(parse_duration_spec("6h").unwrap(), 21_600);
        assert_eq!(parse_duration_spec("7d").unwrap(), 604_800);
        assert_eq!(parse_duration_spec("2w").unwrap(), 1_209_600);
        assert!(parse_duration_spec("0d").is_err());
        assert!(parse_duration_spec("abc").is_err());
        assert!(parse_duration_spec("10x").is_err());
    }

    #[test]
    fn test_parse_before_timestamp() {
        assert_eq!(
            parse_before_timestamp("2026-12-09T15:00:00Z").unwrap(),
            1_796_828_400
        );
        assert_eq!(
            parse_before_timestamp("2026-12-09T22:00:00+07:00").unwrap(),
            1_796_828_400
        );
        assert!(parse_before_timestamp("2026-12-09").is_ok());
        assert!(parse_before_timestamp("not-a-date").is_err());
    }

    #[test]
    fn test_parse_clear_logs_cli_args() {
        assert!(parse_clear_logs_cli_args(&["--dev".into()])
            .unwrap()
            .is_none());

        let default_req = parse_clear_logs_cli_args(&["--clear-logs".into()])
            .unwrap()
            .unwrap();
        assert_eq!(default_req.categories, LogCategory::default_cleanup());
        assert_eq!(default_req.older_than_secs, None);
        assert_eq!(default_req.before_unix_secs, None);

        let all_req = parse_clear_logs_cli_args(&[
            "--clear-logs".into(),
            "--all".into(),
            "--older-than=7d".into(),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(all_req.categories, LogCategory::all());
        assert_eq!(all_req.older_than_secs, Some(7 * 86_400));

        let typed_req = parse_clear_logs_cli_args(&[
            "--clear-logs".into(),
            "--log-types".into(),
            "app,diagnostics".into(),
            "--before".into(),
            "2026-12-09T00:00:00Z".into(),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(
            typed_req.categories,
            vec![LogCategory::App, LogCategory::Diagnostics]
        );
        assert!(typed_req.before_unix_secs.is_some());

        assert!(parse_clear_logs_cli_args(&[
            "--clear-logs".into(),
            "--older-than".into(),
            "1d".into(),
            "--before".into(),
            "2026-12-09".into(),
        ])
        .is_err());
    }

    #[test]
    fn test_cleanup_categories_and_legacy_files() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::create_dir_all(paths.app_logs_dir()).unwrap();
        std::fs::create_dir_all(paths.call_logs_dir()).unwrap();
        std::fs::create_dir_all(paths.diagnostics_dir()).unwrap();
        std::fs::create_dir_all(paths.dump_dir()).unwrap();

        let app_file = paths
            .app_logs_dir()
            .join("desktop-20261209-100000-pid1.log");
        let legacy_app = paths.data_dir().join("alolite.log");
        let call_file = paths.call_logs_dir().join("call-20261209-100000-pid1.log");
        let diag_file = paths.diagnostics_dir().join("alolite-diagnostics-1.log");
        let dump_session = paths.dump_session_dir("2026-12-09", "231500", 42);
        std::fs::create_dir_all(&dump_session).unwrap();
        let dump_file = dump_session.join("01-http.json");

        std::fs::write(&app_file, "app log").unwrap();
        std::fs::write(&legacy_app, "legacy app log").unwrap();
        std::fs::write(&call_file, "call log").unwrap();
        std::fs::write(&diag_file, "diag report").unwrap();
        std::fs::write(&dump_file, "dump").unwrap();

        let default_req = LogCleanupRequest::default();
        let preview = preview_log_cleanup(&paths, &default_req);
        assert_eq!(preview.matched_files, 3);

        let result = execute_log_cleanup(&paths, &default_req);
        assert_eq!(result.deleted_files, 3);
        assert!(!app_file.exists());
        assert!(!legacy_app.exists());
        assert!(!call_file.exists());
        assert!(diag_file.exists());
        assert!(dump_file.exists());

        let all_req = LogCleanupRequest {
            categories: LogCategory::all().to_vec(),
            ..Default::default()
        };
        let all_res = execute_log_cleanup(&paths, &all_req);
        assert_eq!(all_res.deleted_files, 2);
        assert!(!diag_file.exists());
        assert!(!dump_file.exists());
        assert!(!dump_session.exists());
        assert!(!paths.dump_dir().join("2026-12-09").exists());
    }

    #[test]
    fn test_prune_old_session_logs_enforces_max_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        std::fs::create_dir_all(paths.app_logs_dir()).unwrap();

        let mut created = Vec::new();
        for idx in 1..=5 {
            let p = paths
                .app_logs_dir()
                .join(format!("desktop-20261209-10000{idx}-pid{idx}.log"));
            std::fs::write(&p, format!("session {idx}")).unwrap();
            created.push(p);
        }

        let pruned = prune_old_session_logs(&paths, 2, 0, &[]);
        assert_eq!(pruned.deleted_files, 3);
        assert!(created[3].exists());
        assert!(created[4].exists());
        assert!(!created[0].exists());
        assert!(!created[1].exists());
        assert!(!created[2].exists());
    }
}
