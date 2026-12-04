use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, Semaphore};
use tokio::task::{JoinHandle, JoinSet};

use crate::common::data_dir::AppPaths;
use crate::core::CoreEngine;
use crate::logger::{self, LogLevel};
use crate::mcp::{run_mcp_stdio_server, serve_mcp_io};

const MAX_LOCAL_IPC_CLIENTS: usize = 64;
const MAX_IPC_LINE_BYTES: usize = 16 * 1024 * 1024;
const ATTACH_RETRY_TOTAL: Duration = Duration::from_secs(3);
const HEADLESS_ENGINE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
const ATTACH_RETRY_INTERVAL: Duration = Duration::from_millis(25);
#[cfg(windows)]
const PIPE_BUSY_TIMEOUT: Duration = Duration::from_secs(2);

fn in_process_locks() -> &'static Mutex<HashSet<PathBuf>> {
    static LOCKS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn canonical_or_owned(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_err| path.to_path_buf())
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            anyhow::bail!(
                "refusing to use non-directory or symlink IPC directory {}",
                dir.display()
            );
        }
    } else {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(dir)
            .with_context(|| format!("failed to create IPC data directory {}", dir.display()))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let meta = std::fs::symlink_metadata(dir)
            .with_context(|| format!("failed to stat IPC directory {}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            anyhow::bail!(
                "refusing to use symlink or non-directory IPC path {}",
                dir.display()
            );
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("failed to enforce 0700 permissions on {}", dir.display()))?;
        let refreshed = std::fs::symlink_metadata(dir)?;
        if refreshed.uid() != meta.uid() {
            anyhow::bail!("IPC directory ownership changed for {}", dir.display());
        }
    }
    Ok(())
}

/// Deterministic OS-local IPC endpoint descriptor scoped to a single `AppPaths::data_dir()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcEndpoint {
    UnixSocket(PathBuf),
    WindowsNamedPipe(String),
}

impl IpcEndpoint {
    #[must_use]
    pub fn for_paths(paths: &AppPaths) -> Self {
        #[cfg(unix)]
        {
            Self::UnixSocket(paths.core_ipc_socket_file())
        }
        #[cfg(windows)]
        {
            use sha2::{Digest, Sha256};
            let canonical = canonical_or_owned(paths.data_dir());
            let hash =
                crate::common::hex_lower(&Sha256::digest(canonical.as_os_str().as_encoded_bytes()));
            let short = hash.get(..24).unwrap_or("000000000000000000000000");
            Self::WindowsNamedPipe(format!(r"\\.\pipe\alolite-core-{short}"))
        }
    }
}

/// Exclusive single-owner lock per `data_dir` across both processes and in-process threads.
pub struct CoreOwnerLock {
    lock_key: PathBuf,
    file: Option<std::fs::File>,
}

