#![allow(
    clippy::let_underscore_must_use,
    reason = "Logger sink I/O and shutdown handoff are best-effort and cannot recursively log"
)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, LazyLock, Mutex};

use anyhow::{bail, Context, Result};

use crate::common::log_cleanup::{
    self, DEFAULT_LOG_RETENTION_MAX_AGE_SECS, DEFAULT_LOG_RETENTION_MAX_SESSIONS,
};
pub use crate::common::log_cleanup::{
    execute_log_cleanup, format_bytes_human, format_clear_logs_cli_summary, parse_before_timestamp,
    parse_clear_logs_cli_args, parse_duration_spec, parse_log_categories, preview_log_cleanup,
    prune_old_session_logs, LogCategory, LogCleanupRequest, LogCleanupSummary,
};
use crate::data_dir::{self, AppPaths};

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

enum SinkCommand {
    Line {
        text: String,
        flush: bool,
    },
    Flush(SyncSender<()>),
    RotateTo {
        new_path: PathBuf,
        banner: String,
        latest_pointer: Option<PathBuf>,
        ack: SyncSender<bool>,
    },
    Shutdown {
        banner: Option<String>,
        ack: SyncSender<()>,
    },
}

struct LogFileSink {
    tx: SyncSender<SinkCommand>,
    dropped: Arc<AtomicU64>,
    dropped_since_notice: Arc<AtomicU64>,
    current_path: Arc<Mutex<PathBuf>>,
    app_name: String,
    is_auto_session: bool,
}

impl LogFileSink {
    #[cfg(test)]
    fn open(path: PathBuf, max_bytes: u64, capacity: usize) -> Result<Self> {
        Self::open_with_options(path, max_bytes, capacity, "app".to_string(), false, None)
    }

    fn open_with_options(
        path: PathBuf,
        max_bytes: u64,
        capacity: usize,
        app_name: String,
        is_auto_session: bool,
        latest_pointer: Option<PathBuf>,
    ) -> Result<Self> {
        data_dir::ensure_parent_dir(&path)?;
        let file = open_private_log_file(&path, false)
            .with_context(|| format!("Không mở được tệp log {}", path.display()))?;
        let initial_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
        if let Some(ref latest) = latest_pointer {
            update_latest_log_pointer(latest, &path);
        }
        let (tx, rx) = mpsc::sync_channel::<SinkCommand>(capacity);
        let dropped = Arc::new(AtomicU64::new(0));
        let dropped_since_notice = Arc::new(AtomicU64::new(0));
        let writer_dropped_notice = Arc::clone(&dropped_since_notice);
        let current_path = Arc::new(Mutex::new(path.clone()));
        let writer_current_path = Arc::clone(&current_path);

        std::thread::Builder::new()
            .name("alolite-log-writer".into())
            .spawn(move || {
                run_log_writer(
                    path,
                    file,
                    initial_bytes,
                    max_bytes,
                    is_auto_session,
                    latest_pointer,
                    writer_current_path,
                    rx,
                    writer_dropped_notice,
                );
            })
            .context("Không khởi tạo được luồng ghi log")?;

        Ok(Self {
            tx,
            dropped,
            dropped_since_notice,
            current_path,
            app_name,
            is_auto_session,
        })
    }

    fn try_log(&self, text: String, level: LogLevel) {
        let flush = matches!(level, LogLevel::Error | LogLevel::Warn);
        match self.tx.try_send(SinkCommand::Line { text, flush }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                self.dropped_since_notice.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self.tx.send(SinkCommand::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv();
        }
    }

    fn shutdown_with_banner(&self, banner: Option<String>) {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(SinkCommand::Shutdown {
                banner,
                ack: ack_tx,
            })
            .is_ok()
        {
            let _ = ack_rx.recv();
        }
    }

    fn rotate_to(
        &self,
        new_path: PathBuf,
        banner: String,
        latest_pointer: Option<PathBuf>,
    ) -> bool {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(SinkCommand::RotateTo {
                new_path,
                banner,
                latest_pointer,
                ack: ack_tx,
            })
            .is_ok()
        {
            ack_rx.recv().unwrap_or(false)
        } else {
            false
        }
    }

    fn active_path(&self) -> Option<PathBuf> {
        self.current_path.lock().ok().map(|p| p.clone())
    }

    fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

fn open_private_log_file(path: &Path, truncate: bool) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(file)
}

pub fn update_latest_log_pointer(latest_path: &Path, target_path: &Path) {
    if data_dir::ensure_parent_dir(latest_path).is_err() {
        return;
    }
    if latest_path.symlink_metadata().is_ok() {
        let _ = std::fs::remove_file(latest_path);
    }
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink(target_path, latest_path);
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_file(target_path, latest_path).is_err() {
            // Fallback on Windows when Developer Mode / symlink privilege is unavailable.
            let note = format!("latest_log={}\n", target_path.display());
            let _ = std::fs::write(latest_path, note);
        }
    }
}

fn session_part_path(base_path: &Path, part_index: u32) -> PathBuf {
    let parent = base_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("alolite");
    let ext = base_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("log");
    parent.join(format!("{stem}.part{part_index}.{ext}"))
}

