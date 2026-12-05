---
status: Accepted
date: 2026-12-05
deciders: ngxccc
---

# 13. Single-Owner `CoreEngine` Local IPC and Lock/Election Protocol

## Context

`alolite-desktop` (Tauri v2 GUI) and `alolite-mcp` (stdio MCP server for AI agents) operate against the same per-user data directory (`AppPaths::data_dir()`: `~/.local/share/alolite` on Linux, `%LOCALAPPDATA%\alolite` on Windows). Running two independent `CoreEngine` instances concurrently against the same account causes dual WebSocket/long-poll sessions using the same `zpw_sek` (triggering server-side session invalidation) and races on local SQLCipher/JSON state. Conversely, disabling `start_background_loops` in `alolite-mcp` leaves MCP reads stale and disables auto-reply whenever the GUI is closed.

- **Target Module**: `crates/alolite-core/src/mcp/ipc_bridge.rs`, `crates/alolite-core/src/common/data_dir.rs`, `crates/alolite-core/src/bin/alolite-mcp.rs`, `crates/alolite-desktop/src/main.rs`, `crates/alolite-desktop/src/commands.rs`, `crates/alolite-core/tests/mcp_local_ipc.rs`, `crates/alolite-core/tests/mcp_core_attach.rs`
- **Issue Reference**: `#208` (split from `#110`; complements `#205`)

## Decision

1. **Deterministic OS-local IPC transport (`IpcEndpoint::for_paths`)**:
   - **Unix (Linux/macOS)**: Bind a `tokio::net::UnixListener` at `<data_dir>/core-ipc.sock` whenever the path is `<= 100` bytes (staying safely under the POSIX `sun_path` limit). If `<data_dir>/core-ipc.sock` exceeds `100` bytes, fall back deterministically to `$XDG_RUNTIME_DIR/alolite-ipc-<sha256(canonical(data_dir))[0..16]>/s.sock` (or `std::env::temp_dir()` if `XDG_RUNTIME_DIR` is unset/relative or the resulting path still exceeds `100` bytes).
   - **Windows**: Bind a local named pipe via `tokio::net::windows::named_pipe::ServerOptions` at `\\.\pipe\alolite-core-<sha256(canonical(data_dir))[0..24]>`. Set `.first_pipe_instance(true)` on the initial server instance and `.reject_remote_clients(true)` on every instance. Clients retry `ERROR_PIPE_BUSY` (`231`) every `15 ms` up to `PIPE_BUSY_TIMEOUT = 2 s`.
   - **Wire framing & resource bounds**: Reuse the existing newline-delimited JSON-RPC MCP framing (`serve_mcp_io`) over the local stream. Cap concurrent IPC clients at `MAX_LOCAL_IPC_CLIENTS = 64` via a `tokio::sync::Semaphore` (dropping excess connections immediately) and cap line length at `MAX_IPC_LINE_BYTES = 16 MiB` via `read_bounded_line`.

2. **Single-owner lock and attach-or-host election (`CoreOwnerLock` + `elect_owner_or_attach`)**:
   - **Dual-layer exclusive lock (`CoreOwnerLock`)**: Acquire `<data_dir>/core-owner.lock` using both an in-process `Mutex<HashSet<PathBuf>>` keyed by `canonical(data_dir)/core-owner.lock` and a non-blocking OS kernel exclusive file lock (`File::try_lock()` -> `flock` / `LockFileEx`). Write `pid=<pid>\n` for diagnostics only; liveness is determined strictly by the OS kernel lock. On `Drop`, close the OS `File` handle **before** removing the in-process key so another thread never observes the key released while the kernel lock is still held.
   - **Election loop (`elect_owner_or_attach`)**: Loop for up to `ATTACH_RETRY_TOTAL = 3 s` (`ATTACH_RETRY_INTERVAL = 25 ms`):
     1. Attempt `CoreOwnerLock::try_acquire(paths)`. On acquisition, lazily invoke `build_engine()`, bind `LocalIpcServer::bind_with_lock(endpoint, lock, engine)`, and return `OwnerOrClient::Owner(server)`.
     2. If locked by another process (`Ok(None)`), attempt `LocalIpcClient::connect(paths)` and return `OwnerOrClient::Client(client)`.
     3. If connect fails (e.g., winner holds the lock but is still binding the socket/pipe, or previous owner is exiting), sleep `25 ms` and retry until the deadline.
   - **Process roles**:
     - `alolite-desktop` calls `LocalIpcServer::try_bind(&paths, Arc::clone(&engine))` and hosts the shared `CoreEngine` with `start_background_loops(api_port)`.
     - `alolite-mcp` calls `run_mcp_stdio_with_election`: as **Client**, it forwards newline-delimited JSON-RPC bidirectionally between stdio and the live owner (`forward_stdio` / `forward_io`), tracking in-flight `pending_responses` so Windows named pipes drain cleanly after `stdin` EOF; as **Headless Owner**, it runs `migrate_all_history_dbs()`, starts `engine.start_background_loops(None)`, serves stdio plus concurrent local IPC clients, and shuts down cleanly (`server.shutdown()` + `engine.shutdown(2 s)`) when stdio closes.