impl CoreOwnerLock {
    /// Attempts a non-blocking exclusive owner lock for `paths.data_dir()`.
    /// Returns `Ok(None)` if another owner already holds the lock.
    pub fn try_acquire(paths: &AppPaths) -> Result<Option<Self>> {
        ensure_private_dir(paths.data_dir())?;
        let lock_path = paths.core_owner_lock_file();
        if let Ok(meta) = std::fs::symlink_metadata(&lock_path) {
            if meta.file_type().is_symlink() || !meta.is_file() {
                anyhow::bail!(
                    "refusing to open symlink or non-file owner lock {}",
                    lock_path.display()
                );
            }
        }
        let lock_key = canonical_or_owned(paths.data_dir()).join("core-owner.lock");

        {
            let mut guard = in_process_locks()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.contains(&lock_key) {
                return Ok(None);
            }
            guard.insert(lock_key.clone());
        }

        let mut opts = std::fs::OpenOptions::new();
        opts.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let file = match opts.open(&lock_path) {
            Ok(f) => f,
            Err(err) => {
                Self::release_in_process_key(&lock_key);
                return Err(err).with_context(|| {
                    format!("failed to open owner lock file {}", lock_path.display())
                });
            }
        };

        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let path_meta = match std::fs::symlink_metadata(&lock_path) {
                Ok(m) => m,
                Err(err) => {
                    drop(file);
                    Self::release_in_process_key(&lock_key);
                    return Err(err).with_context(|| {
                        format!("failed to stat owner lock {}", lock_path.display())
                    });
                }
            };
            let fd_meta = match file.metadata() {
                Ok(m) => m,
                Err(err) => {
                    drop(file);
                    Self::release_in_process_key(&lock_key);
                    return Err(err).with_context(|| {
                        format!("failed to inspect owner lock fd {}", lock_path.display())
                    });
                }
            };
            if path_meta.file_type().is_symlink()
                || !fd_meta.is_file()
                || path_meta.ino() != fd_meta.ino()
            {
                drop(file);
                Self::release_in_process_key(&lock_key);
                anyhow::bail!(
                    "owner lock path changed or is a symlink: {}",
                    lock_path.display()
                );
            }
            if let Err(err) = file.set_permissions(std::fs::Permissions::from_mode(0o600)) {
                drop(file);
                Self::release_in_process_key(&lock_key);
                return Err(err).with_context(|| {
                    format!(
                        "failed to enforce 0600 permissions on {}",
                        lock_path.display()
                    )
                });
            }
        }

        match file.try_lock() {
            Ok(()) => {
                let mut f = file;
                if let Err(err) = f.set_len(0).and_then(|()| {
                    writeln!(f, "pid={}", std::process::id())?;
                    f.flush()
                }) {
                    logger::log_tag(
                        "ipc",
                        LogLevel::Debug,
                        &format!("failed to write owner lock metadata: {err}"),
                    );
                }
                Ok(Some(Self {
                    lock_key,
                    file: Some(f),
                }))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                drop(file);
                Self::release_in_process_key(&lock_key);
                Ok(None)
            }
            Err(std::fs::TryLockError::Error(err)) => {
                drop(file);
                Self::release_in_process_key(&lock_key);
                Err(err).with_context(|| {
                    format!("failed to acquire owner lock on {}", lock_path.display())
                })
            }
        }
    }

    fn release_in_process_key(key: &Path) {
        let mut guard = in_process_locks()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.remove(key);
    }
}

impl Drop for CoreOwnerLock {
    fn drop(&mut self) {
        // Close the OS file lock handle BEFORE releasing the in-process key so concurrent threads
        // never observe the key released while flock/LockFileEx is still active.
        drop(self.file.take());
        Self::release_in_process_key(&self.lock_key);
    }
}

/// OS-local JSON-RPC IPC server bound exclusively by the elected `CoreEngine` owner.
pub struct LocalIpcServer {
    endpoint: IpcEndpoint,
    engine: Arc<CoreEngine>,
    _owner_lock: CoreOwnerLock,
    shutdown_tx: Option<oneshot::Sender<()>>,
    accept_task: Option<JoinHandle<()>>,
}

impl LocalIpcServer {
    #[must_use]
    pub fn endpoint(&self) -> &IpcEndpoint {
        &self.endpoint
    }

    #[must_use]
    pub fn engine(&self) -> &Arc<CoreEngine> {
        &self.engine
    }

    /// Tries to elect this process as the `data_dir` owner and bind the local IPC endpoint.
    /// Returns `Ok(None)` if another active owner already holds the lock.
    pub fn try_bind(paths: &AppPaths, engine: Arc<CoreEngine>) -> Result<Option<Self>> {
        let Some(owner_lock) = CoreOwnerLock::try_acquire(paths)? else {
            return Ok(None);
        };
        let endpoint = IpcEndpoint::for_paths(paths);
        Self::bind_with_lock(endpoint, owner_lock, engine).map(Some)
    }

    #[cfg(unix)]
    fn bind_with_lock(
        endpoint: IpcEndpoint,
        owner_lock: CoreOwnerLock,
        engine: Arc<CoreEngine>,
    ) -> Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        use tokio::net::UnixListener;

