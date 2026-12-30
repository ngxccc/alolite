use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc;

use crate::data_dir::AppPaths;

use super::sink::{LogFileSink, SinkCommand};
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
fn test_parse_http_dump_flags() {
    assert_eq!(parse_http_dump_flags(&[]), (false, false));
    assert_eq!(
        parse_http_dump_flags(&["--dump-http".into()]),
        (true, false)
    );
    assert_eq!(
        parse_http_dump_flags(&["--dump-http-raw".into()]),
        (false, true)
    );
    assert_eq!(parse_http_dump_flags(&["-d".into()]), (false, false));
    assert_eq!(parse_http_dump_flags(&["--dump".into()]), (false, false));
    assert_eq!(
        parse_http_dump_flags(&["--dump-raw".into()]),
        (false, false)
    );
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
