---
title: "Architecture Deepening Train (6-PR Refactor Sequence)"
docType: "infrastructure-workflow"
status: "approved"
date: 2026-12-01
author: "ngxc"
version: "1.0.0"
---

# Architecture deepening train

## Overview and context

`alolite` has accumulated shallow module boundaries and split ownership across its three runtimes (`alolite-core`, `alolite-desktop`, and `apps/desktop`). These issues concentrate in `crates/alolite-core/src/core/engine/call.rs` (3,658 lines), 14 ad-hoc `MessageStore::open` call sites, process-global `static` sync flags, 61 shallow Tauri command wrappers, scattered frontend `ipc.*` imports, and split Bun lockfiles. Putting all six refactors on one branch violates issue atomicity and creates collisions across shared boundaries.

### Goals

- Sequence the six refactors into an ordered, atomic 6-PR train where each PR stabilizes one boundary and deletes its superseded wrappers and tests.
- Remove process-global `static` sync and transport state and `force_null_audio` test backdoors so `CoreEngine`, `MessageSyncPipeline`, and `CallMediaEngine` run tests without live servers or PulseAudio hardware.
- Enforce each boundary with an automated lint or CI check so callers cannot regress into direct `MessageStore::open` or `shared/api/ipc` imports.

### Non-goals

- Rewriting `alolite-cli` REST or MCP HTTP/JSON-RPC contracts onto `CoreCommand`.
- Switching `Store` from ephemeral `MessageStore::open` inside `spawn_blocking` to a long-lived single-connection SQLite actor in this train. That work stays deferred behind `StoreHandle`.
- Adding speculative `GLOSSARY.md` entries before each PR lands its corresponding module.

### Sequenced PR train

| Order | PR scope                                                                           | Target area                                                                                 | Prerequisite | ADR or reference |
| :---- | :--------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------ | :----------- | :--------------- |
| **1** | Bun workspace and single root `bun.lock`                                           | `package.json`, `apps/desktop/`, `.github/workflows/ci.yml`                                 | None         | `ADR-0009`       |
| **2** | `StoreHandle` (epoch-guarded) and instance-owned sync and transport state          | `core/engine/`, `protocol/sync/`, `protocol/messaging/attachments.rs`, `protocol/socket.rs` | None         | `ADR-0002`       |
| **3** | `MessageSyncPipeline` behind `SyncTransport` and `StoreHandle`                     | `core/engine/threads.rs`, `core/engine/background.rs`, `protocol/messaging/polling.rs`      | PR #2        | `ADR-0002`       |
| **4** | `CallCoordinator` and `CallMediaEngine` behind `MediaTransport` and `AudioBackend` | `core/engine/call.rs`, `protocol/call/session.rs`, `services/call_media/`                   | PR #2        | `ADR-0008`       |
| **5** | `CoreCommand` enum and `dispatch_command` Tauri boundary                           | `core/ipc.rs`, `alolite-desktop/src/commands.rs`, `apps/desktop/src/shared/api/ipc.ts`      | None         | `ADR-0010`       |
| **6** | `useSettingsStore` and `IpcClient` port across frontend stores                     | `apps/desktop/src/stores/`, `apps/desktop/src/features/*`                                   | PR #5        | `ADR-0006`       |

## Architecture

Each PR deepens one module and narrows its external boundary without crossing `ADR-0002` (`protocol/` vs `storage/`) or `ADR-0004` (`alolite-core` vs `alolite-desktop`):

| Deepened module                           | Location                                | Owns                                                                                                        | Injected ports                                                     | Boundary guard                                                                 |
| :---------------------------------------- | :-------------------------------------- | :---------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------- | :----------------------------------------------------------------------------- |
| **Bun workspace**                         | Root `package.json` + `bun.lock`        | Single dependency graph for `scripts/` and `apps/desktop`                                                   | None                                                               | Delete `apps/desktop/bun.lock`; single CI `bun install --frozen-lockfile`      |
| **`StoreHandle`**                         | `crates/alolite-core/src/core/engine/`  | `db_path`, `epoch: u64`, `spawn_blocking` dispatch, `threads_cache.json` sync                               | Local SQLite (`MessageStore`)                                      | Ban `MessageStore::open` outside `storage/` and `StoreHandle`                  |
| **`MessageSyncPipeline`**                 | `crates/alolite-core/src/core/engine/`  | `poll_once`, `refresh_threads`, `handle_ws_event`, `has_reset` recovery, backoff                            | `SyncTransport`, `StoreHandle`                                     | Replace `core/engine/tests.rs` `ResetGuard` with in-memory `FakeSyncTransport` |
| **`CallCoordinator` & `CallMediaEngine`** | `core/engine/` & `services/call_media/` | `CallSession` + metadata (`CallCoordinator`); ZRTC UDP, SRTP, `NetEq Buffer`, Opus, AGC (`CallMediaEngine`) | `MediaTransport`, `AudioBackend`, `StoreHandle`                    | Delete `force_null_audio`; keep `INV-9` mutex isolation                        |
| **`CoreCommand` dispatch**                | `crates/alolite-core/src/core/ipc.rs`   | Single Specta-typed action dispatch + sync precondition `CoreErrorDto`                                      | Tauri `dispatch_command`, `bootstrap_state`, `get_dev_diagnostics` | Delete 61 shallow pass-through wrappers in `commands.rs`                       |
| **`IpcClient` & `useSettingsStore`**      | `apps/desktop/src/stores/`              | Outbound store actions, optimistic settings + rollback, `CoreEventDto` routing                              | `IpcClient` (Tauri adapter / test fake)                            | `oxlint` `no-restricted-imports` banning `shared/api/ipc` inside `features/`   |