        let IpcEndpoint::UnixSocket(ref sock_path) = endpoint else {
            anyhow::bail!("unexpected IPC endpoint variant on Unix");
        };

        if let Some(parent) = sock_path.parent() {
            ensure_private_dir(parent)?;
        }

        // Holding `CoreOwnerLock` guarantees any pre-existing socket file is stale.
        match std::fs::symlink_metadata(sock_path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                anyhow::bail!(
                    "refusing to remove symlink at IPC socket {}",
                    sock_path.display()
                );
            }
            Ok(_) => {
                std::fs::remove_file(sock_path).with_context(|| {
                    format!("failed to remove stale IPC socket {}", sock_path.display())
                })?;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("failed to stat IPC socket {}", sock_path.display()));
            }
        }

        let listener = UnixListener::bind(sock_path)
            .with_context(|| format!("failed to bind Unix IPC socket {}", sock_path.display()))?;
        let sock_meta = std::fs::symlink_metadata(sock_path)?;
        if sock_meta.file_type().is_symlink() {
            anyhow::bail!("IPC socket path became a symlink: {}", sock_path.display());
        }
        std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600)).with_context(
            || {
                format!(
                    "failed to enforce 0600 permissions on IPC socket {}",
                    sock_path.display()
                )
            },
        )?;

        let engine_for_accept = Arc::clone(&engine);
        let client_slots = Arc::new(Semaphore::new(MAX_LOCAL_IPC_CLIENTS));
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let accept_task = tokio::spawn(async move {
            let mut client_tasks = JoinSet::new();
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    Some(_res) = client_tasks.join_next(), if !client_tasks.is_empty() => {}
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _addr)) => {
                                let Ok(permit) = Arc::clone(&client_slots).try_acquire_owned() else {
                                    logger::log_tag(
                                        "ipc",
                                        LogLevel::Warn,
                                        "Unix IPC client limit reached; dropping connection",
                                    );
                                    drop(stream);
                                    continue;
                                };
                                let eng = Arc::clone(&engine_for_accept);
                                client_tasks.spawn(async move {
                                    let _permit = permit;
                                    let (reader, writer) = tokio::io::split(stream);
                                    if let Err(err) = serve_mcp_io(eng, reader, writer).await {
                                        logger::log_tag(
                                            "ipc",
                                            LogLevel::Debug,
                                            &format!("Unix IPC client session ended: {err}"),
                                        );
                                    }
                                });
                            }
                            Err(err) => {
                                logger::log_tag(
                                    "ipc",
                                    LogLevel::Warn,
                                    &format!("Unix IPC accept error: {err}"),
                                );
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                        }
                    }
                }
            }
            client_tasks.abort_all();
            while client_tasks.join_next().await.is_some() {}
        });

        Ok(Self {
            endpoint,
            engine,
            _owner_lock: owner_lock,
            shutdown_tx: Some(shutdown_tx),
            accept_task: Some(accept_task),
        })
    }

    #[cfg(windows)]
    fn bind_with_lock(
        endpoint: IpcEndpoint,
        owner_lock: CoreOwnerLock,
        engine: Arc<CoreEngine>,
    ) -> Result<Self> {
        use tokio::net::windows::named_pipe::ServerOptions;

        let IpcEndpoint::WindowsNamedPipe(ref pipe_name) = endpoint else {
            anyhow::bail!("unexpected IPC endpoint variant on Windows");
        };

        let first_server = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(pipe_name)
            .with_context(|| format!("failed to bind Windows named pipe {pipe_name}"))?;

        let pipe_name_owned = pipe_name.clone();
        let engine_for_accept = Arc::clone(&engine);
        let client_slots = Arc::new(Semaphore::new(MAX_LOCAL_IPC_CLIENTS));
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let accept_task = tokio::spawn(async move {
            let mut client_tasks = JoinSet::new();
            let mut current = first_server;
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    Some(_res) = client_tasks.join_next(), if !client_tasks.is_empty() => {}
                    res = current.connect() => {
                        match res {
                            Ok(()) => {
                                let next = match ServerOptions::new()
                                    .reject_remote_clients(true)
                                    .create(&pipe_name_owned)
                                {
                                    Ok(next) => next,
                                    Err(err) => {
                                        logger::log_tag(
                                            "ipc",
                                            LogLevel::Warn,
                                            &format!("failed to create next named pipe instance: {err}"),
                                        );
                                        break;
                                    }
                                };
                                let connected = std::mem::replace(&mut current, next);
                                let Ok(permit) = Arc::clone(&client_slots).try_acquire_owned() else {
                                    logger::log_tag(
                                        "ipc",
                                        LogLevel::Warn,
                                        "Windows named pipe client limit reached; dropping connection",
                                    );
                                    drop(connected);
                                    continue;
                                };
                                let eng = Arc::clone(&engine_for_accept);
                                client_tasks.spawn(async move {
                                    let _permit = permit;
                                    let (reader, writer) = tokio::io::split(connected);
                                    if let Err(err) = serve_mcp_io(eng, reader, writer).await {
                                        logger::log_tag(
                                            "ipc",
                                            LogLevel::Debug,
                                            &format!("Windows named pipe session ended: {err}"),
                                        );
                                    }
                                });
                            }
                            Err(err) => {
                                logger::log_tag(
                                    "ipc",
                                    LogLevel::Warn,
                                    &format!("Windows named pipe connect error: {err}"),
                                );
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                        }
                    }
                }
            }
            client_tasks.abort_all();
            while client_tasks.join_next().await.is_some() {}
        });

        Ok(Self {
            endpoint,
            engine,
            _owner_lock: owner_lock,
            shutdown_tx: Some(shutdown_tx),
            accept_task: Some(accept_task),
        })
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "shutdown receiver may already be dropped"
            )]
            let _ = tx.send(());
        }
        if let Some(task) = self.accept_task.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "awaiting accept loop shutdown"
            )]
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
        self.cleanup_socket();
    }

    fn cleanup_socket(&self) {
        if let IpcEndpoint::UnixSocket(ref sock_path) = self.endpoint {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort Unix socket cleanup on Drop/shutdown"
            )]
            let _ = std::fs::remove_file(sock_path);
        }
    }
}