#[allow(clippy::too_many_arguments, reason = "internal log writer loop state")]
fn write_and_rotate(
    base_path: &Path,
    active_path: &mut PathBuf,
    part_index: &mut u32,
    is_auto_session: bool,
    latest_pointer: Option<&Path>,
    shared_path: &Arc<Mutex<PathBuf>>,
    file: &mut Option<File>,
    written_bytes: &mut u64,
    max_bytes: u64,
    line: &str,
    flush: bool,
) {
    let line_bytes = (line.len() as u64).saturating_add(1);
    if max_bytes > 0 && *written_bytes > 0 && written_bytes.saturating_add(line_bytes) > max_bytes {
        if let Some(mut current) = file.take() {
            let _ = current.flush();
            // Explicitly drop the handle before rename so Windows does not fail with AccessDenied.
            drop(current);
        }
        if is_auto_session {
            *part_index = part_index.saturating_add(1);
            let next_path = session_part_path(base_path, *part_index);
            *file = open_private_log_file(&next_path, true).ok();
            *active_path = next_path.clone();
            if let Ok(mut guard) = shared_path.lock() {
                *guard = next_path.clone();
            }
            if let Some(latest) = latest_pointer {
                update_latest_log_pointer(latest, &next_path);
            }
        } else {
            let backup = AppPaths::rotated_log_file(active_path);
            let _ = std::fs::remove_file(&backup);
            let _ = std::fs::rename(&*active_path, &backup);
            *file = open_private_log_file(active_path, true).ok();
        }
        *written_bytes = 0;
    }

    if let Some(current) = file.as_mut() {
        if writeln!(current, "{line}").is_ok() {
            *written_bytes = written_bytes.saturating_add(line_bytes);
        }
        if flush {
            let _ = current.flush();
        }
    }
}

#[allow(clippy::too_many_arguments, reason = "internal log writer loop state")]
fn run_log_writer(
    mut base_path: PathBuf,
    initial_file: File,
    initial_bytes: u64,
    max_bytes: u64,
    is_auto_session: bool,
    mut latest_pointer: Option<PathBuf>,
    shared_path: Arc<Mutex<PathBuf>>,
    rx: mpsc::Receiver<SinkCommand>,
    dropped_since_notice: Arc<AtomicU64>,
) {
    let mut active_path = base_path.clone();
    let mut part_index: u32 = 1;
    let mut file = Some(initial_file);
    let mut written_bytes = initial_bytes;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            SinkCommand::Line { text, flush } => {
                let dropped = dropped_since_notice.swap(0, Ordering::Relaxed);
                if dropped > 0 {
                    let notice = format_log_line(
                        crate::clock::unix_now(),
                        "core",
                        LogLevel::Warn,
                        &format!("log-file channel overflow: dropped {dropped} line(s)"),
                    );
                    write_and_rotate(
                        &base_path,
                        &mut active_path,
                        &mut part_index,
                        is_auto_session,
                        latest_pointer.as_deref(),
                        &shared_path,
                        &mut file,
                        &mut written_bytes,
                        max_bytes,
                        &notice,
                        true,
                    );
                }
                write_and_rotate(
                    &base_path,
                    &mut active_path,
                    &mut part_index,
                    is_auto_session,
                    latest_pointer.as_deref(),
                    &shared_path,
                    &mut file,
                    &mut written_bytes,
                    max_bytes,
                    &text,
                    flush,
                );
            }
            SinkCommand::Flush(ack) => {
                if let Some(current) = file.as_mut() {
                    let _ = current.flush();
                }
                let _ = ack.send(());
            }
            SinkCommand::RotateTo {
                new_path,
                banner,
                latest_pointer: new_latest,
                ack,
            } => {
                if let Some(mut current) = file.take() {
                    let _ = current.flush();
                    drop(current);
                }
                let ok = data_dir::ensure_parent_dir(&new_path)
                    .ok()
                    .and_then(|()| open_private_log_file(&new_path, true).ok())
                    .map(|mut reopened| {
                        let _ = writeln!(reopened, "{banner}");
                        let _ = reopened.flush();
                        let len = reopened.metadata().map(|m| m.len()).unwrap_or(0);
                        base_path = new_path.clone();
                        active_path = new_path.clone();
                        part_index = 1;
                        written_bytes = len;
                        file = Some(reopened);
                        if let Ok(mut guard) = shared_path.lock() {
                            *guard = new_path.clone();
                        }
                        if new_latest.is_some() {
                            latest_pointer = new_latest;
                        }
                        if let Some(ref latest) = latest_pointer {
                            update_latest_log_pointer(latest, &new_path);
                        }
                    })
                    .is_some();
                let _ = ack.send(ok);
            }
            SinkCommand::Shutdown { banner, ack } => {
                if let Some(mut current) = file.take() {
                    if let Some(b) = banner {
                        let _ = writeln!(current, "{b}");
                    }
                    let _ = current.flush();
                }
                let _ = ack.send(());
                return;
            }
        }
    }

    if let Some(mut current) = file.take() {
        let _ = current.flush();
    }
}

static APP_LOG_SINK: LazyLock<Mutex<Option<LogFileSink>>> = LazyLock::new(|| Mutex::new(None));
static APP_LOG_ENABLED: AtomicBool = AtomicBool::new(false);
static DUMP_RAW_ENABLED: AtomicBool = AtomicBool::new(false);

