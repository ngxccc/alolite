use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

pub const LEGACY_HISTORY_DB_FILENAME: &str = "zalo_history.db";
pub const THREADS_CACHE_FILENAME: &str = "threads_cache.json";

/// Immutable per-engine storage paths; avoids process-global `cwd` coupling so concurrent instances do not collide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    #[must_use]
    pub fn session_file(&self) -> PathBuf {
        self.data_dir.join("session.json")
    }

    #[must_use]
    pub fn device_file(&self) -> PathBuf {
        self.data_dir.join("device.json")
    }

    #[must_use]
    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("app_settings.json")
    }

    #[must_use]
    pub fn autoreply_file(&self) -> PathBuf {
        self.data_dir.join("autoreply_rules.json")
    }

    #[must_use]
    pub fn custom_stickers_file(&self) -> PathBuf {
        self.data_dir.join("custom_stickers.json")
    }

    #[must_use]
    pub fn threads_cache_file(&self) -> PathBuf {
        self.data_dir.join(THREADS_CACHE_FILENAME)
    }

    #[must_use]
    pub fn legacy_history_db(&self) -> PathBuf {
        self.data_dir.join(LEGACY_HISTORY_DB_FILENAME)
    }

    #[must_use]
    pub fn accounts_dir(&self) -> PathBuf {
        self.data_dir.join("accounts")
    }

    #[must_use]
    pub fn account_session_file(&self, uin: &str) -> PathBuf {
        let safe = safe_account_segment(uin);
        self.accounts_dir().join(format!("{safe}.json"))
    }

    #[must_use]
    pub fn account_settings_file(&self, uin: &str) -> PathBuf {
        if uin.trim().is_empty() {
            return self.settings_file();
        }
        let safe = safe_account_segment(uin);
        self.accounts_dir().join(format!("{safe}_settings.json"))
    }

    #[must_use]
    pub fn account_threads_cache_file(&self, uin: &str) -> PathBuf {
        let safe = safe_account_segment(uin);
        self.accounts_dir().join(format!("{safe}_threads.json"))
    }

    #[must_use]
    pub fn legacy_hidden_pin_file(&self) -> PathBuf {
        self.data_dir.join("hidden_pin.sha256")
    }

    #[must_use]
    pub fn account_hidden_pin_file(&self, uin: &str) -> PathBuf {
        let safe = safe_account_segment(uin);
        self.accounts_dir()
            .join(format!("{safe}_hidden_pin.sha256"))
    }

    /// Returns the legacy DB path when `uin` is empty.
    #[must_use]
    pub fn account_history_db(&self, uin: &str) -> PathBuf {
        if uin.is_empty() {
            self.legacy_history_db()
        } else {
            let safe = safe_account_segment(uin);
            self.accounts_dir().join(format!("{safe}_history.db"))
        }
    }

    #[must_use]
    pub fn stickers_cache_dir(&self) -> PathBuf {
        self.data_dir.join("stickers_cache")
    }

    /// Versioned directory holding re-encoded PNGs served to the WebView via Tauri's asset protocol.
    /// Kept separate from legacy raw bytes and JSON catalogs in `stickers_cache/`.
    #[must_use]
    pub fn rendered_media_cache_dir(&self) -> PathBuf {
        self.stickers_cache_dir().join("v2")
    }

    /// Ensures `rendered_media_cache_dir()` exists with owner-only permissions (`0o700` on Unix)
    /// so Tauri's `asset_protocol_scope().allow_directory(..., false)` succeeds on first launch.
    pub fn ensure_rendered_media_cache_dir(&self) -> Result<PathBuf> {
        let dir = self.rendered_media_cache_dir();
        ensure_private_dir(&dir)?;
        Ok(dir)
    }

    /// Returns a guaranteed direct-child `.png` path inside `rendered_media_cache_dir()`.
    /// Any key containing traversal sequences, separators, leading dots, Windows reserved device
    /// names, or non-allowlisted characters is deterministically SHA-256 hashed.
    #[must_use]
    pub fn rendered_media_cache_file(&self, key: &str) -> PathBuf {
        let safe = safe_media_cache_stem(key);
        self.rendered_media_cache_dir().join(format!("{safe}.png"))
    }

    #[must_use]
    pub fn media_cas_dir(&self) -> PathBuf {
        self.data_dir.join("media_cas")
    }

    #[must_use]
    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    #[must_use]
    pub fn dfn3_weights_file(&self) -> PathBuf {
        self.models_dir().join("dfn3.weights")
    }

    #[must_use]
    pub fn resettable_app_data_dirs(&self) -> Vec<PathBuf> {
        vec![
            self.accounts_dir(),
            self.stickers_cache_dir(),
            self.logs_dir(),
            self.legacy_dump_dir(),
            self.legacy_diagnostics_dir(),
        ]
    }

    #[must_use]
    pub fn resettable_app_data_files(&self) -> Vec<PathBuf> {
        vec![
            self.device_file(),
            self.settings_file(),
            self.legacy_hidden_pin_file(),
            self.data_dir.join("autoreply_rules.json"),
            self.data_dir.join("custom_stickers.json"),
            self.data_dir.join("qr.png"),
            self.data_dir.join("crash.log"),
            self.data_dir.join("call-debug.log"),
            self.data_dir.join("alolite.log"),
            self.data_dir.join("alolite.log.1"),
            self.data_dir.join("sync_v2_message.bin"),
            self.data_dir.join("sync_v2_session.bin"),
            self.data_dir.join("sync_v2_keys.json"),
        ]
    }

    #[must_use]
    pub fn core_owner_lock_file(&self) -> PathBuf {
        self.data_dir.join("core-owner.lock")
    }

    #[must_use]
    pub fn core_ipc_socket_file(&self) -> PathBuf {
        let xdg_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let xdg_cache_home = std::env::var_os("XDG_CACHE_HOME")
            .or_else(|| std::env::var_os("LOCALAPPDATA"))
            .map(PathBuf::from);
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        resolve_core_ipc_socket_file(
            &self.data_dir,
            xdg_runtime_dir.as_deref(),
            xdg_cache_home.as_deref(),
            home.as_deref(),
        )
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    #[must_use]
    pub fn app_logs_dir(&self) -> PathBuf {
        self.logs_dir().join("app")
    }

    #[must_use]
    pub fn call_logs_dir(&self) -> PathBuf {
        self.logs_dir().join("call")
    }

    #[must_use]
    pub fn crash_logs_dir(&self) -> PathBuf {
        self.logs_dir().join("crash")
    }

    #[must_use]
    pub fn diagnostics_dir(&self) -> PathBuf {
        self.logs_dir().join("diagnostics")
    }

    pub const DUMP_DIR_NAME: &'static str = "dump";

    #[must_use]
    pub fn dump_dir(&self) -> PathBuf {
        self.logs_dir().join(Self::DUMP_DIR_NAME)
    }

    #[must_use]
    pub fn dump_session_dir(&self, date_slug: &str, time_slug: &str, pid: u32) -> PathBuf {
        self.dump_dir()
            .join(date_slug)
            .join(format!("{time_slug}-pid{pid}"))
    }

    #[must_use]
    pub fn latest_app_log_file(&self) -> PathBuf {
        self.logs_dir().join("latest.log")
    }

    #[must_use]
    pub fn app_session_log_file(&self, app_name: &str, timestamp_slug: &str, pid: u32) -> PathBuf {
        self.app_logs_dir()
            .join(format!("{app_name}-{timestamp_slug}-pid{pid}.log"))
    }

    #[must_use]
    pub fn call_session_log_file(&self, timestamp_slug: &str, pid: u32) -> PathBuf {
        self.call_logs_dir()
            .join(format!("call-{timestamp_slug}-pid{pid}.log"))
    }

    #[must_use]
    pub fn crash_session_log_file(&self, timestamp_slug: &str, pid: u32) -> PathBuf {
        self.crash_logs_dir()
            .join(format!("crash-{timestamp_slug}-pid{pid}.log"))
    }

    #[must_use]
    pub fn legacy_diagnostics_dir(&self) -> PathBuf {
        self.data_dir.join("diagnostics")
    }

    #[must_use]
    pub fn legacy_dump_dir(&self) -> PathBuf {
        self.data_dir.join("dump")
    }

    #[must_use]
    pub fn legacy_app_log_files(&self) -> [PathBuf; 2] {
        [
            self.data_dir.join("alolite.log"),
            self.data_dir.join("alolite.log.1"),
        ]
    }

    #[must_use]
    pub fn legacy_call_debug_log_file(&self) -> PathBuf {
        self.data_dir.join("call-debug.log")
    }

    #[must_use]
    pub fn legacy_crash_log_file(&self) -> PathBuf {
        self.data_dir.join("crash.log")
    }

    #[must_use]
    pub fn qr_image_file(&self) -> PathBuf {
        self.data_dir.join("qr.png")
    }

    #[must_use]
    pub fn crash_log_file(&self) -> PathBuf {
        self.crash_logs_dir().join("crash.log")
    }

    #[must_use]
    pub fn call_debug_log_file(&self) -> PathBuf {
        self.call_logs_dir().join("call-debug.log")
    }

    #[must_use]
    pub fn app_log_file(&self) -> PathBuf {
        self.latest_app_log_file()
    }

    #[must_use]
    pub fn rotated_log_file(path: &Path) -> PathBuf {
        let mut os = path.as_os_str().to_os_string();
        os.push(".1");
        PathBuf::from(os)
    }

    #[must_use]
    pub fn sync_v2_temp_files(&self) -> [PathBuf; 3] {
        [
            self.data_dir.join("sync_v2_message.bin"),
            self.data_dir.join("sync_v2_session.bin"),
            self.data_dir.join("sync_v2_keys.json"),
        ]
    }
}

