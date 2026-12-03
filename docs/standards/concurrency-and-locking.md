# Concurrency and locking standards

The runtime model uses one UI thread (`apps/desktop` Tauri WebView) and one Tokio runtime owned by `CoreEngine` (`crates/alolite-core/src/core/`). Blocking work and SQLite queries run inside `CoreEngine` via `spawn_blocking`.

## 1. Thread ownership matrix

| Resource                                      | Owner                           | Access rule                              |
| :-------------------------------------------- | :------------------------------ | :--------------------------------------- |
| UI state (`apps/desktop` React/Zustand state) | UI thread                       | Never blocks on I/O; invokes Tauri IPC.  |
| Tokio runtime, HTTP client, WebSocket         | `CoreEngine`                    | UI only invokes Tauri commands.          |
| SQLite `MessageStore`                         | `CoreEngine`                    | One connection, no cross-thread sharing. |
| `session.json` / `Session`                    | `CoreEngine`                    | UI receives snapshots, not handles.      |
| Media/sticker caches                          | `CoreEngine` (write), UI (read) | No shared `&mut`.                        |

**INV-3.** The UI thread never blocks on network, disk, crypto, or SQLite.

## 2. Channel rules

| Channel   | Type                                            | Direction       | Rule                                                  |
| :-------- | :---------------------------------------------- | :-------------- | :---------------------------------------------------- |
| Commands  | `tokio::sync::mpsc::UnboundedSender<WorkerCmd>` | UI to Worker    | One variant per user intent; no generic escape hatch. |
| Events    | `std::sync::mpsc` (UI polled via `try_recv`)    | Worker to UI    | Terminal event required for every fallible command.   |
| WebSocket | Tokio task                                      | Worker internal | Read loop never blocks on decoding.                   |

- Sending must never block the UI. Use `send` or `try_send` and handle a closed channel.
- A producer that can flood must rate-limit at the source through polling cadence or coalescing instead of buffering without bound.
- Dropping the receiver must not panic the worker. Log the closure and shut down.

## 3. Blocking work

- Use `spawn_blocking` for SQLite queries, image decoding, ZIP or sticker unpacking, and file hashing.
- Never call `block_on` inside an async context.
- Never hold a `MutexGuard` across `.await`.
- Keep file and DB handles inside the blocking closure.

## 4. Shared state

| Tier                        | Mechanism                                               | When                                         |
| :-------------------------- | :------------------------------------------------------ | :------------------------------------------- |
| **Tier 1: message passing** | `mpsc` channels                                         | Default. Prefer over shared state.           |
| **Tier 2: single-writer**   | worker-owned struct                                     | Mutable state only the worker touches.       |
| **Tier 3: shared read**     | `Arc<T>` immutable snapshot                             | UI needs data the worker produced.           |
| **Tier 4: lock**            | `std::sync::Mutex` / `RwLock` (short critical sections) | Rare, and only when tiers 1 to 3 do not fit. |

If a lock is unavoidable:

- Document why in a Tier 2 comment.
- Keep the critical section free of I/O, logging, and allocation-heavy work.
- Never acquire a second lock while holding one unless an ordering rule is documented.

## 5. Lock ordering and deadlock prevention

When multiple resources must be locked:

1. Define a global order once, such as `session`, then `store`, then `cache`.
2. Acquire locks in that order everywhere, and never invert the order.
3. Prefer try-lock with timeout over indefinite blocking on user-visible paths.
4. If ordering cannot be guaranteed, restructure to message passing instead of adding a lock.

## 6. Failure policy

| Operation     | Policy          | Rationale                                      |
| :------------ | :-------------- | :--------------------------------------------- |
| UI refresh    | **Fail-open**   | Stale view beats a frozen window.              |
| Message send  | **Fail-closed** | Never show "sent" when the server rejected it. |
| History write | **Fail-open**   | Local cache loss must not drop a message.      |
| Session/auth  | **Fail-closed** | Never continue with an expired credential.     |

## 7. Timeouts and cancellation

- Every network await has a timeout. Do not write unbounded `await` calls.
- Long operations check a cancellation token or channel-closed state between units of work.
- On app shutdown, signal cancellation, drain the command channel, join with a bounded wait, and then exit.
- Background tasks that outlive their owner are a leak. Tie them to the worker lifetime.

## 8. Race checklist

- [ ] No shared mutable state exists without a documented owner.
- [ ] No `.await` runs while holding a lock.
- [ ] No `block_on` runs in async code, and no blocking call runs on the UI thread.
- [ ] Every channel send handles a closed receiver.
- [ ] Every spawned task has an owner and a termination path.
- [ ] Polling loops have a fixed cadence and cannot overlap themselves.

## 9. Rule to enforcer map

| Rule                                                                | Enforcer                                                                                             |
| :------------------------------------------------------------------ | :--------------------------------------------------------------------------------------------------- |
| `StoreHandle` sole `Store` seam (`INV-3`, `INV-6`)                  | `bun run check:arch` (`checkStoreHandleBoundary`)                                                    |
| `protocol/` vs `storage/` purity (`INV-5`, `ADR-0002`)              | `bun run check:arch` (`checkProtocolStoragePurity`)                                                  |
| Tauri commands must not block on `fs::read` (`INV-3`)               | `bun run check:arch` (`checkTauriCommandBlockingReads`)                                              |
| `CallManager` isolated from `CoreEngine::session` (`INV-9`)         | `CallManager` + `CallSignalingTransport` (`call_verification`)                                       |
| `features/` must not import `shared/api/ipc` or sibling UI (`UI-3`) | `oxlint` `eslint/no-restricted-imports` + `bun run check:arch` (`checkCrossFeatureComponentImports`) |
| `CoreCommand` errors vs rollback (`dispatchStrict` vs `dispatch`)   | `bun run check:arch` (`checkIpcStrictDispatchContract`) + `stores.test.ts` rollback tests            |
| Single root `bun.lock` & deduplicated devDependencies (`ADR-0009`)  | `bun run check:arch` (`checkBunWorkspaceHygiene`)                                                    |
