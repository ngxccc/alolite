mod lock;

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, Notify, Semaphore};
use tokio::task::{JoinHandle, JoinSet};

use crate::jsonrpc::{
    check_read_only_line, expects_jsonrpc_response, read_bounded_line, read_bounded_line_raw,
    read_bounded_line_sync, run_mcp_stdio_server_with_mode, ReadOnlyLineDecision,
    MAX_IPC_LINE_BYTES,
};
use crate::serve_mcp_io;
use alolite_common::data_dir::AppPaths;
use alolite_common::logger::{self, LogLevel};
use alolite_core::CoreEngine;

pub use lock::{CoreOwnerLock, IpcEndpoint};

const MAX_LOCAL_IPC_CLIENTS: usize = 64;
const ATTACH_RETRY_TOTAL: Duration = Duration::from_secs(3);
const HEADLESS_ENGINE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
const ATTACH_RETRY_INTERVAL: Duration = Duration::from_millis(25);
#[cfg(windows)]
const PIPE_BUSY_TIMEOUT: Duration = Duration::from_secs(2);

enum AcceptOutcome<S> {
    Connected(S),
    TransientError(std::io::Error),
    #[cfg(windows)]
    FatalError(std::io::Error),
}

#[cfg(unix)]
fn current_euid() -> u32 {
    extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: POSIX `geteuid()` takes no arguments, has no side effects, and cannot fail.
    unsafe { geteuid() }
}

#[cfg(unix)]
fn verify_peer_uid(peer_uid: u32, expected_uid: u32) -> std::io::Result<()> {
    if peer_uid != expected_uid {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("rejected Unix IPC peer with uid {peer_uid} (expected uid {expected_uid})"),
        ));
    }
    Ok(())
}

#[cfg(unix)]
struct PlatformListener {
    listener: tokio::net::UnixListener,
}

#[cfg(unix)]
impl PlatformListener {
    const LABEL: &'static str = "Unix IPC";

    fn bind(endpoint: &IpcEndpoint) -> Result<Self> {
        use std::io::ErrorKind;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        use tokio::net::UnixListener;

        let IpcEndpoint::UnixSocket(ref sock_path) = endpoint else {
            anyhow::bail!("unexpected IPC endpoint variant on Unix");
        };

        let expected_uid = current_euid();
        if let Some(parent) = sock_path.parent() {
            lock::ensure_private_dir(parent)?;
            let parent_meta = std::fs::symlink_metadata(parent).with_context(|| {
                format!("failed to stat IPC socket directory {}", parent.display())
            })?;
            if parent_meta.uid() != expected_uid {
                anyhow::bail!(
                    "IPC socket directory {} is owned by uid {} (expected {})",
                    parent.display(),
                    parent_meta.uid(),
                    expected_uid
                );
            }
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

        Ok(Self { listener })
    }

    async fn accept(&mut self) -> AcceptOutcome<tokio::net::UnixStream> {
        match self.listener.accept().await {
            Ok((stream, _addr)) => match stream.peer_cred() {
                Ok(cred) => match verify_peer_uid(cred.uid(), current_euid()) {
                    Ok(()) => AcceptOutcome::Connected(stream),
                    Err(err) => {
                        drop(stream);
                        AcceptOutcome::TransientError(err)
                    }
                },
                Err(err) => {
                    drop(stream);
                    AcceptOutcome::TransientError(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!("failed to read Unix IPC peer credentials: {err}"),
                    ))
                }
            },
            Err(err) => AcceptOutcome::TransientError(err),
        }
    }
}

#[cfg(windows)]
struct PlatformListener {
    pipe_name: String,
    current: tokio::net::windows::named_pipe::NamedPipeServer,
}

#[cfg(windows)]
impl PlatformListener {
    const LABEL: &'static str = "Windows named pipe";

    fn create_owner_only_pipe(
        pipe_name: &str,
        first_instance: bool,
    ) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
        use tokio::net::windows::named_pipe::ServerOptions;
        use windows::core::w;
        use windows::Win32::Foundation::{LocalFree, HLOCAL};
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

