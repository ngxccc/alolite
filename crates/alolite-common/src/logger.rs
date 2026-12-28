#![allow(
    clippy::let_underscore_must_use,
    reason = "Logger sink I/O and shutdown handoff are best-effort and cannot recursively log"
)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, LazyLock, Mutex};

use anyhow::{bail, Context, Result};

use crate::data_dir::{self, AppPaths};
use crate::log_cleanup::{
    self, DEFAULT_LOG_RETENTION_MAX_AGE_SECS, DEFAULT_LOG_RETENTION_MAX_SESSIONS,
};
pub use crate::log_cleanup::{
    execute_log_cleanup, format_bytes_human, format_clear_logs_cli_summary, parse_before_timestamp,
    parse_clear_logs_cli_args, parse_duration_spec, parse_log_categories, preview_log_cleanup,
    prune_old_session_logs, LogCategory, LogCleanupRequest, LogCleanupSummary,
};

pub const DEFAULT_LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;
const DEFAULT_LOG_CHANNEL_CAPACITY: usize = 1024;

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct LogEntry {
    pub id: usize,
    pub timestamp: String,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub latency_ms: u128,
    pub payload_preview: String,
    pub decrypted_preview: Option<String>,
    pub is_error: bool,
    pub error_msg: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ScanFinding {
    pub level: FindingLevel,
    pub title: String,
    pub detail: String,
    pub suggestion: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub enum FindingLevel {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl LogLevel {
    fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "s" | "silent" => Some(Self::Off),
            "e" | "err" | "error" => Some(Self::Error),
            "w" | "warn" | "warning" => Some(Self::Warn),
            "i" | "info" => Some(Self::Info),
            "d" | "dbg" | "debug" => Some(Self::Debug),
            "t" | "v" | "trace" | "verbose" => Some(Self::Trace),
            _ => None,
        }
    }

    fn short_code(self) -> char {
        match self {
            Self::Off => '-',
            Self::Error => 'E',
            Self::Warn => 'W',
            Self::Info => 'I',
            Self::Debug => 'D',
            Self::Trace => 'V',
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogFilter {
    default_level: LogLevel,
    tags: HashMap<String, LogLevel>,
}

impl LogFilter {
    pub fn parse(spec: &str, default_level: LogLevel) -> Self {
        let mut filter = Self {
            default_level,
            tags: HashMap::new(),
        };
        for part in spec
            .split([',', ' '])
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            if let Some((tag, lvl_str)) = part.split_once(':') {
                if let Some(lvl) = LogLevel::from_str(lvl_str) {
                    let key = tag.trim().to_ascii_lowercase();
                    if key == "*" {
                        filter.default_level = lvl;
                    } else {
                        filter.tags.insert(key, lvl);
                    }
                }
            } else if let Some(lvl) = LogLevel::from_str(part) {
                filter.default_level = lvl;
            } else {
                filter
                    .tags
                    .insert(part.to_ascii_lowercase(), LogLevel::Debug);
            }
        }
        filter
    }

    pub fn allows(&self, tag: &str, level: LogLevel) -> bool {
        if level == LogLevel::Off {
            return false;
        }
        let max_level = self
            .tags
            .get(&tag.to_ascii_lowercase())
            .copied()
            .unwrap_or(self.default_level);
        level <= max_level
    }
}

static LOG_FILTER: LazyLock<Mutex<LogFilter>> = LazyLock::new(|| {
    Mutex::new(LogFilter {
        default_level: LogLevel::Warn,
        tags: HashMap::new(),
    })
});

#[path = "logger_sink.rs"]
mod logger_sink;
pub use logger_sink::update_latest_log_pointer;
#[cfg(test)]
use logger_sink::SinkCommand;
use logger_sink::{
    open_private_log_file, LogFileSink, APP_LOG_ENABLED, APP_LOG_SINK, DUMP_RAW_ENABLED,
};

#[path = "logger_redact.rs"]
mod logger_redact;
pub use logger_redact::{scrub_sensitive_log_text, RedactedUrl};

pub fn parse_http_dump_flags(args: &[String]) -> (bool, bool) {
    let dump_http = args
        .iter()
        .any(|a| a == "-d" || a == "--dump" || a == "--dump-http");
    let dump_http_raw = args
        .iter()
        .any(|a| a == "--dump-raw" || a == "--dump-http-raw");
    (dump_http, dump_http_raw)
}

pub fn parse_log_file_flag(args: &[String]) -> Result<Option<String>> {
    let mut result = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--log-file" {
            let next = args
                .get(i + 1)
                .filter(|v| !v.is_empty() && !v.starts_with('-'))
                .context("--log-file yêu cầu đường dẫn hoặc 'auto'")?;
            result = Some(next.clone());
            i += 2;
            continue;
        }
        if let Some(val) = args[i].strip_prefix("--log-file=") {
            if val.trim().is_empty() {
                bail!("--log-file yêu cầu đường dẫn không rỗng hoặc 'auto'");
            }
            result = Some(val.to_string());
        }
        i += 1;
    }
    Ok(result)
}

pub fn resolve_log_file_path_with_default(
    cli_value: Option<&str>,
    env_value: Option<&str>,
    paths: &AppPaths,
    default_auto: bool,
) -> Option<PathBuf> {
    let Some(raw_opt) = cli_value.or(env_value) else {
        return default_auto.then(|| paths.app_log_file());
    };
    let raw = raw_opt.trim();
    if raw.is_empty()
        || raw == "0"
        || raw.eq_ignore_ascii_case("false")
        || raw.eq_ignore_ascii_case("off")
    {
        return None;
    }
    if raw == "1" || raw.eq_ignore_ascii_case("auto") {
        return Some(paths.app_log_file());
    }
    Some(PathBuf::from(raw))
}

pub fn resolve_log_file_path(
    cli_value: Option<&str>,
    env_value: Option<&str>,
    paths: &AppPaths,
) -> Option<PathBuf> {
    resolve_log_file_path_with_default(cli_value, env_value, paths, false)
}

fn resolve_session_log_target(
    cli_value: Option<&str>,
    env_value: Option<&str>,
    paths: &AppPaths,
    app_name: &str,
    default_auto: bool,
    now_secs: i64,
    pid: u32,
) -> Option<(PathBuf, bool)> {
    let raw_opt = cli_value.or(env_value);
    match raw_opt {
        None => {
            if !default_auto {
                return None;
            }
            let slug = format_local_filename_slug(now_secs);
            Some((paths.app_session_log_file(app_name, &slug, pid), true))
        }
        Some(raw_val) => {
            let raw = raw_val.trim();
            if raw.is_empty()
                || raw == "0"
                || raw.eq_ignore_ascii_case("false")
                || raw.eq_ignore_ascii_case("off")
            {
                return None;
            }
            if raw == "1" || raw.eq_ignore_ascii_case("auto") {
                let slug = format_local_filename_slug(now_secs);
                return Some((paths.app_session_log_file(app_name, &slug, pid), true));
            }
            Some((PathBuf::from(raw), false))
        }
    }
}

fn init_log_file_from_cli_with_default(
    args: &[String],
    paths: &AppPaths,
    app_name: &str,
    default_auto: bool,
) -> Result<Option<PathBuf>> {
    let cli_val = parse_log_file_flag(args)?;
    let env_val = std::env::var("ALOLITE_LOG_FILE").ok();
    let now_secs = crate::clock::unix_now();
    let pid = std::process::id();
    let Some((target, is_auto_session)) = resolve_session_log_target(
        cli_val.as_deref(),
        env_val.as_deref(),
        paths,
        app_name,
        default_auto,
        now_secs,
        pid,
    ) else {
        return Ok(None);
    };
    let latest_pointer = is_auto_session.then(|| paths.latest_app_log_file());
    let sink = LogFileSink::open_with_options(
        target.clone(),
        DEFAULT_LOG_MAX_BYTES,
        DEFAULT_LOG_CHANNEL_CAPACITY,
        app_name.to_string(),
        is_auto_session,
        latest_pointer,
    )?;
    let banner = format_session_start_banner(app_name, pid, now_secs);
    sink.try_log(banner, LogLevel::Warn);
    if let Ok(mut guard) = APP_LOG_SINK.lock() {
        *guard = Some(sink);
    }
    APP_LOG_ENABLED.store(true, Ordering::Relaxed);
    if is_auto_session {
        let _ = log_cleanup::prune_old_session_logs(
            paths,
            DEFAULT_LOG_RETENTION_MAX_SESSIONS,
            DEFAULT_LOG_RETENTION_MAX_AGE_SECS,
            std::slice::from_ref(&target),
        );
    }
    Ok(Some(target))
}

pub struct LogFlushGuard;

impl Drop for LogFlushGuard {
    fn drop(&mut self) {
        if let Ok(guard) = APP_LOG_SINK.lock() {
            if let Some(sink) = guard.as_ref() {
                let banner = format_session_end_banner(crate::clock::unix_now());
                sink.shutdown_with_banner(Some(banner));
            }
        }
    }
}

fn init_cli_logging_with_default(
    args: &[String],
    paths: &AppPaths,
    app_name: &str,
    default_auto_log_file: bool,
) -> Result<LogFlushGuard> {
    let dev_mode = args.iter().any(|a| a == "--dev");
    let verbose = args.iter().any(|a| a == "-v" || a == "--verbose");
    let (_, dump_raw) = parse_http_dump_flags(args);
    DUMP_RAW_ENABLED.store(cfg!(debug_assertions) && dump_raw, Ordering::Relaxed);
    let log_flag = args
        .iter()
        .position(|a| a == "--log")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str);
    init_from_cli(dev_mode, verbose, log_flag);
    init_log_file_from_cli_with_default(args, paths, app_name, default_auto_log_file)?;
    Ok(LogFlushGuard)
}

