use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::common::data_dir::AppPaths;
use crate::core::CoreEngine;
use crate::logger::{self, LogLevel};
use crate::mcp::serve_mcp_io;

fn in_process_locks() -> &'static Mutex<HashSet<PathBuf>> {
    static LOCKS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn canonical_or_owned(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_err| path.to_path_buf())
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("failed to create IPC data directory {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("failed to enforce 0700 permissions on {}", dir.display()))?;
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
                crate::common::hex_lower(&Sha256::digest(canonical.to_string_lossy().as_bytes()));
            let short = hash.get(..24).unwrap_or("000000000000000000000000");
            Self::WindowsNamedPipe(format!(r"\\.\pipe\alolite-core-{short}"))
        }
    }
}

/// Exclusive single-owner lock per `data_dir` across both processes and in-process threads.
pub struct CoreOwnerLock {
    lock_key: PathBuf,
    _file: std::fs::File,
}

impl CoreOwnerLock {
    /// Attempts a non-blocking exclusive owner lock for `paths.data_dir()`.
    /// Returns `Ok(None)` if another owner already holds the lock.
    pub fn try_acquire(paths: &AppPaths) -> Result<Option<Self>> {
        ensure_private_dir(paths.data_dir())?;
        let lock_path = paths.core_owner_lock_file();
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
            use std::os::unix::fs::PermissionsExt;
            if let Err(err) =
                std::fs::set_permissions(&lock_path, std::fs::Permissions::from_mode(0o600))
            {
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
                Ok(Some(Self { lock_key, _file: f }))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                Self::release_in_process_key(&lock_key);
                Ok(None)
            }
            Err(std::fs::TryLockError::Error(err)) => {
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
        Self::release_in_process_key(&self.lock_key);
    }
}

/// OS-local JSON-RPC IPC server bound exclusively by the elected `CoreEngine` owner.
pub struct LocalIpcServer {
    endpoint: IpcEndpoint,
    _owner_lock: CoreOwnerLock,
    shutdown_tx: Option<oneshot::Sender<()>>,
    accept_task: Option<JoinHandle<()>>,
}

impl LocalIpcServer {
    #[must_use]
    pub fn endpoint(&self) -> &IpcEndpoint {
        &self.endpoint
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
        match std::fs::remove_file(sock_path) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("failed to remove stale IPC socket {}", sock_path.display())
                });
            }
        }

        let listener = UnixListener::bind(sock_path)
            .with_context(|| format!("failed to bind Unix IPC socket {}", sock_path.display()))?;
        std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600)).with_context(
            || {
                format!(
                    "failed to enforce 0600 permissions on IPC socket {}",
                    sock_path.display()
                )
            },
        )?;

        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let accept_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _addr)) => {
                                let eng = Arc::clone(&engine);
                                tokio::spawn(async move {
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
        });

        Ok(Self {
            endpoint,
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
            .create(pipe_name)
            .with_context(|| format!("failed to bind Windows named pipe {pipe_name}"))?;

        let pipe_name_owned = pipe_name.clone();
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let accept_task = tokio::spawn(async move {
            let mut current = first_server;
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    res = current.connect() => {
                        match res {
                            Ok(()) => {
                                let connected = current;
                                let eng = Arc::clone(&engine);
                                tokio::spawn(async move {
                                    let (reader, writer) = tokio::io::split(connected);
                                    if let Err(err) = serve_mcp_io(eng, reader, writer).await {
                                        logger::log_tag(
                                            "ipc",
                                            LogLevel::Debug,
                                            &format!("Windows named pipe session ended: {err}"),
                                        );
                                    }
                                });
                                match ServerOptions::new().create(&pipe_name_owned) {
                                    Ok(next) => current = next,
                                    Err(err) => {
                                        logger::log_tag(
                                            "ipc",
                                            LogLevel::Warn,
                                            &format!("failed to create next named pipe instance: {err}"),
                                        );
                                        break;
                                    }
                                }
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
        });

        Ok(Self {
            endpoint,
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
            task.abort();
            #[allow(
                clippy::let_underscore_must_use,
                reason = "aborting accept loop on explicit shutdown"
            )]
            let _ = task.await;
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
            let client = loop {
                match ClientOptions::new().open(&pipe_name) {
                    Ok(c) => break c,
                    Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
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
        let n = self.reader.read_line(&mut resp).await?;
        if n == 0 {
            anyhow::bail!("local IPC server closed connection before responding");
        }
        let parsed: serde_json::Value = serde_json::from_str(resp.trim())
            .context("invalid JSON-RPC response from local IPC server")?;
        Ok(parsed)
    }

    /// Forwards newline-delimited JSON-RPC traffic between stdio and the local IPC owner.
    pub async fn forward_io<R, W>(mut self, mut stdin: R, mut stdout: W) -> Result<()>
    where
        R: tokio::io::AsyncRead + Unpin,
        W: tokio::io::AsyncWrite + Unpin,
    {
        let mut in_reader = BufReader::new(&mut stdin);
        let mut in_line = String::new();
        let mut out_line = String::new();

        loop {
            in_line.clear();
            let n = in_reader.read_line(&mut in_line).await?;
            if n == 0 {
                break;
            }
            if in_line.trim().is_empty() {
                continue;
            }
            self.writer.write_all(in_line.as_bytes()).await?;
            self.writer.flush().await?;

            out_line.clear();
            let m = self.reader.read_line(&mut out_line).await?;
            if m == 0 {
                break;
            }
            stdout.write_all(out_line.as_bytes()).await?;
            stdout.flush().await?;
        }
        Ok(())
    }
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
    if let Some(lock) = CoreOwnerLock::try_acquire(paths)? {
        let engine = build_engine()?;
        let endpoint = IpcEndpoint::for_paths(paths);
        let server = LocalIpcServer::bind_with_lock(endpoint, lock, engine)?;
        return Ok(OwnerOrClient::Owner(server));
    }

    let mut last_err = None;
    for _ in 0..20 {
        match LocalIpcClient::connect(paths).await {
            Ok(client) => return Ok(OwnerOrClient::Client(client)),
            Err(err) => {
                last_err = Some(err);
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("failed to attach to local CoreEngine IPC")))
}