        // Protected owner-only + SYSTEM DACL prevents other local users from connecting or squatting.
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: SDDL literal is NUL-terminated UTF-16; `sd` is freed via `LocalFree` below.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;OW)(A;;GA;;;SY)"),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.to_string())
            })?;
        }
        struct SdGuard(PSECURITY_DESCRIPTOR);
        impl Drop for SdGuard {
            fn drop(&mut self) {
                if !self.0 .0.is_null() {
                    // SAFETY: `sd.0` was allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
                    unsafe {
                        let _ = LocalFree(Some(HLOCAL(self.0 .0)));
                    }
                }
            }
        }
        let _guard = SdGuard(sd);
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let mut opts = ServerOptions::new();
        if first_instance {
            opts.first_pipe_instance(true);
        }
        opts.reject_remote_clients(true);
        // SAFETY: `sa` and its security descriptor remain valid for the duration of the syscall.
        unsafe {
            opts.create_with_security_attributes_raw(
                pipe_name,
                (&mut sa as *mut SECURITY_ATTRIBUTES).cast(),
            )
        }
    }

    fn bind(endpoint: &IpcEndpoint) -> Result<Self> {
        let IpcEndpoint::WindowsNamedPipe(ref pipe_name) = endpoint else {
            anyhow::bail!("unexpected IPC endpoint variant on Windows");
        };

        let first_server = Self::create_owner_only_pipe(pipe_name, true)
            .with_context(|| format!("failed to bind Windows named pipe {pipe_name}"))?;

        Ok(Self {
            pipe_name: pipe_name.clone(),
            current: first_server,
        })
    }

    async fn accept(&mut self) -> AcceptOutcome<tokio::net::windows::named_pipe::NamedPipeServer> {
        match self.current.connect().await {
            Ok(()) => match Self::create_owner_only_pipe(&self.pipe_name, false) {
                Ok(next) => {
                    let connected = std::mem::replace(&mut self.current, next);
                    AcceptOutcome::Connected(connected)
                }
                Err(err) => AcceptOutcome::FatalError(err),
            },
            Err(err) => AcceptOutcome::TransientError(err),
        }
    }
}

fn spawn_accept_loop(
    mut listener: PlatformListener,
    engine: Arc<CoreEngine>,
    mut shutdown_rx: oneshot::Receiver<()>,
) -> JoinHandle<()> {
    let client_slots = Arc::new(Semaphore::new(MAX_LOCAL_IPC_CLIENTS));
    tokio::spawn(async move {
        let mut client_tasks = JoinSet::new();
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                Some(_res) = client_tasks.join_next(), if !client_tasks.is_empty() => {}
                outcome = listener.accept() => {
                    match outcome {
                        AcceptOutcome::Connected(stream) => {
                            let Ok(permit) = Arc::clone(&client_slots).try_acquire_owned() else {
                                logger::log_tag(
                                    "ipc",
                                    LogLevel::Warn,
                                    &format!("{} client limit reached; dropping connection", PlatformListener::LABEL),
                                );
                                drop(stream);
                                continue;
                            };
                            let eng = Arc::clone(&engine);
                            client_tasks.spawn(async move {
                                let _permit = permit;
                                let (reader, writer) = tokio::io::split(stream);
                                if let Err(err) = serve_mcp_io(eng, reader, writer).await {
                                    logger::log_tag(
                                        "ipc",
                                        LogLevel::Debug,
                                        &format!("{} client session ended: {err}", PlatformListener::LABEL),
                                    );
                                }
                            });
                        }
                        AcceptOutcome::TransientError(err) => {
                            logger::log_tag(
                                "ipc",
                                LogLevel::Warn,
                                &format!("{} accept error: {err}", PlatformListener::LABEL),
                            );
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                        #[cfg(windows)]
                        AcceptOutcome::FatalError(err) => {
                            logger::log_tag(
                                "ipc",
                                LogLevel::Warn,
                                &format!("{} fatal listener error: {err}", PlatformListener::LABEL),
                            );
                            break;
                        }
                    }
                }
            }
        }
        client_tasks.abort_all();
        while client_tasks.join_next().await.is_some() {}
    })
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

    fn bind_with_lock(
        endpoint: IpcEndpoint,
        owner_lock: CoreOwnerLock,
        engine: Arc<CoreEngine>,
    ) -> Result<Self> {
        let listener = PlatformListener::bind(&endpoint)?;
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let accept_task = spawn_accept_loop(listener, Arc::clone(&engine), shutdown_rx);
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

enum ForwardOutput<W> {
    Stream(W),
    Stdout,
}

impl<W: AsyncWrite + Unpin> ForwardOutput<W> {
    async fn write_chunk(&mut self, chunk: String) -> Result<()> {
        match self {
            Self::Stream(out) => {
                out.write_all(chunk.as_bytes()).await?;
                out.flush().await?;
                Ok(())
            }
            Self::Stdout => {
                tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                    let mut stdout = std::io::stdout().lock();
                    stdout.write_all(chunk.as_bytes())?;
                    stdout.flush()
                })
                .await??;
                Ok(())
            }
        }
    }

    async fn flush(&mut self) -> Result<()> {
        if let Self::Stream(out) = self {
            out.flush().await?;
        }
        Ok(())
    }
}