pub fn validate_account_id(uin: &str) -> Result<&str> {
    if uin.is_empty()
        || uin == "."
        || uin.contains("..")
        || uin.contains('/')
        || uin.contains('\\')
        || uin.contains('\0')
    {
        bail!("Mã tài khoản (UIN) không hợp lệ");
    }
    Ok(uin)
}

fn safe_account_segment(uin: &str) -> String {
    if validate_account_id(uin).is_ok() {
        return uin.to_string();
    }
    let sanitized: String = uin
        .chars()
        .map(|c| match c {
            '/' | '\\' | '.' | '\0' => '_',
            _ => c,
        })
        .collect();
    if sanitized.is_empty() {
        "invalid".to_string()
    } else {
        sanitized
    }
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn safe_media_cache_stem(key: &str) -> String {
    let valid_allowlist = !key.is_empty()
        && key.len() <= 96
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !is_windows_reserved_stem(key);
    if valid_allowlist {
        key.to_string()
    } else {
        format!(
            "h_{}",
            crate::common::hex_lower(&Sha256::digest(key.as_bytes()))
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPlatform {
    Linux,
    MacOs,
    Windows,
}

#[derive(Debug, Clone, Copy)]
pub struct StorageEnv<'a> {
    pub platform: TargetPlatform,
    pub cwd: &'a Path,
    pub executable: &'a Path,
    pub home: Option<&'a Path>,
    pub xdg_data_home: Option<&'a Path>,
    pub local_app_data: Option<&'a Path>,
    pub app_data: Option<&'a Path>,
}

/// Conservative `sun_path` ceiling (macOS limit is 104 bytes including NUL; Linux is 108).
const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;

fn resolve_core_ipc_socket_file(
    data_dir: &Path,
    xdg_runtime_dir: Option<&Path>,
    xdg_cache_home: Option<&Path>,
    home: Option<&Path>,
) -> PathBuf {
    let canonical = std::fs::canonicalize(data_dir).unwrap_or_else(|_err| data_dir.to_path_buf());
    let hash = crate::common::hex_lower(&Sha256::digest(canonical.as_os_str().as_encoded_bytes()));
    let short = hash.get(..16).unwrap_or("0000000000000000");

    // 1. Prefer `$XDG_RUNTIME_DIR/alolite/<hash>/s.sock` (per-user runtime tmpfs, 0o700).
    if let Some(runtime_dir) = non_empty_path(xdg_runtime_dir).filter(|d| d.is_absolute()) {
        let candidate = runtime_dir.join("alolite").join(short).join("s.sock");
        if candidate.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return candidate;
        }
        let compact = runtime_dir.join(format!("al-{short}")).join("s.sock");
        if compact.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return compact;
        }
    }

    // 2. Private runtime subdirectory inside `data_dir` (created with 0o700 by IPC listener).
    let in_data_dir = data_dir.join("run").join("core-ipc.sock");
    if in_data_dir.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return in_data_dir;
    }

    // 3. User-private cache/home fallback when `data_dir` exceeds `sun_path` limits (never `/tmp`).
    if let Some(cache_home) = non_empty_path(xdg_cache_home).filter(|d| d.is_absolute()) {
        let candidate = cache_home
            .join("alolite")
            .join(format!("ipc-{short}"))
            .join("s.sock");
        if candidate.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return candidate;
        }
    }
    if let Some(home_dir) = non_empty_path(home).filter(|d| d.is_absolute()) {
        let cache_candidate = home_dir
            .join(".cache")
            .join("alolite")
            .join(format!("ipc-{short}"))
            .join("s.sock");
        if cache_candidate.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return cache_candidate;
        }
        let short_home = home_dir.join(format!(".alolite-{short}")).join("s.sock");
        if short_home.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
            return short_home;
        }
    }

    // Last resort: stay inside `data_dir` rather than falling back to world-writable `/tmp`.
    in_data_dir
}