pub fn init_cli_logging(args: &[String], paths: &AppPaths) -> Result<LogFlushGuard> {
    init_cli_logging_with_default(args, paths, "mcp", false)
}

pub fn init_desktop_logging(args: &[String], paths: &AppPaths) -> Result<LogFlushGuard> {
    init_cli_logging_with_default(args, paths, "desktop", true)
}

pub fn active_app_log_path() -> Option<PathBuf> {
    APP_LOG_SINK
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(LogFileSink::active_path))
}

pub fn rotate_active_app_log_for_clear(paths: &AppPaths) -> Option<PathBuf> {
    let guard = APP_LOG_SINK.lock().ok()?;
    let sink = guard.as_ref()?;
    let now_secs = crate::clock::unix_now();
    let pid = std::process::id();
    let new_path = if sink.is_auto_session {
        let slug = format_local_filename_slug(now_secs);
        let candidate = paths.app_session_log_file(&sink.app_name, &slug, pid);
        if sink.active_path().as_ref() == Some(&candidate) {
            paths.app_logs_dir().join(format!(
                "{}-{}-pid{}-r{}.log",
                sink.app_name,
                slug,
                pid,
                crate::clock::now_ms() % 1000
            ))
        } else {
            candidate
        }
    } else {
        sink.active_path()?
    };
    let latest_pointer = sink.is_auto_session.then(|| paths.latest_app_log_file());
    let banner = format_log_cleared_banner(now_secs);
    if sink.rotate_to(new_path.clone(), banner, latest_pointer) {
        Some(new_path)
    } else {
        None
    }
}