const SENSITIVE_PARAM_KEYS: &[&str] = &[
    "password",
    "passw",
    "zpw_sek",
    "zpw_enk",
    "cookie",
    "token",
    "signkey",
    "params",
    "imei",
    "secret",
    "authorization",
    "bearer",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactedUrl(String);

impl RedactedUrl {
    #[must_use]
    pub fn redact(url: &str) -> Self {
        let Some((base, query)) = url.split_once('?') else {
            return Self(url.to_string());
        };
        let cleaned: Vec<String> = query
            .split('&')
            .map(|kv| {
                let raw_key = kv.split('=').next().unwrap_or("");
                let key_lower = raw_key.to_ascii_lowercase();
                if SENSITIVE_PARAM_KEYS.iter().any(|s| key_lower.contains(s)) {
                    format!("{raw_key}=<redacted>")
                } else {
                    kv.to_string()
                }
            })
            .collect();
        Self(format!("{base}?{}", cleaned.join("&")))
    }

    #[must_use]
    pub fn raw_for_dump(url: &str) -> Self {
        Self(url.to_string())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RedactedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_key_boundary(byte: u8) -> bool {
    matches!(
        byte,
        b'?' | b'&'
            | b';'
            | b' '
            | b'\t'
            | b'('
            | b'['
            | b'{'
            | b'"'
            | b'\''
            | b','
            | b'\n'
            | b'\r'
    )
}

fn is_value_terminator(byte: u8) -> bool {
    matches!(
        byte,
        b'&' | b';' | b' ' | b'\t' | b')' | b']' | b'}' | b'"' | b'\'' | b',' | b'\n' | b'\r'
    )
}

fn is_header_value_terminator(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | b',' | b'}' | b']' | b')')
}

fn scan_quoted_value_end(bytes: &[u8], quote: u8, start: usize) -> usize {
    let mut j = start;
    while j < bytes.len() {
        if bytes[j] == b'\\' && j + 1 < bytes.len() {
            j += 2;
            continue;
        }
        if bytes[j] == quote || bytes[j] == b'\n' || bytes[j] == b'\r' {
            break;
        }
        j += 1;
    }
    j
}

pub fn scrub_sensitive_log_text(msg: &str) -> Cow<'_, str> {
    if !msg.contains('=')
        && !msg.contains(':')
        && !msg.contains("Bearer ")
        && !msg.contains("bearer ")
    {
        return Cow::Borrowed(msg);
    }
    let bytes = msg.as_bytes();
    let mut out = String::new();
    let mut cursor = 0;
    let mut i = 0;

    while i < bytes.len() {
        if (bytes[i] == b'B' || bytes[i] == b'b')
            && (i == cursor || is_key_boundary(bytes[i - 1]))
            && msg
                .get(i..i.saturating_add(7))
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
        {
            let val_start = i + 7;
            let mut val_end = val_start;
            while val_end < bytes.len() && !is_value_terminator(bytes[val_end]) {
                val_end += 1;
            }
            if val_end > val_start {
                if out.is_empty() {
                    out.reserve(msg.len());
                }
                out.push_str(msg.get(cursor..val_start).unwrap_or_default());
                out.push_str("<redacted>");
                cursor = val_end;
                i = val_end;
                continue;
            }
        }

        if bytes[i] == b'=' || bytes[i] == b':' {
            let is_colon = bytes[i] == b':';
            let mut key_end = i;
            if is_colon && key_end > cursor && matches!(bytes[key_end - 1], b'"' | b'\'') {
                key_end -= 1;
            }
            let mut key_start = key_end;
            while key_start > cursor && !is_key_boundary(bytes[key_start - 1]) {
                key_start -= 1;
            }
            let key_lower = msg
                .get(key_start..key_end)
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !key_lower.is_empty() && SENSITIVE_PARAM_KEYS.iter().any(|s| key_lower.contains(s)) {
                let mut val_start = i + 1;
                if is_colon {
                    while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'\t') {
                        val_start += 1;
                    }
                }
                if val_start < bytes.len() && matches!(bytes[val_start], b'"' | b'\'') {
                    let quote = bytes[val_start];
                    let val_end = scan_quoted_value_end(bytes, quote, val_start + 1);
                    if out.is_empty() {
                        out.reserve(msg.len());
                    }
                    out.push_str(msg.get(cursor..=val_start).unwrap_or_default());
                    out.push_str("<redacted>");
                    cursor = val_end;
                    i = val_end;
                    continue;
                }
                let mut val_end = val_start;
                if is_colon && (key_lower.contains("authorization") || key_lower.contains("cookie"))
                {
                    while val_end < bytes.len() && !is_header_value_terminator(bytes[val_end]) {
                        val_end += 1;
                    }
                } else {
                    while val_end < bytes.len() && !is_value_terminator(bytes[val_end]) {
                        val_end += 1;
                    }
                }
                if out.is_empty() {
                    out.reserve(msg.len());
                }
                out.push_str(msg.get(cursor..val_start).unwrap_or_default());
                out.push_str("<redacted>");
                cursor = val_end;
                i = val_end;
                continue;
            }
        }
        i += 1;
    }

    if cursor == 0 {
        Cow::Borrowed(msg)
    } else {
        out.push_str(msg.get(cursor..).unwrap_or_default());
        Cow::Owned(out)
    }
}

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
        if crate::common::data_dir::ensure_parent_dir(&crash_log).is_ok() {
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

pub fn format_utc_iso_timestamp(unix_secs: i64) -> String {
    let instant =
        jiff::Timestamp::from_millisecond(unix_secs.saturating_mul(1000)).unwrap_or_default();
    let dt = instant.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
    )
}