3. **Permissions and symlink hardening (`0700` / `0600` & local-only pipe)**:
   - `ensure_private_dir` rejects symlinks and non-directories via `symlink_metadata`, creates directories with `0o700` on Unix, enforces `0o700` permissions, and verifies directory `uid` stability.
   - `CoreOwnerLock::try_acquire` rejects symlinks/non-files before opening, opens with `mode(0o600)` on Unix, verifies `symlink_metadata(&lock_path).ino() == file.metadata().ino()` and `!is_symlink()` to prevent TOCTOU swaps, and enforces `0o600` directly on the open file descriptor.
   - Unix IPC sockets harden their parent directory to `0o700`, refuse to remove or bind over symlinks, and enforce `0o600` permissions on the bound socket file immediately after `UnixListener::bind`.
   - Windows named pipes enforce `.reject_remote_clients(true)` and `.first_pipe_instance(true)` to restrict access to local processes.

4. **Crash recovery and stale endpoint cleanup**:
   - **Abrupt owner crash**: The OS kernel automatically releases the `flock` / `LockFileEx` handle on process exit (`SIGKILL`, crash, or power loss). The next contender acquires `CoreOwnerLock`; holding the exclusive lock proves any pre-existing Unix socket at `sock_path` is stale, so `bind_with_lock` safely unlinks it (after a non-symlink check) and binds a fresh listener. On Windows, the kernel destroys named pipe instances automatically once all handles close.
   - **Graceful shutdown**: `LocalIpcServer::shutdown` signals the accept loop, awaits active client teardown (up to `2 s`), removes the Unix socket file (`cleanup_socket`), and drops `_owner_lock` last (and `Drop` aborts the accept task and performs best-effort socket removal) so no new owner can bind before cleanup completes.

## Positive Consequences

- Guarantees at most one active `CoreEngine` (WebSocket, long-poll, SQLCipher writer, auto-reply loop) per `data_dir` across GUI and MCP processes.
- `alolite-mcp` reads live messages and executes auto-reply whether `alolite-desktop` is open (attached via local IPC) or closed (hosted headlessly).
- Recovers automatically after hard crashes without manual lockfile or socket deletion.
- Protects local IPC endpoints and lockfiles against symlink attacks, cross-user access on multi-user Unix hosts (`0700`/`0600`), and remote SMB connections on Windows.
- Handles long `data_dir` paths gracefully on Unix via deterministic SHA-256 fallback under `XDG_RUNTIME_DIR` / `temp_dir`.

## Negative Consequences / Risks

- If `alolite-desktop` starts while a headless `alolite-mcp` already holds `CoreOwnerLock`, `LocalIpcServer::try_bind` returns `Ok(None)` until the headless MCP owner exits (full live handoff/promotion from headless MCP to GUI is out of scope for this baseline protocol).
- Because the protocol reuses MCP JSON-RPC framing over local IPC, GUI-specific push streaming (e.g., high-frequency call audio frames) stays in-process within `alolite-desktop` rather than traversing the local IPC bridge.

## Explicit Tradeoffs

- **OS-local Unix socket / Windows named pipe vs. localhost TCP.** Avoids port collisions, firewall prompts, and loopback cross-user exposure; enforces OS user-scoped filesystem/pipe access (`0600`, `reject_remote_clients`).
- **Kernel file lock (`CoreOwnerLock`) vs. PID-file liveness probing.** Eliminates PID reuse races and stale-lock manual recovery after `SIGKILL`, while still recording `pid=<id>` in the lockfile for operator diagnostics.
- **Reuse MCP JSON-RPC framing (`serve_mcp_io`) vs. custom binary RPC.** Keeps `LocalIpcClient::forward_stdio` a thin zero-translation bridge with bounded `16 MiB` lines and `64` client slots, avoiding a second serialization layer to maintain.