fn non_empty_path(path: Option<&Path>) -> Option<&Path> {
    path.filter(|p| !p.as_os_str().is_empty())
}

fn is_absolute_for_platform(path: &Path, platform: TargetPlatform) -> bool {
    if path.is_absolute() {
        return true;
    }
    let Some(raw) = path.to_str() else {
        return false;
    };
    match platform {
        TargetPlatform::Linux | TargetPlatform::MacOs => raw.starts_with('/'),
        TargetPlatform::Windows => {
            let bytes = raw.as_bytes();
            raw.starts_with(r"\\")
                || (bytes.len() >= 3
                    && bytes[0].is_ascii_alphabetic()
                    && bytes[1] == b':'
                    && (bytes[2] == b'\\' || bytes[2] == b'/'))
        }
    }
}

pub fn resolve(args: &[String], env: &StorageEnv<'_>) -> Result<(PathBuf, bool)> {
    let mut explicit = None;
    let mut profile_name = None;
    let mut i = 0;
    while i < args.len() {
        let value = if args[i] == "--data-dir" {
            i += 1;
            Some(
                args.get(i)
                    .filter(|value| !value.starts_with('-'))
                    .context("--data-dir yêu cầu đường dẫn")?
                    .as_str(),
            )
        } else {
            args[i].strip_prefix("--data-dir=")
        };
        if let Some(value) = value {
            if value.is_empty() {
                bail!("--data-dir yêu cầu đường dẫn không rỗng");
            }
            if explicit.is_some() {
                bail!("--data-dir chỉ được chỉ định một lần");
            }
            explicit = Some(PathBuf::from(value));
            i += 1;
            continue;
        }
        let prof_val = if args[i] == "--profile" {
            i += 1;
            Some(
                args.get(i)
                    .filter(|value| !value.starts_with('-'))
                    .context("--profile yêu cầu tên hồ sơ tài khoản")?
                    .as_str(),
            )
        } else {
            args[i].strip_prefix("--profile=")
        };
        if let Some(prof) = prof_val {
            let safe: String = prof
                .trim()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if safe.is_empty() {
                bail!("--profile chỉ chấp nhận ký tự chữ, số, '-' hoặc '_'");
            }
            profile_name = Some(safe);
        }
        i += 1;
    }
    if let Some(path) = explicit {
        return Ok((
            if is_absolute_for_platform(&path, env.platform) {
                path
            } else {
                env.cwd.join(path)
            },
            true,
        ));
    }
    let bundled = env
        .executable
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "MacOS"))
        .and_then(Path::parent)
        .filter(|p| p.file_name().is_some_and(|n| n == "Contents"))
        .and_then(Path::parent)
        .is_some_and(|p| p.extension().is_some_and(|e| e == "app"));
    let (base, is_private) = match env.platform {
        TargetPlatform::Windows => {
            if let Some(dir) =
                non_empty_path(env.local_app_data).or_else(|| non_empty_path(env.app_data))
            {
                (dir.join("alolite"), true)
            } else {
                (env.cwd.to_path_buf(), false)
            }
        }
        TargetPlatform::MacOs if bundled => {
            let home =
                non_empty_path(env.home).context("Cần HOME để xác định Application Support")?;
            if !is_absolute_for_platform(home, TargetPlatform::MacOs) {
                bail!("HOME phải là đường dẫn tuyệt đối");
            }
            (home.join("Library/Application Support/alolite"), true)
        }
        TargetPlatform::MacOs => (env.cwd.to_path_buf(), false),
        TargetPlatform::Linux => {
            if let Some(xdg_data) = non_empty_path(env.xdg_data_home) {
                (xdg_data.join("alolite"), true)
            } else if let Some(home) = non_empty_path(env.home) {
                (home.join(".local/share").join("alolite"), true)
            } else {
                (env.cwd.to_path_buf(), false)
            }
        }
    };
    if let Some(prof) = profile_name {
        return Ok((base.join("profiles").join(prof), true));
    }
    Ok((base, is_private))
}

