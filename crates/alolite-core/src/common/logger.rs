use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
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

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ScanFinding {
    pub level: FindingLevel,
    pub title: String,
    pub detail: String,
    pub suggestion: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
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
    eprintln!("[{}/{}] {}", level.short_code(), tag, msg);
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

static CALL_LOG_FILE: LazyLock<Mutex<Option<File>>> = LazyLock::new(|| Mutex::new(None));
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

pub fn enable_call_log(path: &Path) {
    CALL_DEBUG_ENABLED.store(true, Ordering::Relaxed);
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    if let Ok(file) = opts.open(path) {
        if let Ok(mut guard) = CALL_LOG_FILE.lock() {
            *guard = Some(file);
        }
        call_debug("=== call-debug log session started ===");
    }
}

#[allow(clippy::print_stderr, reason = "central call-debug logger sink")]
pub fn call_debug(msg: &str) {
    if !CALL_DEBUG_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let now = crate::clock::unix_now();
    let line = format!(
        "[{:02}:{:02}:{:02}] {msg}",
        (now / 3600) % 24,
        (now / 60) % 60,
        now % 60
    );
    eprintln!("{line}");
    if let Ok(mut guard) = CALL_LOG_FILE.lock() {
        if let Some(file) = guard.as_mut() {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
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

pub fn log_request(
    method: &str,
    url: &str,
    status: Option<u16>,
    latency_ms: u128,
    payload_preview: &str,
    decrypted_preview: Option<&str>,
    error_msg: Option<&str>,
) {
    if !is_dev_mode() && !log_enabled("http", LogLevel::Debug) {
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

    if let Ok(mut state) = LOGGER.lock() {
        state.counter += 1;
        let entry = LogEntry {
            id: state.counter,
            timestamp: time_str,
            method: method.to_string(),
            url: url.to_string(),
            status,
            latency_ms,
            payload_preview: payload_preview.to_string(),
            decrypted_preview: decrypted_preview.map(str::to_string),
            is_error,
            error_msg: error_msg.map(str::to_string),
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
            error_msg: Some(err.to_string()),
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
        // Wildcard fallback
        assert!(filter.allows("other", LogLevel::Warn));
        assert!(!filter.allows("other", LogLevel::Info));
        // Off never allows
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
}