async fn forward_channels<R, W, O>(
    mut ipc_reader: BufReader<R>,
    mut ipc_writer: W,
    mut in_rx: mpsc::Receiver<Result<String>>,
    mut output: ForwardOutput<O>,
    drain_on_stdin_eof: bool,
    read_only: bool,
) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    O: AsyncWrite + Unpin,
{
    let pending_responses = Arc::new(AtomicUsize::new(0));
    let stdin_done = Arc::new(AtomicBool::new(false));
    let drain_notify = Arc::new(Notify::new());
    let (local_resp_tx, mut local_resp_rx) = mpsc::channel::<String>(32);

    let in_to_ipc = async {
        while let Some(item) = in_rx.recv().await {
            let line = item?;
            if line.trim().is_empty() {
                continue;
            }
            if read_only {
                match check_read_only_line(&line) {
                    ReadOnlyLineDecision::Forward => {}
                    ReadOnlyLineDecision::BlockWithResponse(resp) => {
                        if local_resp_tx.send(resp).await.is_err() {
                            break;
                        }
                        continue;
                    }
                    ReadOnlyLineDecision::BlockSilently => continue,
                }
            }
            if expects_jsonrpc_response(&line) {
                pending_responses.fetch_add(1, Ordering::AcqRel);
            }
            ipc_writer.write_all(line.as_bytes()).await?;
            ipc_writer.flush().await?;
        }
        drop(local_resp_tx);
        ipc_writer.shutdown().await?;
        stdin_done.store(true, Ordering::Release);
        // `notify_one` stores a permit so a wakeup between the flag check and `notified().await` is never lost.
        drain_notify.notify_one();
        Ok::<(), anyhow::Error>(())
    };

    let ipc_to_out = async {
        let mut raw_buf = Vec::new();
        let mut out_line = String::new();
        let mut local_rx_open = true;
        loop {
            while let Ok(local_line) = local_resp_rx.try_recv() {
                output.write_chunk(local_line).await?;
            }
            if drain_on_stdin_eof
                && raw_buf.is_empty()
                && stdin_done.load(Ordering::Acquire)
                && pending_responses.load(Ordering::Acquire) == 0
                && local_resp_rx.is_empty()
            {
                output.flush().await?;
                return Ok::<(), anyhow::Error>(());
            }
            out_line.clear();
            let m = if drain_on_stdin_eof {
                tokio::select! {
                    maybe_local = local_resp_rx.recv(), if local_rx_open => {
                        match maybe_local {
                            Some(local_line) => {
                                output.write_chunk(local_line).await?;
                            }
                            None => {
                                local_rx_open = false;
                            }
                        }
                        continue;
                    }
                    res = read_bounded_line_raw(&mut ipc_reader, &mut raw_buf, &mut out_line, MAX_IPC_LINE_BYTES) => res?,
                    () = drain_notify.notified() => {
                        while let Ok(local_line) = local_resp_rx.try_recv() {
                            output.write_chunk(local_line).await?;
                        }
                        if raw_buf.is_empty()
                            && stdin_done.load(Ordering::Acquire)
                            && pending_responses.load(Ordering::Acquire) == 0
                        {
                            output.flush().await?;
                            return Ok::<(), anyhow::Error>(());
                        }
                        continue;
                    }
                }
            } else {
                tokio::select! {
                    maybe_local = local_resp_rx.recv(), if local_rx_open => {
                        match maybe_local {
                            Some(local_line) => {
                                output.write_chunk(local_line).await?;
                            }
                            None => {
                                local_rx_open = false;
                            }
                        }
                        continue;
                    }
                    res = read_bounded_line_raw(
                        &mut ipc_reader,
                        &mut raw_buf,
                        &mut out_line,
                        MAX_IPC_LINE_BYTES,
                    ) => res?,
                }
            };
            if m == 0 {
                while let Ok(local_line) = local_resp_rx.try_recv() {
                    output.write_chunk(local_line).await?;
                }
                output.flush().await?;
                return Ok::<(), anyhow::Error>(());
            }
            output.write_chunk(std::mem::take(&mut out_line)).await?;
            if pending_responses.load(Ordering::Acquire) > 0 {
                pending_responses.fetch_sub(1, Ordering::AcqRel);
            }
        }
    };

    tokio::pin!(in_to_ipc);
    tokio::pin!(ipc_to_out);

    let mut in_done = false;
    loop {
        tokio::select! {
            res = &mut in_to_ipc, if !in_done => {
                res?;
                in_done = true;
            }
            res = &mut ipc_to_out => {
                return res;
            }
        }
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
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let Self { reader, writer } = self;
        let (tx, rx) = mpsc::channel::<Result<String>>(32);

        let producer = async move {
            let mut in_reader = BufReader::new(stdin);
            let mut line = String::new();
            loop {
                line.clear();
                match read_bounded_line(&mut in_reader, &mut line, MAX_IPC_LINE_BYTES).await {
                    Ok(0) => break,
                    Ok(_) => {
                        if tx.send(Ok(std::mem::take(&mut line))).await.is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "best-effort error propagation when consumer has already exited"
                        )]
                        let _ = tx.send(Err(err)).await;
                        break;
                    }
                }
            }
        };

        let forwarder = forward_channels(
            reader,
            writer,
            rx,
            ForwardOutput::Stream(&mut stdout),
            cfg!(windows),
            false,
        );

        tokio::pin!(producer);
        tokio::pin!(forwarder);
        let mut prod_done = false;
        loop {
            tokio::select! {
                () = &mut producer, if !prod_done => {
                    prod_done = true;
                }
                res = &mut forwarder => {
                    return res;
                }
            }
        }
    }

    /// Forwards newline-delimited JSON-RPC traffic concurrently between process stdio and IPC.
    pub async fn forward_stdio(self) -> Result<()> {
        self.forward_stdio_with_mode(false).await
    }

    /// Forwards newline-delimited JSON-RPC traffic between process stdio and IPC, optionally blocking mutating tools.
    pub async fn forward_stdio_with_mode(self, read_only: bool) -> Result<()> {
        let Self { reader, writer } = self;
        let (tx, rx) = mpsc::channel::<Result<String>>(32);

        let _stdin_reader = tokio::task::spawn_blocking(move || {
            let mut stdin = std::io::stdin().lock();
            let mut line = String::new();
            loop {
                line.clear();
                match read_bounded_line_sync(&mut stdin, &mut line, MAX_IPC_LINE_BYTES) {
                    Ok(0) => break,
                    Ok(_) => {
                        if tx.blocking_send(Ok(std::mem::take(&mut line))).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "best-effort error propagation when consumer has already exited"
                        )]
                        let _ = tx.blocking_send(Err(err));
                        break;
                    }
                }
            }
        });

        forward_channels(
            reader,
            writer,
            rx,
            ForwardOutput::<tokio::io::Sink>::Stdout,
            cfg!(windows),
            read_only,
        )
        .await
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
    run_mcp_stdio_with_election_config(paths, false, build_engine).await
}

