#![allow(
    clippy::let_underscore_must_use,
    reason = "Logger sink I/O and shutdown handoff are best-effort and cannot recursively log"
)]

mod call_log;
mod filter;
mod format;
mod scrub;
mod sink;

use std::borrow::Cow;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};

pub use crate::log_cleanup::{
    execute_log_cleanup, format_bytes_human, format_clear_logs_cli_summary, parse_before_timestamp,
    parse_clear_logs_cli_args, parse_duration_spec, parse_log_categories, preview_log_cleanup,
    prune_old_session_logs, LogCategory, LogCleanupRequest, LogCleanupSummary,
};
pub use call_log::{
    active_call_log_path, call_debug, enable_call_log, enable_call_log_from_env,
    enable_call_log_from_env_in_dir, rotate_active_call_log_for_clear,
};
pub use filter::{LogFilter, LogLevel};
pub use format::{
    format_local_date_and_time_slugs, format_local_filename_slug, format_local_iso_timestamp,
    format_log_cleared_banner, format_log_line, format_session_end_banner,
    format_session_start_banner, format_utc_iso_timestamp, format_utc_log_line,
};
pub use scrub::{scrub_sensitive_log_text, RedactedUrl};
pub use sink::{
    active_app_log_path, dropped_log_lines, flush_log_file, format_panic_log_line,
    init_cli_logging, init_desktop_logging, install_panic_hook, install_session_panic_hook,
    parse_http_dump_flags, parse_log_file_flag, resolve_log_file_path,
    resolve_log_file_path_with_default, rotate_active_app_log_for_clear, update_latest_log_pointer,
    LogFlushGuard,
};

use filter::LOG_FILTER;
use sink::{APP_LOG_ENABLED, APP_LOG_SINK, DUMP_RAW_ENABLED};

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
mod tests;
