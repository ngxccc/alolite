---
status: Accepted
date: 2026-12-05
deciders: ngxccc
---

# 14. Offline-First Startup and Conflict-Safe Mutation Outbox

## Context

`CoreEngine::bootstrap_snapshot()` previously awaited `Session::sync_profile_me()` (when avatar was absent) and `resolve_thread_names()` before returning the initial `CoreBootstrapSnapshot` to the UI. On offline launches or flaky networks (for example, a connect timeout against `tt-profile-wpa.chat.zalo.me`), startup stalled on the initialization screen for 10–30 seconds despite local SQLCipher history and thread caches already being available on disk.

In addition, offline thread-state toggles (`setmute`, `pin`, `mark_unread`) either failed immediately or drifted from server state across multi-device sessions. Blindly replaying queued offline requests on reconnect risks clobbering newer changes made from another online device (e.g., Device A toggles mute offline at `t1`, Device B changes mute online at `t2 > t1`, and Device A replays `t1` at `t3`).

- **Target Module**: `crates/alolite-core/src/storage/{migrations,outbox,mod}.rs`, `crates/alolite-core/src/protocol/messaging/unread/mute.rs`, `crates/alolite-core/src/core/engine/{mod,maintenance,background,store_handle,sync_pipeline}.rs`, `crates/alolite-core/src/core/engine/threads/{mod,mutations,outbox,prefs,sync,tests}.rs`
- **Issue Reference**: `#228`

## Decision

1. **Strictly local `bootstrap_snapshot()` with background enrichment**:
   - `CoreEngine::bootstrap_snapshot()` performs only local disk, SQLCipher (`StoreHandle` / `SqliteStorePool`), and in-memory cache hydration so cold startup completes in `< 1s` regardless of network reachability.
   - Missing profile metadata (`sync_profile_me`) and unresolved thread names/avatars (`resolve_thread_names`) move into an account-scoped background task (`EngineLifecycle::spawn_account`) guarded by account epoch and cancellation, emitting `CoreEvent::LoginSuccess` / `CoreEvent::ThreadsUpdated` upon completion.
   - When `start_background_loops` starts offline (`has_live_credentials() && !is_expired_marked() && !is_session_verified()`), the startup loop retries `refresh_threads(false)` with bounded exponential backoff (`2s` to `30s` cap) until verified, expired (`600`/`-102`), or cancelled.

2. **Persistent SQLCipher mutation outbox (`schema v5`: `pending_mutations`)**:
   - Add forward-only migration `v5` creating `pending_mutations (entity_id, op_kind, thread_id, is_group, payload_json, client_updated_at_ms, attempt_count, last_error)` with composite primary key `(entity_id, op_kind)` and index `idx_pending_mutations_updated (client_updated_at_ms ASC)`.
   - Scope strictly to idempotent thread-state toggles: `setmute`, `pin`, and `mark_unread`.
   - Normalize group aliases (`12345`, `g12345`, `group_12345`) to `g12345` so repeated offline toggles coalesce into a single row per `(entity_id, op_kind)` via `ON CONFLICT(entity_id, op_kind) DO UPDATE ... WHERE excluded.client_updated_at_ms >= pending_mutations.client_updated_at_ms`.
   - Transient transport/network errors enqueue into the outbox and commit optimistic local state; auth expiry (`600`/`-102`), non-zero server `ActionAck` rejections, outbound chat messages, and destructive/live operations (`delete_conversation`, recall, VoIP/ZRTC, E2EE rotation, GIF/media search) remain strictly fail-closed and never enter the outbox.

3. **Pull-first reconnect reconciliation with LWW (`server_ts > client_updated_at_ms` wins)**:
   - On reconnect (`refresh_threads`, `poll_once` recovery after failures/reset, and live WS/poll control ingest), `CoreEngine::reconcile_outbox` pulls authoritative server snapshots first (`getmute`, `pinconvers/list`, `getMarkAsUnread`, plus WS/poll control timestamps).
   - If fetching authoritative server state fails with a transient error, reconciliation aborts without dropping or replaying pending mutations.
   - Each pending mutation is evaluated deterministically (`decide_outbox_action`):
     - **DropStale**: if `server_ts_ms > client_updated_at_ms`, drop the stale local mutation and retain authoritative server state.
     - **DropConverged**: if server state already matches the desired local state, drop without issuing a redundant RPC.
     - **Replay**: otherwise execute the RPC, clear the outbox row on `ActionAck::is_ok()`, and apply the winning local state.
   - Overlapping reconnect triggers are serialized via `CoreEngine::outbox_reconciling` (`AtomicFlagGuard`) and account-epoch guards.

## Positive Consequences

- Cold startup reaches the main chat UI in `< 1s` offline or during upstream host timeouts.
- Offline `setmute`, `pin`, and `mark_unread` actions persist across restarts inside the encrypted per-account SQLCipher database (`0600` permissions) and coalesce to bounded storage.
- Multi-device collisions resolve deterministically without overwriting newer remote device intent and without CRDT complexity.

## Negative Consequences / Risks

- Schema version bumps from `4` to `5`; older AloLite binaries refuse to open `v5` databases via the unsupported-version guard (`database-and-migrations.md`).
- Client-vs-server clock skew can affect LWW tie-breaking when two devices mutate the same thread within seconds of each other while one is offline.

## Explicit Tradeoffs

- **Pull-first LWW (`server_ts > client_updated_at_ms`) vs. blind FIFO replay or CRDTs.** Blind FIFO replay clobbers newer remote device changes; CRDTs are unsupported by Zalo's server endpoints. Pull-first LWW is deterministic and uses existing server timestamps (`getmute` `startTime`/`systemTime` and WS control `ts`).
- **Coalesced `(entity_id, op_kind)` table vs. append-only event log.** Coalescing bounds table size and avoids replaying intermediate toggles (e.g., mute -> unmute -> mute) on reconnect.
- **Scoped state toggles vs. queueing outbound messages.** Outbound messages and destructive actions fail fast so the client never silently sends stale messages or deletes threads hours after an offline click.