pub fn format_local_iso_timestamp(unix_secs: i64) -> String {
    let instant =
        jiff::Timestamp::from_millisecond(unix_secs.saturating_mul(1000)).unwrap_or_default();
    let dt = instant.to_zoned_datetime(jiff::tz::TimeZone::system());
    let offset_secs = dt.offset().seconds();
    if offset_secs == 0 {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second(),
        )
    } else {
        let sign = if offset_secs >= 0 { '+' } else { '-' };
        let abs = offset_secs.unsigned_abs();
        let oh = abs / 3600;
        let om = (abs % 3600) / 60;
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}{:02}:{:02}",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second(),
            sign,
            oh,
            om,
        )
    }
}

pub fn format_local_filename_slug(unix_secs: i64) -> String {
    let instant =
        jiff::Timestamp::from_millisecond(unix_secs.saturating_mul(1000)).unwrap_or_default();
    let dt = instant.to_zoned_datetime(jiff::tz::TimeZone::system());
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
    )
}

pub fn format_local_date_and_time_slugs(unix_secs: i64) -> (String, String) {
    let instant =
        jiff::Timestamp::from_millisecond(unix_secs.saturating_mul(1000)).unwrap_or_default();
    let dt = instant.to_zoned_datetime(jiff::tz::TimeZone::system());
    (
        format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day()),
        format!("{:02}{:02}{:02}", dt.hour(), dt.minute(), dt.second()),
    )
}

pub fn format_session_start_banner(app_name: &str, pid: u32, unix_secs: i64) -> String {
    format!(
        "=== SESSION START | local={} | utc={} | app={} | version={} | pid={} ===",
        format_local_iso_timestamp(unix_secs),
        format_utc_iso_timestamp(unix_secs),
        app_name,
        env!("CARGO_PKG_VERSION"),
        pid,
    )
}

pub fn format_session_end_banner(unix_secs: i64) -> String {
    format!(
        "=== SESSION END | local={} | utc={} ===",
        format_local_iso_timestamp(unix_secs),
        format_utc_iso_timestamp(unix_secs),
    )
}

pub fn format_log_cleared_banner(unix_secs: i64) -> String {
    format!(
        "=== LOG CLEARED @ {} (utc={}) ===",
        format_local_iso_timestamp(unix_secs),
        format_utc_iso_timestamp(unix_secs),
    )
}

pub fn format_utc_log_line(unix_secs: i64, tag: &str, level: LogLevel, msg: &str) -> String {
    format!(
        "[{}] [{}/{}] {}",
        format_utc_iso_timestamp(unix_secs),
        level.short_code(),
        tag,
        msg
    )
}

pub fn format_log_line(unix_secs: i64, tag: &str, level: LogLevel, msg: &str) -> String {
    format!(
        "[{}] [{}/{}] {}",
        format_local_iso_timestamp(unix_secs),
        level.short_code(),
        tag,
        msg
    )
}

pub fn init_from_cli(dev_mode: bool, verbose: bool, log_flag: Option<&str>) {
    let env_spec = std::env::var("ALOLITE_LOG").ok();
    let effective =
        log_flag
            .or(env_spec.as_deref())
            .or(if verbose { Some("*:debug") } else { None });
    init_with_spec(dev_mode, effective);
}

pub fn init_with_spec(dev_mode: bool, spec: Option<&str>) {
    init(dev_mode);
    let default_level = if dev_mode {
        LogLevel::Info
    } else {
        LogLevel::Warn
    };
    let env_spec = std::env::var("ALOLITE_LOG").ok();
    let effective = spec.or(env_spec.as_deref()).unwrap_or("");
    if let Ok(mut guard) = LOG_FILTER.lock() {
        *guard = LogFilter::parse(effective, default_level);
    }
}

pub fn log_enabled(tag: &str, level: LogLevel) -> bool {
    LOG_FILTER
        .lock()
        .map(|f| f.allows(tag, level))
        .unwrap_or(false)
}

#[allow(clippy::print_stderr, reason = "central tagged logger sink")]
pub fn emit_tag(tag: &str, level: LogLevel, msg: &str) {
    let safe_msg = if cfg!(debug_assertions) && DUMP_RAW_ENABLED.load(Ordering::Relaxed) {
        Cow::Borrowed(msg)
    } else {
        scrub_sensitive_log_text(msg)
    };
    eprintln!("[{}/{}] {}", level.short_code(), tag, safe_msg);
    if APP_LOG_ENABLED.load(Ordering::Relaxed) {
        if let Ok(guard) = APP_LOG_SINK.lock() {
            if let Some(sink) = guard.as_ref() {
                let line = format_log_line(crate::clock::unix_now(), tag, level, &safe_msg);
                sink.try_log(line, level);
            }
        }
    }
}

pub fn log_tag(tag: &str, level: LogLevel, msg: &str) {
    if log_enabled(tag, level) {
        emit_tag(tag, level, msg);
    }
}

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

struct CallLogState {
    file: File,
    path: PathBuf,
}

static CALL_LOG_FILE: LazyLock<Mutex<Option<CallLogState>>> = LazyLock::new(|| Mutex::new(None));
static CALL_DEBUG_ENABLED: AtomicBool = AtomicBool::new(false);