pub fn ensure_parent_dir(path: &Path) -> Result<()> {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .with_context(|| format!("Không tạo được thư mục {}", parent.display()))?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(parent)
        .with_context(|| format!("Không tạo được thư mục {}", parent.display()))?;
    Ok(())
}

pub fn prepare(path: &Path, private: bool) -> Result<()> {
    if private {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            let mut builder = std::fs::DirBuilder::new();
            builder
                .recursive(true)
                .mode(0o700)
                .create(path)
                .with_context(|| format!("Không tạo được thư mục dữ liệu {}", path.display()))?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).with_context(
                || format!("Không đặt được quyền thư mục dữ liệu {}", path.display()),
            )?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(path)
            .with_context(|| format!("Không tạo được thư mục dữ liệu {}", path.display()))?;
    }
    let (probe_path, probe) = create_private_file(path, ".storage-probe")
        .with_context(|| format!("Thư mục dữ liệu không ghi được: {}", path.display()))?;
    drop(probe);
    std::fs::remove_file(&probe_path).context("Không xóa được tệp kiểm tra quyền ghi")?;
    Ok(())
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = std::fs::DirBuilder::new();
        builder
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("Không tạo được thư mục {}", dir.display()))?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("Không đặt được quyền thư mục {}", dir.display()))?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)
        .with_context(|| format!("Không tạo được thư mục {}", dir.display()))?;
    Ok(())
}

