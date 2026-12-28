use super::*;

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
