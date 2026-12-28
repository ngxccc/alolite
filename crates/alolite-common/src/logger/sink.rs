#![allow(
    clippy::let_underscore_must_use,
    reason = "Logger sink I/O and shutdown handoff are best-effort and cannot recursively log"
)]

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

use super::filter::LogLevel;
use super::format::{
    format_local_filename_slug, format_log_cleared_banner, format_log_line,
    format_session_end_banner, format_session_start_banner,
};
use super::scrub::scrub_sensitive_log_text;
use super::{init_from_cli, DEFAULT_LOG_CHANNEL_CAPACITY, DEFAULT_LOG_MAX_BYTES};

pub(super) enum SinkCommand {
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

pub(super) struct LogFileSink {
    pub(super) tx: SyncSender<SinkCommand>,
    pub(super) dropped: Arc<AtomicU64>,
    pub(super) dropped_since_notice: Arc<AtomicU64>,
    pub(super) current_path: Arc<Mutex<PathBuf>>,
    pub(super) app_name: String,
    pub(super) is_auto_session: bool,
}

impl LogFileSink {
    #[cfg(test)]
    pub(super) fn open(path: PathBuf, max_bytes: u64, capacity: usize) -> Result<Self> {
        Self::open_with_options(path, max_bytes, capacity, "app".to_string(), false, None)
    }

    pub(super) fn open_with_options(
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

    pub(super) fn try_log(&self, text: String, level: LogLevel) {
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

    pub(super) fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if self.tx.send(SinkCommand::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv();
        }
    }

    pub(super) fn shutdown_with_banner(&self, banner: Option<String>) {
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

    pub(super) fn rotate_to(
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

    pub(super) fn active_path(&self) -> Option<PathBuf> {
        self.current_path.lock().ok().map(|p| p.clone())
    }

    pub(super) fn dropped_count(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

pub(super) fn open_private_log_file(path: &Path, truncate: bool) -> std::io::Result<File> {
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

pub(super) static APP_LOG_SINK: LazyLock<Mutex<Option<LogFileSink>>> =
    LazyLock::new(|| Mutex::new(None));
pub(super) static APP_LOG_ENABLED: AtomicBool = AtomicBool::new(false);
pub(super) static DUMP_RAW_ENABLED: AtomicBool = AtomicBool::new(false);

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
