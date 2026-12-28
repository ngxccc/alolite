use super::*;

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

pub(super) fn init_log_file_from_cli_with_default(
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
