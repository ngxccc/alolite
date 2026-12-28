use super::*;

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
    LOGGER.lock().map(|s| s.dev_mode).unwrap_or(false) || log_enabled("http", LogLevel::Debug)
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
    if !LOGGER.lock().map(|s| s.dev_mode).unwrap_or(false) {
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