impl Drop for LocalIpcServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "shutdown receiver may already be dropped"
            )]
            let _ = tx.send(());
        }
        if let Some(task) = self.accept_task.take() {
            task.abort();
        }
        self.cleanup_socket();
    }
}

/// Client bridge connecting to an active `LocalIpcServer` for a given `AppPaths`.
pub struct LocalIpcClient {
    #[cfg(unix)]
    reader: BufReader<tokio::io::ReadHalf<tokio::net::UnixStream>>,
    #[cfg(unix)]
    writer: tokio::io::WriteHalf<tokio::net::UnixStream>,
    #[cfg(windows)]
    reader: BufReader<tokio::io::ReadHalf<tokio::net::windows::named_pipe::NamedPipeClient>>,
    #[cfg(windows)]
    writer: tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>,
}

impl LocalIpcClient {
    pub async fn connect(paths: &AppPaths) -> Result<Self> {
        let endpoint = IpcEndpoint::for_paths(paths);
        #[cfg(unix)]
        {
            let IpcEndpoint::UnixSocket(sock_path) = endpoint else {
                anyhow::bail!("unexpected IPC endpoint variant on Unix");
            };
            let stream = tokio::net::UnixStream::connect(&sock_path)
                .await
                .with_context(|| {
                    format!(
                        "failed to connect to Unix IPC socket {}",
                        sock_path.display()
                    )
                })?;
            let (read_half, write_half) = tokio::io::split(stream);
            Ok(Self {
                reader: BufReader::new(read_half),
                writer: write_half,
            })
        }
        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ClientOptions;

            let IpcEndpoint::WindowsNamedPipe(pipe_name) = endpoint else {
                anyhow::bail!("unexpected IPC endpoint variant on Windows");
            };
            const ERROR_PIPE_BUSY: i32 = 231;
            let deadline = Instant::now() + PIPE_BUSY_TIMEOUT;
            let client = loop {
                match ClientOptions::new().open(&pipe_name) {
                    Ok(c) => break c,
                    Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                        if Instant::now() >= deadline {
                            anyhow::bail!(
                                "timed out waiting for busy Windows named pipe {pipe_name}"
                            );
                        }
                        tokio::time::sleep(Duration::from_millis(15)).await;
                    }
                    Err(err) => {
                        return Err(err).with_context(|| {
                            format!("failed to connect to Windows named pipe {pipe_name}")
                        });
                    }
                }
            };
            let (read_half, write_half) = tokio::io::split(client);
            Ok(Self {
                reader: BufReader::new(read_half),
                writer: write_half,
            })
        }
    }

    pub async fn request(&mut self, req: &serde_json::Value) -> Result<serde_json::Value> {
        let mut line = serde_json::to_string(req)?;
        line.push('\n');
        self.writer.write_all(line.as_bytes()).await?;
        self.writer.flush().await?;

        let mut resp = String::new();
        let n = read_bounded_line(&mut self.reader, &mut resp, MAX_IPC_LINE_BYTES).await?;
        if n == 0 {
            anyhow::bail!("local IPC server closed connection before responding");
        }
        let parsed: serde_json::Value = serde_json::from_str(resp.trim())
            .context("invalid JSON-RPC response from local IPC server")?;
        Ok(parsed)
    }

    /// Forwards newline-delimited JSON-RPC traffic concurrently between stdio and the local IPC owner.
    pub async fn forward_io<R, W>(self, stdin: R, mut stdout: W) -> Result<()>
    where
        R: tokio::io::AsyncRead + Unpin,
        W: tokio::io::AsyncWrite + Unpin,
    {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let Self {
            mut reader,
            mut writer,
        } = self;
        let pending_responses = Arc::new(AtomicUsize::new(0));
        let stdin_done = Arc::new(AtomicBool::new(false));
        let drain_notify = Arc::new(tokio::sync::Notify::new());

        let in_to_ipc = async {
            let mut in_reader = BufReader::new(stdin);
            let mut in_line = String::new();
            loop {
                in_line.clear();
                let n = read_bounded_line(&mut in_reader, &mut in_line, MAX_IPC_LINE_BYTES).await?;
                if n == 0 {
                    writer.shutdown().await?;
                    stdin_done.store(true, Ordering::Release);
                    drain_notify.notify_waiters();
                    return Ok::<(), anyhow::Error>(());
                }
                if in_line.trim().is_empty() {
                    continue;
                }
                if expects_jsonrpc_response(&in_line) {
                    pending_responses.fetch_add(1, Ordering::AcqRel);
                }
                writer.write_all(in_line.as_bytes()).await?;
                writer.flush().await?;
            }
        };

        let ipc_to_out = async {
            let mut out_line = String::new();
            loop {
                if cfg!(windows)
                    && stdin_done.load(Ordering::Acquire)
                    && pending_responses.load(Ordering::Acquire) == 0
                {
                    stdout.flush().await?;
                    return Ok::<(), anyhow::Error>(());
                }
                out_line.clear();
                let m = if cfg!(windows) {
                    tokio::select! {
                        res = read_bounded_line(&mut reader, &mut out_line, MAX_IPC_LINE_BYTES) => res?,
                        () = drain_notify.notified() => {
                            if stdin_done.load(Ordering::Acquire)
                                && pending_responses.load(Ordering::Acquire) == 0
                            {
                                stdout.flush().await?;
                                return Ok::<(), anyhow::Error>(());
                            }
                            continue;
                        }
                    }
                } else {
                    read_bounded_line(&mut reader, &mut out_line, MAX_IPC_LINE_BYTES).await?
                };
                if m == 0 {
                    stdout.flush().await?;
                    return Ok::<(), anyhow::Error>(());
                }
                stdout.write_all(out_line.as_bytes()).await?;
                stdout.flush().await?;
                if pending_responses.load(Ordering::Acquire) > 0 {
                    pending_responses.fetch_sub(1, Ordering::AcqRel);
                }
                drain_notify.notify_waiters();
            }
        };

        tokio::try_join!(in_to_ipc, ipc_to_out)?;
        Ok(())
    }

    /// Forwards newline-delimited JSON-RPC traffic concurrently between process stdio and IPC.
    pub async fn forward_stdio(self) -> Result<()> {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let Self {
            mut reader,
            mut writer,
        } = self;
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(32);
        let pending_responses = Arc::new(AtomicUsize::new(0));
        let stdin_done = Arc::new(AtomicBool::new(false));
        let drain_notify = Arc::new(tokio::sync::Notify::new());

        let stdin_reader = tokio::task::spawn_blocking(move || -> Result<()> {
            let mut stdin = std::io::stdin().lock();
            let mut line = String::new();
            loop {
                line.clear();
                let n = std::io::BufRead::read_line(&mut stdin, &mut line)?;
                if n == 0 {
                    break;
                }
                if line.len() > MAX_IPC_LINE_BYTES {
                    anyhow::bail!(
                        "stdin line exceeded maximum length of {MAX_IPC_LINE_BYTES} bytes"
                    );
                }
                if line.trim().is_empty() {
                    continue;
                }
                if tx.blocking_send(line.clone()).is_err() {
                    break;
                }
            }
            Ok(())
        });

        let in_to_ipc = async {
            while let Some(line) = rx.recv().await {
                if expects_jsonrpc_response(&line) {
                    pending_responses.fetch_add(1, Ordering::AcqRel);
                }
                writer.write_all(line.as_bytes()).await?;
                writer.flush().await?;
            }
            writer.shutdown().await?;
            stdin_done.store(true, Ordering::Release);
            drain_notify.notify_waiters();
            Ok::<(), anyhow::Error>(())
        };

        let ipc_to_out = async {
            let mut out_line = String::new();
            loop {
                if cfg!(windows)
                    && stdin_done.load(Ordering::Acquire)
                    && pending_responses.load(Ordering::Acquire) == 0
                {
                    break;
                }
                out_line.clear();
                let m = if cfg!(windows) {
                    tokio::select! {
                        res = read_bounded_line(&mut reader, &mut out_line, MAX_IPC_LINE_BYTES) => res?,
                        () = drain_notify.notified() => {
                            if stdin_done.load(Ordering::Acquire)
                                && pending_responses.load(Ordering::Acquire) == 0
                            {
                                break;
                            }
                            continue;
                        }
                    }
                } else {
                    read_bounded_line(&mut reader, &mut out_line, MAX_IPC_LINE_BYTES).await?
                };
                if m == 0 {
                    break;
                }
                let chunk = out_line.clone();
                tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                    let mut stdout = std::io::stdout().lock();
                    stdout.write_all(chunk.as_bytes())?;
                    stdout.flush()
                })
                .await??;
                if pending_responses.load(Ordering::Acquire) > 0 {
                    pending_responses.fetch_sub(1, Ordering::AcqRel);
                }
                drain_notify.notify_waiters();
            }
            Ok::<(), anyhow::Error>(())
        };

        let (_, (), ()) = tokio::try_join!(async { stdin_reader.await? }, in_to_ipc, ipc_to_out)?;
        Ok(())
    }
}