fn env_flag_enabled(name: &str) -> bool {
    std::env::var(name).is_ok_and(|raw| {
        let v = raw.trim();
        !v.is_empty()
            && !v.eq_ignore_ascii_case("0")
            && !v.eq_ignore_ascii_case("false")
            && !v.eq_ignore_ascii_case("no")
    })
}

pub fn enable_call_log_from_env(path: &Path) -> bool {
    if !env_flag_enabled("ALOLITE_CALL_DEBUG") && !env_flag_enabled("ALOLITE_CALL_DUMP_WAV") {
        return false;
    }
    enable_call_log(path);
    true
}

pub fn enable_call_log_from_env_in_dir(paths: &AppPaths) -> Option<PathBuf> {
    if !env_flag_enabled("ALOLITE_CALL_DEBUG") && !env_flag_enabled("ALOLITE_CALL_DUMP_WAV") {
        return None;
    }
    let now_secs = crate::clock::unix_now();
    let slug = format_local_filename_slug(now_secs);
    let session_path = paths.call_session_log_file(&slug, std::process::id());
    enable_call_log(&session_path);
    Some(session_path)
}

pub fn enable_call_log(path: &Path) {
    CALL_DEBUG_ENABLED.store(true, Ordering::Relaxed);
    let _ = data_dir::ensure_parent_dir(path);
    if let Ok(mut file) = open_private_log_file(path, false) {
        let banner =
            format_session_start_banner("call-debug", std::process::id(), crate::clock::unix_now());
        let _ = writeln!(file, "{banner}");
        let _ = file.flush();
        if let Ok(mut guard) = CALL_LOG_FILE.lock() {
            *guard = Some(CallLogState {
                file,
                path: path.to_path_buf(),
            });
        }
    }
}

pub fn active_call_log_path() -> Option<PathBuf> {
    CALL_LOG_FILE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|s| s.path.clone()))
}

pub fn rotate_active_call_log_for_clear(paths: &AppPaths) -> Option<PathBuf> {
    let mut guard = CALL_LOG_FILE.lock().ok()?;
    let old = guard.take()?;
    drop(old.file);
    let now_secs = crate::clock::unix_now();
    let slug = format_local_filename_slug(now_secs);
    let pid = std::process::id();
    let mut new_path = paths.call_session_log_file(&slug, pid);
    if new_path == old.path {
        new_path = paths.call_logs_dir().join(format!(
            "call-{}-pid{}-r{}.log",
            slug,
            pid,
            crate::clock::now_ms() % 1000
        ));
    }
    let _ = data_dir::ensure_parent_dir(&new_path);
    let mut file = open_private_log_file(&new_path, true).ok()?;
    let _ = writeln!(file, "{}", format_log_cleared_banner(now_secs));
    let _ = file.flush();
    *guard = Some(CallLogState {
        file,
        path: new_path.clone(),
    });
    Some(new_path)
}

#[allow(clippy::print_stderr, reason = "central call-debug logger sink")]
pub fn call_debug(msg: &str) {
    if !CALL_DEBUG_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let safe_msg = scrub_sensitive_log_text(msg);
    #[cfg(not(debug_assertions))]
    let safe_msg: Cow<'_, str> = {
        const RELEASE_CALL_DEBUG_MAX_BYTES: usize = 256;
        if safe_msg.len() > RELEASE_CALL_DEBUG_MAX_BYTES {
            let mut end = RELEASE_CALL_DEBUG_MAX_BYTES;
            while end > 0 && !safe_msg.is_char_boundary(end) {
                end -= 1;
            }
            let prefix = safe_msg.get(..end).unwrap_or_default();
            Cow::Owned(format!(
                "{prefix}… [redacted {} bytes in release]",
                safe_msg.len().saturating_sub(end)
            ))
        } else {
            safe_msg
        }
    };
    let line = format!(
        "[{}] {safe_msg}",
        format_local_iso_timestamp(crate::clock::unix_now())
    );
    eprintln!("{line}");
    if let Ok(mut guard) = CALL_LOG_FILE.lock() {
        if let Some(state) = guard.as_mut() {
            let _ = writeln!(state.file, "{line}");
            let _ = state.file.flush();
        }
    }
}

pub static LOGGER: LazyLock<Arc<Mutex<LoggerState>>> =
    LazyLock::new(|| Arc::new(Mutex::new(LoggerState::default())));

pub fn init(dev_mode: bool) {
    if let Ok(mut state) = LOGGER.lock() {
        state.dev_mode = dev_mode;
    }
}

pub fn is_dev_mode() -> bool {
    LOGGER.lock().map(|s| s.dev_mode).unwrap_or(false)
}

pub fn should_log_http_requests() -> bool {
    is_dev_mode() || log_enabled("http", LogLevel::Debug)
}