pub fn initialize(args: &[String]) -> Result<AppPaths> {
    let cwd = std::env::current_dir().context("Không xác định được thư mục làm việc")?;
    let executable =
        std::env::current_exe().context("Không xác định được đường dẫn chương trình")?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let app_data = std::env::var_os("APPDATA").map(PathBuf::from);
    let platform = if cfg!(target_os = "windows") {
        TargetPlatform::Windows
    } else if cfg!(target_os = "macos") {
        TargetPlatform::MacOs
    } else {
        TargetPlatform::Linux
    };
    let env = StorageEnv {
        platform,
        cwd: &cwd,
        executable: &executable,
        home: home.as_deref(),
        xdg_data_home: xdg_data_home.as_deref(),
        local_app_data: local_app_data.as_deref(),
        app_data: app_data.as_deref(),
    };
    let (path, private) = resolve(args, &env)?;
    prepare(&path, private)?;
    Ok(AppPaths::new(path))
}

fn create_private_file(parent: &Path, prefix: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    for _ in 0..100 {
        let path = parent.join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "Không tạo được tệp kiểm tra quyền ghi",
    ))
}

pub fn write_private_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let (temporary, mut file) = create_private_file(parent, ".session-tmp")
        .with_context(|| format!("Cannot create temporary session in {}", parent.display()))?;
    let result = (|| -> Result<()> {
        file.write_all(contents).context("Cannot write session")?;
        file.sync_all().context("Cannot flush session")?;
        drop(file);
        std::fs::rename(&temporary, path)
            .with_context(|| format!("Cannot replace session {}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        // Preserve the original failure if best-effort temporary cleanup also fails.
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort temp cleanup must not mask primary error"
        )]
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(unix)]
fn current_effective_uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Ensures `dir` exists as a private (0700 on Unix), non-symlink directory owned by the current user.
pub fn ensure_private_dir_strict(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        if let Err(err) = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
        {
            if err.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(format!("failed to create private directory: {err}"));
            }
        }
        let meta = std::fs::symlink_metadata(dir)
            .map_err(|err| format!("failed to stat private directory: {err}"))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err("private directory path is invalid or a symlink".to_string());
        }
        if let Some(uid) = current_effective_uid() {
            if meta.uid() != uid {
                return Err("private directory is not owned by the current user".to_string());
            }
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|err| format!("failed to set private directory permissions: {err}"))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
            .map_err(|err| format!("failed to create private directory: {err}"))
    }
}

/// Resolves and ensures a private per-user temporary subdirectory (`$XDG_RUNTIME_DIR/<subdir>`,
/// `$HOME/.cache/<subdir>`, or `$TMPDIR/<subdir>-<uid>` on Unix; `%TEMP%/<subdir>` on Windows).
pub fn ensure_private_user_temp_dir(subdir: &str) -> Result<PathBuf, String> {
    #[cfg(unix)]
    let dir = {
        if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
            if !runtime_dir.is_empty() {
                PathBuf::from(runtime_dir).join(subdir)
            } else if let Some(home) = std::env::var_os("HOME") {
                if !home.is_empty() {
                    PathBuf::from(home).join(".cache").join(subdir)
                } else {
                    let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
                    std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
                }
            } else {
                let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
                std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
            }
        } else if let Some(home) = std::env::var_os("HOME") {
            if !home.is_empty() {
                PathBuf::from(home).join(".cache").join(subdir)
            } else {
                let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
                std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
            }
        } else {
            let owner_tag = current_effective_uid().unwrap_or_else(std::process::id);
            std::env::temp_dir().join(format!("{subdir}-{owner_tag}"))
        }
    };
    #[cfg(not(unix))]
    let dir = std::env::temp_dir().join(subdir);

    ensure_private_dir_strict(&dir)?;
    Ok(dir)
}