fn expects_jsonrpc_response(line: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        return true;
    };
    !(val.get("method").is_some() && val.get("id").is_none_or(serde_json::Value::is_null))
}

async fn read_bounded_line<R>(reader: &mut R, buf: &mut String, max_bytes: usize) -> Result<usize>
where
    R: AsyncBufReadExt + Unpin,
{
    let mut limited = reader.take(max_bytes as u64 + 1);
    let n = limited.read_line(buf).await?;
    if n > max_bytes {
        anyhow::bail!("IPC line exceeded maximum length of {max_bytes} bytes");
    }
    Ok(n)
}

pub enum OwnerOrClient {
    Owner(LocalIpcServer),
    Client(LocalIpcClient),
}

/// Elects this process as the single `CoreEngine` owner for `paths`, or attaches as a client
/// to the already-running owner over OS-local IPC.
pub async fn elect_owner_or_attach<F>(paths: &AppPaths, build_engine: F) -> Result<OwnerOrClient>
where
    F: FnOnce() -> Result<Arc<CoreEngine>>,
{
    let mut build_opt = Some(build_engine);
    let deadline = Instant::now() + ATTACH_RETRY_TOTAL;

    loop {
        if let Some(lock) = CoreOwnerLock::try_acquire(paths)? {
            let builder = build_opt
                .take()
                .context("build_engine already consumed during owner election")?;
            let engine = builder()?;
            let endpoint = IpcEndpoint::for_paths(paths);
            let server = LocalIpcServer::bind_with_lock(endpoint, lock, engine)?;
            return Ok(OwnerOrClient::Owner(server));
        }

        match LocalIpcClient::connect(paths).await {
            Ok(client) => return Ok(OwnerOrClient::Client(client)),
            Err(err) => {
                if Instant::now() >= deadline {
                    return Err(err);
                }
                tokio::time::sleep(ATTACH_RETRY_INTERVAL).await;
            }
        }
    }
}

