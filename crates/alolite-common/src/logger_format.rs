use super::*;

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