/// Like `run_mcp_stdio_with_election`, with optional `read_only` mode enforced in both owner and client modes.
pub async fn run_mcp_stdio_with_election_config<F>(
    paths: &AppPaths,
    read_only: bool,
    build_engine: F,
) -> Result<()>
where
    F: FnOnce() -> Result<Arc<CoreEngine>>,
{
    match elect_owner_or_attach(paths, build_engine).await? {
        OwnerOrClient::Owner(server) => {
            let engine = Arc::clone(server.engine());
            prepare_headless_owner(&engine).await;
            let res = run_mcp_stdio_server_with_mode(Arc::clone(&engine), read_only).await;
            shutdown_headless_owner(server, &engine).await;
            res
        }
        OwnerOrClient::Client(client) => client.forward_stdio_with_mode(read_only).await,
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
#[allow(
    clippy::unwrap_used,
    reason = "unit tests assert on deterministic in-memory duplex streams"
)]
mod tests {
    use super::*;
    use tokio::io::AsyncBufReadExt;

    #[tokio::test]
    async fn forward_channels_drains_pending_responses_without_server_eof() {
        let (ipc_client, ipc_server) = tokio::io::duplex(4096);
        let (ipc_r, ipc_w) = tokio::io::split(ipc_client);
        let (srv_r, mut srv_w) = tokio::io::split(ipc_server);

        // Simulated Windows named-pipe server: replies to requests but never closes its write half.
        let server_task = tokio::spawn(async move {
            let mut lines = BufReader::new(srv_r);
            let mut line = String::new();
            while lines.read_line(&mut line).await.unwrap() > 0 {
                if line.contains("\"id\":7") {
                    srv_w
                        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{}}\n")
                        .await
                        .unwrap();
                    srv_w.flush().await.unwrap();
                }
                line.clear();
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        });

        let (tx, rx) = mpsc::channel(8);
        tx.send(Ok(
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n".into(),
        ))
        .await
        .unwrap();
        tx.send(Ok(
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n".into()
        ))
        .await
        .unwrap();
        drop(tx);

        let mut outputs = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(2),
            forward_channels(
                BufReader::new(ipc_r),
                ipc_w,
                rx,
                ForwardOutput::Stream(&mut outputs),
                true,
                false,
            ),
        )
        .await
        .unwrap()
        .unwrap();