async fn prepare_headless_owner(engine: &Arc<CoreEngine>) {
    if let Err(e) = engine.migrate_all_history_dbs().await {
        logger::log_tag(
            "store",
            LogLevel::Warn,
            &format!("failed to migrate plaintext history DBs to SQLCipher: {e}"),
        );
    }
    engine.start_background_loops(None);
}

async fn shutdown_headless_owner(server: LocalIpcServer, engine: &CoreEngine) {
    server.shutdown().await;
    engine.shutdown(HEADLESS_ENGINE_SHUTDOWN_TIMEOUT).await;
}

/// Runs MCP over stdio by attaching to a running `CoreEngine` owner or hosting a headless owner
/// with background sync loops enabled until stdin closes.
pub async fn run_mcp_stdio_with_election<F>(paths: &AppPaths, build_engine: F) -> Result<()>
where
    F: FnOnce() -> Result<Arc<CoreEngine>>,
{
    match elect_owner_or_attach(paths, build_engine).await? {
        OwnerOrClient::Owner(server) => {
            let engine = Arc::clone(server.engine());
            prepare_headless_owner(&engine).await;
            let res = run_mcp_stdio_server(Arc::clone(&engine)).await;
            shutdown_headless_owner(server, &engine).await;
            res
        }
        OwnerOrClient::Client(client) => client.forward_stdio().await,
    }
}