pub fn log_request(
    method: &str,
    url: &RedactedUrl,
    status: Option<u16>,
    latency_ms: u128,
    payload_preview: &str,
    decrypted_preview: Option<&str>,
    error_msg: Option<&str>,
) {
    if !should_log_http_requests() {
        return;
    }
    log_tag(
        "http",
        LogLevel::Debug,
        &format!("{method} {url} -> {:?} ({latency_ms}ms)", status),
    );
    let now = crate::clock::unix_now();
    let time_str = format!(
        "{:02}:{:02}:{:02}",
        (now / 3600) % 24,
        (now / 60) % 60,
        now % 60
    );

    let is_error = status.map(|s| s >= 400).unwrap_or(false) || error_msg.is_some();

    let safe_payload = if cfg!(debug_assertions) {
        scrub_sensitive_log_text(payload_preview).into_owned()
    } else if payload_preview.is_empty() {
        String::new()
    } else {
        format!("[redacted {} bytes]", payload_preview.len())
    };
    let safe_decrypted = decrypted_preview.map(|d| {
        if cfg!(debug_assertions) {
            scrub_sensitive_log_text(d).into_owned()
        } else {
            format!("[redacted {} bytes]", d.len())
        }
    });
    let safe_error = error_msg.map(|e| scrub_sensitive_log_text(e).into_owned());

    if let Ok(mut state) = LOGGER.lock() {
        state.counter += 1;
        let entry = LogEntry {
            id: state.counter,
            timestamp: time_str,
            method: method.to_string(),
            url: url.as_str().to_string(),
            status,
            latency_ms,
            payload_preview: safe_payload,
            decrypted_preview: safe_decrypted,
            is_error,
            error_msg: safe_error,
        };

        state.entries.push(entry);
        if state.entries.len() > state.max_entries {
            state.entries.remove(0);
        }
    }
}

pub fn log_error(context: &str, err: &str) {
    log_tag("err", LogLevel::Error, &format!("{context}: {err}"));
    if !is_dev_mode() {
        return;
    }
    let now = crate::clock::unix_now();
    let time_str = format!(
        "{:02}:{:02}:{:02}",
        (now / 3600) % 24,
        (now / 60) % 60,
        now % 60
    );

    if let Ok(mut state) = LOGGER.lock() {
        state.counter += 1;
        let entry = LogEntry {
            id: state.counter,
            timestamp: time_str,
            method: "ERR".to_string(),
            url: context.to_string(),
            status: None,
            latency_ms: 0,
            payload_preview: String::new(),
            decrypted_preview: None,
            is_error: true,
            error_msg: Some(scrub_sensitive_log_text(err).into_owned()),
        };

        state.entries.push(entry);
        if state.entries.len() > state.max_entries {
            state.entries.remove(0);
        }
    }
}

pub fn get_entries() -> Vec<LogEntry> {
    LOGGER.lock().map(|s| s.entries.clone()).unwrap_or_default()
}

pub fn clear_entries() {
    if let Ok(mut state) = LOGGER.lock() {
        state.entries.clear();
    }
}