/// Creates a new private (`0600` on Unix) temporary file exclusively inside `dir`.
pub fn create_private_temp_file_in(dir: &Path, file_name: &str) -> std::io::Result<PathBuf> {
    let path = dir.join(file_name);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(&path)?;
    Ok(path)
}

/// Removes a file, ignoring errors (used in Drop fallbacks).
pub fn remove_file_best_effort(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort temp file cleanup"
    )]
    let _ = std::fs::remove_file(path);
}

/// Returns true if `path` exists and is a regular file.
pub fn is_regular_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file())
        .unwrap_or(false)
}

/// Verifies that `file_path` is a non-symlink regular file whose SHA-256 matches `sha256_sidecar_path`
/// and (when provided) whose archive marker sidecar matches `expected_archive_sha256`.
pub fn verify_regular_file_with_sidecar_sha256(
    file_path: &Path,
    archive_marker: Option<(&Path, &str)>,
    sha256_sidecar_path: &Path,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let meta = std::fs::symlink_metadata(file_path)
        .map_err(|err| format!("failed to stat file: {err}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("target path is not a regular file".to_string());
    }

    if let Some((marker_path, expected_archive_sha)) = archive_marker {
        let marker_meta = std::fs::symlink_metadata(marker_path)
            .map_err(|err| format!("missing archive marker: {err}"))?;
        if marker_meta.file_type().is_symlink() || !marker_meta.is_file() {
            return Err("archive marker is not a regular file".to_string());
        }
        let marker_val = std::fs::read_to_string(marker_path)
            .map_err(|err| format!("failed to read archive marker: {err}"))?;
        if marker_val.trim() != expected_archive_sha {
            return Err("archive marker mismatch".to_string());
        }
    }

    let sha_meta = std::fs::symlink_metadata(sha256_sidecar_path)
        .map_err(|err| format!("missing sha256 sidecar: {err}"))?;
    if sha_meta.file_type().is_symlink() || !sha_meta.is_file() {
        return Err("sha256 sidecar is not a regular file".to_string());
    }
    let expected_sha = std::fs::read_to_string(sha256_sidecar_path)
        .map_err(|err| format!("failed to read sha256 sidecar: {err}"))?;
    let expected_sha = expected_sha.trim();
    if expected_sha.len() != 64 || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid sha256 sidecar value".to_string());
    }

    let bytes = std::fs::read(file_path)
        .map_err(|err| format!("failed to read file for verification: {err}"))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let actual_sha: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !actual_sha.eq_ignore_ascii_case(expected_sha) {
        return Err("sha256 integrity verification failed".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "alolite-storage-test-{}-{}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        path
    }

    fn env_for<'a>(
        platform: TargetPlatform,
        cwd: &'a Path,
        executable: &'a Path,
        home: Option<&'a Path>,
    ) -> StorageEnv<'a> {
        StorageEnv {
            platform,
            cwd,
            executable,
            home,
            xdg_data_home: None,
            local_app_data: None,
            app_data: None,
        }
    }

    #[test]
    fn resolves_bundle_cli_and_explicit_paths() {
        let cwd = Path::new("/work");
        let exe = Path::new("/Applications/Zalo.app/Contents/MacOS/alolite");
        assert_eq!(
            resolve(
                &[],
                &env_for(
                    TargetPlatform::MacOs,
                    cwd,
                    exe,
                    Some(Path::new("/Users/fixture"))
                ),
            )
            .unwrap(),
            (
                PathBuf::from("/Users/fixture/Library/Application Support/alolite"),
                true
            )
        );
        assert_eq!(
            resolve(
                &[],
                &env_for(TargetPlatform::MacOs, cwd, Path::new("/bin/alolite"), None),
            )
            .unwrap(),
            (cwd.to_path_buf(), false)
        );
        assert_eq!(
            resolve(&[], &env_for(TargetPlatform::Linux, cwd, exe, None)).unwrap(),
            (cwd.to_path_buf(), false)
        );
        assert_eq!(
            resolve(
                &[],
                &env_for(
                    TargetPlatform::Linux,
                    cwd,
                    exe,
                    Some(Path::new("/home/fixture"))
                ),
            )
            .unwrap(),
            (PathBuf::from("/home/fixture/.local/share/alolite"), true)
        );
        assert_eq!(
            resolve(
                &["--data-dir".into(), "fixture".into()],
                &env_for(TargetPlatform::MacOs, cwd, exe, None),
            )
            .unwrap(),
            (cwd.join("fixture"), true)
        );
        assert!(resolve(&[], &env_for(TargetPlatform::MacOs, cwd, exe, None)).is_err());
        assert!(resolve(
            &["--data-dir".into()],
            &env_for(TargetPlatform::MacOs, cwd, exe, None),
        )
        .is_err());
        assert!(resolve(
            &["--data-dir=".into()],
            &env_for(TargetPlatform::MacOs, cwd, exe, None),
        )
        .is_err());
        assert!(resolve(
            &["--data-dir=a".into(), "--data-dir=b".into()],
            &env_for(TargetPlatform::MacOs, cwd, exe, None),
        )
        .is_err());
        assert_eq!(
            resolve(
                &["--profile".into(), "acc_2".into()],
                &env_for(TargetPlatform::MacOs, cwd, Path::new("/bin/alolite"), None),
            )
            .unwrap(),
            (cwd.join("profiles").join("acc_2"), true)
        );
    }

    #[test]
    fn windows_storage_prefers_local_appdata_then_appdata_then_cwd() {
        let cwd = Path::new(r"C:\Program Files\AloLite");
        let exe = Path::new(r"C:\Program Files\AloLite\alolite-desktop.exe");
        let local = Path::new(r"C:\Users\dev\AppData\Local");
        let roaming = Path::new(r"C:\Users\dev\AppData\Roaming");

        let mut env = env_for(TargetPlatform::Windows, cwd, exe, None);
        env.local_app_data = Some(local);
        env.app_data = Some(roaming);
        assert_eq!(resolve(&[], &env).unwrap(), (local.join("alolite"), true));
        assert_eq!(
            resolve(&["--profile".into(), "acc2".into()], &env).unwrap(),
            (local.join("alolite").join("profiles").join("acc2"), true)
        );
        let explicit = PathBuf::from(r"D:\AloLiteData");
        assert_eq!(
            resolve(
                &["--data-dir".into(), explicit.to_string_lossy().into_owned()],
                &env,
            )
            .unwrap(),
            (explicit, true)
        );

        env.local_app_data = None;
        assert_eq!(resolve(&[], &env).unwrap(), (roaming.join("alolite"), true));

        env.app_data = None;
        assert_eq!(resolve(&[], &env).unwrap(), (cwd.to_path_buf(), false));
    }

    #[test]
    fn preparation_retains_existing_data_and_secures_directory() {
        let root = fixture();
        let path = root.join("storage");
        prepare(&path, true).unwrap();
        std::fs::write(path.join("session.json"), b"existing fixture").unwrap();
        prepare(&path, true).unwrap();
        assert_eq!(
            std::fs::read(path.join("session.json")).unwrap(),
            b"existing fixture"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        assert_eq!(std::fs::read_dir(&path).unwrap().count(), 1);
        assert!(prepare(&path.join("session.json"), true).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn explicit_path_overrides_bundle_and_relative_home_is_rejected() {
        let cwd = Path::new("/work");
        let exe = Path::new("/Applications/Fixture.app/Contents/MacOS/alolite");
        assert_eq!(
            resolve(
                &["--data-dir=/fixture-data".into()],
                &env_for(TargetPlatform::MacOs, cwd, exe, None),
            )
            .unwrap(),
            (PathBuf::from("/fixture-data"), true)
        );
        assert!(resolve(
            &[],
            &env_for(
                TargetPlatform::MacOs,
                cwd,
                exe,
                Some(Path::new("relative-home"))
            ),
        )
        .is_err());
        assert_eq!(
            resolve(
                &[],
                &env_for(
                    TargetPlatform::MacOs,
                    cwd,
                    Path::new("/Fixture.app/Contents/MacOS-extra/alolite"),
                    None,
                ),
            )
            .unwrap(),
            (cwd.to_path_buf(), false)
        );
    }

    #[test]
    fn legacy_preparation_keeps_existing_permissions_and_probe_files() {
        let root = fixture();
        let sentinel = root.join(format!(
            ".storage-probe-{}-{}",
            std::process::id(),
            NEXT_FILE.load(Ordering::Relaxed)
        ));
        std::fs::write(&sentinel, b"retained fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        prepare(&root, false).unwrap();
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"retained fixture");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn spaced_storage_option_rejects_flags_but_explicit_dash_paths_are_valid() {
        let cwd = Path::new("/work");
        let exe = Path::new("/bin/alolite");
        for flag in ["-d", "-v", "-V", "--logout"] {
            assert!(
                resolve(
                    &["--data-dir".into(), flag.into()],
                    &env_for(TargetPlatform::MacOs, cwd, exe, None),
                )
                .is_err(),
                "accepted {flag}"
            );
        }
        for args in [
            vec!["--data-dir=-d".into()],
            vec!["--data-dir".into(), "./-d".into()],
        ] {
            let (path, private) =
                resolve(&args, &env_for(TargetPlatform::MacOs, cwd, exe, None)).unwrap();
            assert_eq!(path, cwd.join("-d"));
            assert!(private);
        }
    }
    #[test]
    fn atomic_write_is_private_and_failed_replace_retains_destination() {
        let root = fixture();
        let path = root.join("session.json");
        write_private_atomic(&path, b"first fixture").unwrap();
        write_private_atomic(&path, b"second fixture").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second fixture");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let occupied = root.join("occupied");
        std::fs::create_dir(&occupied).unwrap();
        std::fs::write(occupied.join("keep"), b"retained").unwrap();
        assert!(write_private_atomic(&occupied, b"replacement").is_err());
        assert_eq!(std::fs::read(occupied.join("keep")).unwrap(), b"retained");
        assert!(write_private_atomic(&root.join("missing/session.json"), b"fixture").is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rendered_media_cache_file_sanitizes_untrusted_keys() {
        let paths = AppPaths::new("/tmp/alolite-test");
        let root = paths.rendered_media_cache_dir();
        assert_eq!(
            paths.rendered_media_cache_file("ava_12345"),
            root.join("ava_12345.png")
        );
        assert_eq!(
            paths.rendered_media_cache_file("stk-99_01"),
            root.join("stk-99_01.png")
        );
        for dangerous in [
            "",
            ".hidden",
            "..",
            "../evil",
            "a/b",
            r"a\b",
            "/etc/passwd",
            "CON",
            "nul",
            "COM1",
            &"a".repeat(97),
        ] {
            let resolved = paths.rendered_media_cache_file(dangerous);
            assert_eq!(
                resolved.parent(),
                Some(root.as_path()),
                "key {dangerous:?} escaped rendered_media_cache_dir"
            );
            let name = resolved.file_name().unwrap().to_str().unwrap();
            assert!(
                name.starts_with("h_") && name.ends_with(".png"),
                "expected hashed stem for {dangerous:?}, got {name}"
            );
        }
    }

    #[test]
    fn ensure_rendered_media_cache_dir_creates_private_dir() {
        let dir = fixture();
        let media_dir = AppPaths::new(&dir)
            .ensure_rendered_media_cache_dir()
            .unwrap();
        assert!(media_dir.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&media_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn core_ipc_socket_prefers_xdg_runtime_or_private_dirs_and_never_uses_tmp() {
        let short_data = Path::new("/home/alice/.local/share/alolite");
        let long_data = PathBuf::from(format!("/home/alice/{}", "a".repeat(120)));

        // Prefers $XDG_RUNTIME_DIR/alolite/<hash>/s.sock when set.
        let sock_xdg = resolve_core_ipc_socket_file(
            short_data,
            Some(Path::new("/run/user/1000")),
            None,
            Some(Path::new("/home/alice")),
        );
        assert!(sock_xdg.starts_with("/run/user/1000/alolite"));
        assert!(sock_xdg.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES);

        // Falls back to private data_dir/run/core-ipc.sock when XDG_RUNTIME_DIR is unset.
        let sock_data =
            resolve_core_ipc_socket_file(short_data, None, None, Some(Path::new("/home/alice")));
        assert_eq!(sock_data, short_data.join("run").join("core-ipc.sock"));

        // Falls back to user cache/home (never /tmp) when data_dir exceeds sun_path.
        let sock_cache = resolve_core_ipc_socket_file(
            &long_data,
            None,
            Some(Path::new("/home/alice/.cache")),
            Some(Path::new("/home/alice")),
        );
        assert!(sock_cache.starts_with("/home/alice/.cache/alolite"));
        assert!(sock_cache.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES);
        assert!(!sock_cache.starts_with(std::env::temp_dir()));

        let sock_home =
            resolve_core_ipc_socket_file(&long_data, None, None, Some(Path::new("/home/alice")));
        assert!(sock_home.starts_with("/home/alice/.cache/alolite"));
        assert!(sock_home.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES);
        assert!(!sock_home.starts_with(std::env::temp_dir()));
    }
}