pub fn format_panic_log_line(unix_secs: i64, info_text: &str) -> String {
    let safe = scrub_sensitive_log_text(info_text);
    format!(
        "{}\n",
        format_log_line(unix_secs, "panic", LogLevel::Error, &safe)
    )
}

#[allow(
    clippy::print_stderr,
    reason = "fatal panic hook writes to stderr and crash.log"
)]
pub fn install_panic_hook(crash_log: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let line = format_panic_log_line(crate::clock::unix_now(), &info.to_string());
        let _ = std::io::stderr().write_all(line.as_bytes());
        if crate::data_dir::ensure_parent_dir(&crash_log).is_ok() {
            let mut opts = std::fs::OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            if let Ok(mut f) = opts.open(&crash_log) {
                let _ = f.write_all(line.as_bytes());
            }
        }
    }));
}

pub fn install_session_panic_hook(paths: &AppPaths) {
    let now_secs = crate::clock::unix_now();
    let slug = format_local_filename_slug(now_secs);
    let crash_log = paths.crash_session_log_file(&slug, std::process::id());
    install_panic_hook(crash_log);
}

pub fn flush_log_file() {
    if let Ok(guard) = APP_LOG_SINK.lock() {
        if let Some(sink) = guard.as_ref() {
            sink.flush();
        }
    }
}

pub fn dropped_log_lines() -> u64 {
    APP_LOG_SINK
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(LogFileSink::dropped_count))
        .unwrap_or(0)
}

#[path = "logger_format.rs"]
mod logger_format;
pub use logger_format::*;

pub struct LoggerState {
    pub dev_mode: bool,
    pub entries: Vec<LogEntry>,
    pub max_entries: usize,
    counter: usize,
}

impl Default for LoggerState {
    fn default() -> Self {
        Self {
            dev_mode: false,
            entries: Vec::new(),
            max_entries: 500,
            counter: 0,
        }
    }
}

#[path = "logger_call.rs"]
mod logger_call;
pub use logger_call::*;

#[cfg(test)]
#[path = "logger_tests.rs"]
mod tests;