## Operational flow

### 1. Epoch-guarded `StoreHandle` and `MessageSyncPipeline` (`INV-6`)

```mermaid
sequenceDiagram
  autonumber
  participant Caller as Background / Poll Loop
  participant Pipe as MessageSyncPipeline
  participant Trans as SyncTransport
  participant Store as StoreHandle (epoch=E)

  Caller->>Pipe: sync_tick()
  Pipe->>Trans: fetch_batch(poll_state)
  Trans-->>Pipe: PollBatch (messages, has_reset)
  Pipe->>Pipe: UnreadState::observe_for_account()
  Pipe->>Store: commit_batch_atomic(epoch=E, threads, poll_state)
  alt Active epoch == E
    Store->>Store: spawn_blocking(MessageStore::open + atomic TX)
    Store-->>Pipe: Ok(CommitStats)
  else AccountSwitched / wipe_local_data bumped epoch to E+1
    Store-->>Pipe: Err(StaleEpoch)
    Note over Pipe: Drop stale write; do not touch new account DB
  end
```

### 2. `CoreCommand` dispatch and optimistic rollback (`useSettingsStore`)

```mermaid
sequenceDiagram
  autonumber
  participant UI as Feature Module (e.g. ThreadsSidebar)
  participant Store as useSettingsStore / useChatStore
  participant IPC as IpcClient (Tauri Adapter)
  participant Core as CoreEngine::dispatch_command

  UI->>Store: updateSetting(patch)
  Store->>Store: Snapshot previous slice & apply optimistic patch
  Store->>IPC: dispatch(CoreCommand::SaveSettings(patch))
  IPC->>Core: invoke("dispatch_command", cmd)
  alt Precondition / persistence fails
    Core-->>IPC: Err(CoreErrorDto)
    IPC-->>Store: Reject(CoreErrorDto)
    Store->>Store: Roll back to snapshot and show error toast
  else Accepted
    Core-->>IPC: Ok(())
    Core-->>UI: CoreEvent::SettingsUpdated (async confirm)
  end
```

## Security and reliability

- **Cross-account isolation (`StoreHandle` epoch guard).** `switch_account` and `wipe_local_data` increment `StoreHandle::epoch` atomically before changing `db_path` or unlinking `.db` files. That prevents in-flight `spawn_blocking` tasks from writing Account A's `Poll cursor` or `Message`s into Account B's `Store`.
- **Instance-owned sync and socket state.** Moving `PHONE_SYNC_RUNNING`, `CURRENT_SYNC_KEYS`, `FILE_DONE_REGISTRY`, and `WS_OUTBOUND_TX` from process-global `static`s into `CoreEngine` or `Session` eliminates cross-test pollution and multi-account key leakage (`INV-2`).
- **Fail-fast command preconditions.** `dispatch_command` validates synchronous invariants (`NotLoggedIn`, `CallAlreadyActive` per `INV-7`) before spawning background work and returns `Err(CoreErrorDto)` directly to `IpcClient`.
- **Call engine isolation (`INV-8`, `INV-9`).** `CallMediaEngine` operates over injected `MediaTransport` and `AudioBackend` ports without holding `CoreEngine::session` locks or logging raw SRTP keys, peer IPs, or PCM audio.

## Domain invariant taxonomy

| Invariant | Rule                                                                                   | Enforced by                                            | Verification mapping                                                           |
| :-------- | :------------------------------------------------------------------------------------- | :----------------------------------------------------- | :----------------------------------------------------------------------------- |
| **INV-3** | UI thread never performs blocking I/O; SQLite and `ZDB4.0` run on `spawn_blocking`     | `StoreHandle` (`crates/alolite-core/src/core/engine/`) | `StoreHandle` tests verify blocking dispatch and `StaleEpoch` rejection        |
| **INV-6** | `last_seen_id` is monotonic and `PollState` advances atomically with ingested messages | `MessageSyncPipeline` + `StoreHandle`                  | `MessageSyncPipeline` integration tests with `FakeSyncTransport` + temp SQLite |
| **INV-7** | At most one `CallSession` is active at any time                                        | `CallCoordinator` + `CoreCommand` precondition check   | `CallCoordinator` state tests + `dispatch_command` `CallAlreadyActive` test    |
| **INV-8** | Call media uses SRTP by default; no raw keys, peer IPs, or PCM in logs                 | `CallMediaEngine` (`services/call_media/`)             | `CallMediaEngine` tests with in-memory `MediaTransport` & `AudioBackend`       |
| **INV-9** | UDP media sockets and audio threads never hold `CoreEngine::session` mutex             | `CallCoordinator` / `CallMediaEngine` separation       | Structural check + `CallCoordinator` concurrency test                          |
