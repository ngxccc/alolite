use super::filter::LogLevel;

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