pub fn scan_logs() -> Vec<ScanFinding> {
    let entries = get_entries();
    let mut findings = Vec::new();

    if entries.is_empty() {
        findings.push(ScanFinding {
            level: FindingLevel::Info,
            title: "Chưa có lưu lượng mạng".into(),
            detail: "Hệ thống chưa ghi nhận request/response nào để quét.".into(),
            suggestion: "Thực hiện thao tác đăng nhập hoặc tải lại danh sách bạn bè.".into(),
        });
        return findings;
    }

    let mut err_count = 0;
    let mut has_login = false;
    let mut has_friend_list = false;
    let mut has_crypto_err = false;

    for e in &entries {
        if e.is_error {
            err_count += 1;
        }
        if e.url.contains("login") || e.url.contains("authen") {
            has_login = true;
        }
        if e.url.contains("getfriends") || e.url.contains("preloadconvers") {
            has_friend_list = true;
        }

        if let Some(err) = &e.error_msg {
            if err.contains("18022") || err.contains("Signature") {
                has_crypto_err = true;
                findings.push(ScanFinding {
                    level: FindingLevel::Critical,
                    title: "Lỗi chữ ký (18022 Invalid Signature)".into(),
                    detail: format!("Request tới {} bị từ chối chữ ký.", e.url),
                    suggestion: "Kiểm tra tập trường ký trong signkey và thứ tự tham số.".into(),
                });
            } else if err.contains("18060") || err.contains("encryption protocol") {
                has_crypto_err = true;
                findings.push(ScanFinding {
                    level: FindingLevel::Critical,
                    title: "Lỗi giao thức mã hóa (18060)".into(),
                    detail: format!("Server từ chối tham số chưa mã hoá tại {}.", e.url),
                    suggestion: "Bắt buộc sử dụng ParamCipher v2 cho endpoint này.".into(),
                });
            } else if err.contains("600") || err.contains("zpw_sek") {
                findings.push(ScanFinding {
                    level: FindingLevel::Warning,
                    title: "Thiếu cookie phiên (600 zpw_sek not found)".into(),
                    detail: format!("Endpoint {} yêu cầu cookie phiên xác thực.", e.url),
                    suggestion:
                        "Đảm bảo quét QR hoặc đăng nhập mật khẩu đã hoàn tất trước khi gọi.".into(),
                });
            }
        }
    }

    if err_count == 0 && !has_crypto_err {
        findings.push(ScanFinding {
            level: FindingLevel::Info,
            title: "Trạng thái giao thức hoạt động tốt".into(),
            detail: format!(
                "Đã quét {} requests, toàn bộ phản hồi mã thành công (200 OK / error_code 0).",
                entries.len()
            ),
            suggestion: "Không phát hiện lỗi mã hoá hay rò rỉ giao thức.".into(),
        });
    }

    if has_login && !has_friend_list {
        findings.push(ScanFinding {
            level: FindingLevel::Warning,
            title: "Đã đăng nhập nhưng chưa đồng bộ tin nhắn".into(),
            detail: "Đã có gói xác thực nhưng chưa thấy request getfriends/preloadconvers.".into(),
            suggestion: "Bấm nút làm mới (Refresh) để tải hội thoại.".into(),
        });
    }

    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_log_error_records_entry() {
        init(true);
        clear_entries();
        log_error("test_context", "test_error_message");
        let entries = get_entries();
        assert!(!entries.is_empty());
        let last = entries.last().unwrap();
        assert_eq!(last.url, "test_context");
        assert_eq!(last.error_msg.as_deref(), Some("test_error_message"));
        assert!(last.is_error);
    }

    #[test]
    fn test_log_filter_parse_and_allows() {
        let filter = LogFilter::parse("http:debug,ws:trace,sync:info,*:warn", LogLevel::Error);
        assert!(filter.allows("http", LogLevel::Debug));
        assert!(!filter.allows("http", LogLevel::Trace));
        assert!(filter.allows("ws", LogLevel::Trace));
        assert!(filter.allows("sync", LogLevel::Info));
        assert!(!filter.allows("sync", LogLevel::Debug));
        assert!(filter.allows("other", LogLevel::Warn));
        assert!(!filter.allows("other", LogLevel::Info));
        assert!(!filter.allows("ws", LogLevel::Off));
    }

    #[test]
    fn test_log_filter_default_and_off() {
        let filter = LogFilter::parse("*:off", LogLevel::Info);
        assert!(!filter.allows("http", LogLevel::Error));
        assert!(!filter.allows("core", LogLevel::Warn));

        let bare = LogFilter::parse("http", LogLevel::Warn);
        assert!(bare.allows("http", LogLevel::Debug));
        assert!(!bare.allows("other", LogLevel::Info));
    }

    #[test]
    fn test_parse_http_dump_flags_and_aliases() {
        assert_eq!(parse_http_dump_flags(&[]), (false, false));
        assert_eq!(
            parse_http_dump_flags(&["--dump-http".into()]),
            (true, false)
        );
        assert_eq!(
            parse_http_dump_flags(&["--dump-http-raw".into()]),
            (false, true)
        );
        assert_eq!(parse_http_dump_flags(&["-d".into()]), (true, false));
        assert_eq!(parse_http_dump_flags(&["--dump".into()]), (true, false));
        assert_eq!(parse_http_dump_flags(&["--dump-raw".into()]), (false, true));
    }

    #[test]
    fn test_parse_log_file_flag_and_precedence() {
        let paths = AppPaths::new("/tmp/alolite-data");

        assert!(parse_log_file_flag(&["--log-file".into()]).is_err());
        assert!(parse_log_file_flag(&["--log-file".into(), "--dev".into()]).is_err());
        assert!(parse_log_file_flag(&["--log-file=".into()]).is_err());

        assert_eq!(
            parse_log_file_flag(&["--log-file".into(), "auto".into()]).unwrap(),
            Some("auto".into())
        );
        assert_eq!(
            parse_log_file_flag(&["--log-file=/var/log/custom.log".into()]).unwrap(),
            Some("/var/log/custom.log".into())
        );

        assert_eq!(resolve_log_file_path(None, None, &paths), None);
        assert_eq!(resolve_log_file_path(None, Some("0"), &paths), None);
        assert_eq!(resolve_log_file_path(None, Some("false"), &paths), None);
        assert_eq!(resolve_log_file_path(None, Some("OFF"), &paths), None);
        assert_eq!(
            resolve_log_file_path(None, Some("auto"), &paths),
            Some(paths.app_log_file())
        );
        assert_eq!(
            resolve_log_file_path(None, Some("1"), &paths),
            Some(paths.app_log_file())
        );
        assert_eq!(
            resolve_log_file_path(Some("/tmp/cli.log"), Some("auto"), &paths),
            Some(PathBuf::from("/tmp/cli.log"))
        );
        assert_eq!(resolve_log_file_path(Some("0"), Some("auto"), &paths), None);
    }

    #[test]
    fn test_format_utc_log_line() {
        assert_eq!(
            format_utc_log_line(0, "core", LogLevel::Info, "boot"),
            "[1970-01-01T00:00:00Z] [I/core] boot"
        );
        assert_eq!(
            format_utc_log_line(1_793_467_800, "http", LogLevel::Error, "timeout"),
            "[2026-10-31T17:30:00Z] [E/http] timeout"
        );
    }

    #[test]
    fn test_log_file_sink_permissions_and_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path());
        let log_path = paths.app_log_file();
        let backup_path = AppPaths::rotated_log_file(&log_path);

        let sink = LogFileSink::open(log_path.clone(), 80, 64).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&log_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        sink.try_log(
            format_utc_log_line(0, "core", LogLevel::Info, &"a".repeat(30)),
            LogLevel::Info,
        );
        sink.try_log(
            format_utc_log_line(1, "core", LogLevel::Warn, &"b".repeat(30)),
            LogLevel::Warn,
        );
        sink.flush();

        assert!(backup_path.exists());
        let current = std::fs::read_to_string(&log_path).unwrap();
        let backup = std::fs::read_to_string(&backup_path).unwrap();
        assert!(backup.contains(&"a".repeat(30)));
        assert!(current.contains(&"b".repeat(30)));
    }

    #[test]
    fn test_log_file_sink_bounded_overflow_tracks_drops() {
        let (tx, _rx) = mpsc::sync_channel::<SinkCommand>(2);
        let sink = LogFileSink {
            tx,
            dropped: Arc::new(AtomicU64::new(0)),
            dropped_since_notice: Arc::new(AtomicU64::new(0)),
            current_path: Arc::new(Mutex::new(PathBuf::from("/tmp/test.log"))),
            app_name: "test".into(),
            is_auto_session: false,
        };

        for idx in 0..5 {
            sink.try_log(format!("line-{idx}"), LogLevel::Debug);
        }
        assert_eq!(sink.dropped_count(), 3);
    }

    #[test]
    fn test_log_file_sink_writes_overflow_notice_after_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = AppPaths::new(dir.path()).app_log_file();
        let sink = LogFileSink::open(log_path.clone(), DEFAULT_LOG_MAX_BYTES, 8).unwrap();
        sink.dropped_since_notice.store(4, Ordering::Relaxed);
        sink.try_log(
            format_utc_log_line(1, "core", LogLevel::Info, "after-overflow"),
            LogLevel::Info,
        );
        sink.flush();
        let content = std::fs::read_to_string(&log_path).unwrap();
        assert!(content.contains("log-file channel overflow: dropped 4 line(s)"));
        assert!(content.contains("after-overflow"));
    }

    #[test]
    fn test_redacted_url_and_log_scrubber_strip_secrets() {
        let raw = "https://chat.zalo.me/api/foo?zpw_ver=694&zpw_sek=SECRET&params=ENC&imei=DEV1";
        let redacted = RedactedUrl::redact(raw);
        assert_eq!(
            redacted.as_str(),
            "https://chat.zalo.me/api/foo?zpw_ver=694&zpw_sek=<redacted>&params=<redacted>&imei=<redacted>"
        );
        assert_eq!(RedactedUrl::raw_for_dump(raw).as_str(), raw);

        let reqwest_err = format!("error sending request for url ({raw}): connection reset");
        let scrubbed = scrub_sensitive_log_text(&reqwest_err);
        assert!(!scrubbed.contains("SECRET"));
        assert!(!scrubbed.contains("ENC"));
        assert!(!scrubbed.contains("DEV1"));
        assert!(scrubbed.contains("zpw_ver=694"));
        assert!(scrubbed.contains("zpw_sek=<redacted>"));

        let benign = "sync completed: 42 threads";
        assert!(matches!(scrub_sensitive_log_text(benign), Cow::Borrowed(_)));

        let json_msg = r#"{"zpw_sek": "TOP_SEK", "secretKey": "MY_SECRET", "uid": "12345"}"#;
        let json_scrubbed = scrub_sensitive_log_text(json_msg);
        assert!(!json_scrubbed.contains("TOP_SEK"));
        assert!(!json_scrubbed.contains("MY_SECRET"));
        assert!(json_scrubbed.contains(r#""zpw_sek": "<redacted>""#));
        assert!(json_scrubbed.contains(r#""secretKey": "<redacted>""#));
        assert!(json_scrubbed.contains(r#""uid": "12345""#));

        let hdr_msg = "Authorization: Bearer super-secret-tok\r\nCookie: zpw_sek=abc; sid=xyz\r\nHost: chat.zalo.me";
        let hdr_scrubbed = scrub_sensitive_log_text(hdr_msg);
        assert!(!hdr_scrubbed.contains("super-secret-tok"));
        assert!(!hdr_scrubbed.contains("sid=xyz"));
        assert!(hdr_scrubbed.contains("Authorization: <redacted>"));
        assert!(hdr_scrubbed.contains("Cookie: <redacted>"));
        assert!(hdr_scrubbed.contains("Host: chat.zalo.me"));

        let bearer_only = "auth failed for Bearer tok_999";
        let bearer_scrubbed = scrub_sensitive_log_text(bearer_only);
        assert_eq!(bearer_scrubbed, "auth failed for Bearer <redacted>");
    }

    #[test]
    fn test_resolve_log_file_path_with_default_auto_and_opt_out() {
        let paths = AppPaths::new("/tmp/alolite-data");
        assert_eq!(
            resolve_log_file_path_with_default(None, None, &paths, true),
            Some(paths.app_log_file())
        );
        assert_eq!(
            resolve_log_file_path_with_default(Some("off"), None, &paths, true),
            None
        );
        assert_eq!(
            resolve_log_file_path_with_default(None, Some("0"), &paths, true),
            None
        );
        assert_eq!(
            resolve_log_file_path_with_default(Some("/tmp/custom.log"), None, &paths, true),
            Some(PathBuf::from("/tmp/custom.log"))
        );
    }

    #[test]
    fn test_format_panic_log_line_scrubs_secrets() {
        let line = format_panic_log_line(
            1_793_467_800,
            "panicked on https://chat.zalo.me/api?zpw_sek=TOPSECRET&imei=MYIMEI",
        );
        assert!(line.contains("] [E/panic]"));
        assert!(!line.contains("TOPSECRET"));
        assert!(!line.contains("MYIMEI"));
        assert!(line.contains("zpw_sek=<redacted>"));
        assert!(line.ends_with('\n'));
    }
}