/// Runs MCP over arbitrary async streams using the same owner-election and headless-sync lifecycle
/// as `run_mcp_stdio_with_election`.
pub async fn run_mcp_io_with_election<F, R, W>(
    paths: &AppPaths,
    build_engine: F,
    reader: R,
    writer: W,
) -> Result<()>
where
    F: FnOnce() -> Result<Arc<CoreEngine>>,
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    match elect_owner_or_attach(paths, build_engine).await? {
        OwnerOrClient::Owner(server) => {
            let engine = Arc::clone(server.engine());
            prepare_headless_owner(&engine).await;
            let res = serve_mcp_io(Arc::clone(&engine), reader, writer).await;
            shutdown_headless_owner(server, &engine).await;
            res
        }
        OwnerOrClient::Client(client) => client.forward_io(reader, writer).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_or_owned_falls_back_cleanly_for_missing_paths() {
        let p = PathBuf::from("/nonexistent/alolite/ipc/test-path");
        assert_eq!(canonical_or_owned(&p), p);
    }

    #[tokio::test]
    async fn read_bounded_line_rejects_oversized_lines() {
        let payload = "x".repeat(64);
        let mut reader = BufReader::new(payload.as_bytes());
        let mut out = String::new();
        let err = read_bounded_line(&mut reader, &mut out, 32)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("exceeded maximum length"));
    }
}