        server_task.abort();
        let text = String::from_utf8(outputs).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("\"id\":7"));
    }

    #[tokio::test]
    async fn forward_channels_exits_on_server_eof_even_if_input_stays_open() {
        let (ipc_client, ipc_server) = tokio::io::duplex(4096);
        let (ipc_r, ipc_w) = tokio::io::split(ipc_client);
        drop(ipc_server);

        let (_tx_kept_open, rx) = mpsc::channel::<Result<String>>(8);
        tokio::time::timeout(
            Duration::from_secs(2),
            forward_channels(
                BufReader::new(ipc_r),
                ipc_w,
                rx,
                ForwardOutput::Stream(tokio::io::sink()),
                false,
                false,
            ),
        )
        .await
        .unwrap()
        .unwrap();
    }

    #[tokio::test]
    async fn forward_channels_preserves_partial_response_across_drain_notify() {
        let (ipc_client, ipc_server) = tokio::io::duplex(4096);
        let (ipc_r, ipc_w) = tokio::io::split(ipc_client);
        let (srv_r, mut srv_w) = tokio::io::split(ipc_server);

        let (half_sent_tx, half_sent_rx) = oneshot::channel();
        let (stdin_closed_tx, stdin_closed_rx) = oneshot::channel();

        let server_task = tokio::spawn(async move {
            let mut lines = BufReader::new(srv_r);
            let mut line = String::new();
            lines.read_line(&mut line).await.unwrap();
            srv_w
                .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":9,")
                .await
                .unwrap();
            srv_w.flush().await.unwrap();
            half_sent_tx.send(()).unwrap();
            stdin_closed_rx.await.unwrap();
            srv_w
                .write_all(b"\"result\":{\"ok\":true}}\n")
                .await
                .unwrap();
            srv_w.flush().await.unwrap();
            tokio::time::sleep(Duration::from_secs(10)).await;
        });

        let (tx, rx) = mpsc::channel(8);
        tx.send(Ok(
            "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}\n".into()
        ))
        .await
        .unwrap();

        let closer = tokio::spawn(async move {
            half_sent_rx.await.unwrap();
            drop(tx);
            tokio::time::sleep(Duration::from_millis(20)).await;
            stdin_closed_tx.send(()).unwrap();
        });

        let mut outputs = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(2),
            forward_channels(
                BufReader::new(ipc_r),
                ipc_w,
                rx,
                ForwardOutput::Stream(&mut outputs),
                true,
                false,
            ),
        )
        .await
        .unwrap()
        .unwrap();

        closer.await.unwrap();
        server_task.abort();
        let text = String::from_utf8(outputs).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(parsed["id"], 9);
        assert_eq!(parsed["result"]["ok"], true);
    }

    #[cfg(unix)]
    #[test]
    fn verify_peer_uid_accepts_same_uid_and_rejects_mismatch() {
        let uid = current_euid();
        assert!(verify_peer_uid(uid, uid).is_ok());
        let err = verify_peer_uid(uid.wrapping_add(1), uid).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[tokio::test]
    async fn forward_channels_blocks_mutating_tools_locally_when_read_only() {
        let (ipc_client, ipc_server) = tokio::io::duplex(4096);
        let (ipc_r, ipc_w) = tokio::io::split(ipc_client);
        let (mut srv_r, _srv_w) = tokio::io::split(ipc_server);

        let (tx, rx) = mpsc::channel(8);
        tx.send(Ok(
            r#"{"jsonrpc":"2.0","id":42,"method":"tools/call","params":{"name":"zalo_send_message","arguments":{"to_id":"u1","text":"hi"}}}"#.to_string() + "\n",
        ))
        .await
        .unwrap();
        drop(tx);

        let mut outputs = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(2),
            forward_channels(
                BufReader::new(ipc_r),
                ipc_w,
                rx,
                ForwardOutput::Stream(&mut outputs),
                true,
                true,
            ),
        )
        .await
        .unwrap()
        .unwrap();

        let text = String::from_utf8(outputs).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(parsed["id"], 42);
        assert_eq!(parsed["result"]["isError"], true);
        assert!(parsed["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("disabled in read-only mode"));

        // Verify nothing was forwarded to the IPC server.
        let mut received = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut srv_r, &mut received)
            .await
            .unwrap();
        assert!(received.is_empty());
    }
}
