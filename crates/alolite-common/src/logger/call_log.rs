#![allow(
    clippy::let_underscore_must_use,
    reason = "Call log I/O is best-effort and cannot recursively log"
)]

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::data_dir::{self, AppPaths};

use super::format::{
    format_local_filename_slug, format_local_iso_timestamp, format_log_cleared_banner,
    format_session_start_banner,
};
use super::scrub::scrub_sensitive_log_text;
use super::sink::open_private_log_file;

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
    let safe_msg: std::borrow::Cow<'_, str> = {
        const RELEASE_CALL_DEBUG_MAX_BYTES: usize = 256;
        if safe_msg.len() > RELEASE_CALL_DEBUG_MAX_BYTES {
            let mut end = RELEASE_CALL_DEBUG_MAX_BYTES;
            while end > 0 && !safe_msg.is_char_boundary(end) {
                end -= 1;
            }
            let prefix = safe_msg.get(..end).unwrap_or_default();
            std::borrow::Cow::Owned(format!(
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
