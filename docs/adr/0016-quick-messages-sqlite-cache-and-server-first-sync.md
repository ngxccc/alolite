---
status: Accepted
date: 2026-12-06
deciders: ngxccc
---

# 16. Quick Messages SQLCipher Read-Cache and Server-First CRUD Sync

## Context

Quick messages power `/keyword` autocomplete in the message composer, which users expect to work immediately on cold startup even when offline or on a flaky network (`INV-10`). Unlike zBusiness server auto-reply rules (`#294`, an in-memory-only settings screen), quick messages sit on the composer hot path.

Zalo exposes four AES-encrypted `GET` endpoints under the `quick_message` service domain (`http_table.rs` commands `12025`, `12026`, `12029`, `12032`) with:

- A collection-level monotonic `version` cursor on `/api/quickmessage/list` (no per-item conflict timestamps).
- Server-minted integer item IDs (`id` / `itemId`) returned on `/api/quickmessage/create`.
- Server-enforced quota limit (`error_code = 821`) and missing-item errors (`error_code = 212`).
- Optional `media` attachment descriptors created on Zalo PC/mobile that must not be stripped when editing text or keywords.

Extending ADR-0014's `pending_mutations` offline outbox to quick messages breaks its core preconditions: `/api/quickmessage/create` is non-idempotent (risking duplicate shortcuts or `821` quota exhaustion on timeout replay), server-minted IDs require synthetic local ID remapping across queued updates/deletes, and the server provides no per-item LWW timestamps for conflict resolution.

- **Target Module**: `crates/alolite-core/src/storage/{migrations,quick_messages,mod}.rs`, `crates/alolite-core/src/protocol/business/{quick_message,mod}.rs`, `crates/alolite-core/src/protocol/registry/mod.rs`, `crates/alolite-core/src/core/engine/{mod,auth,background,maintenance,quick_messages,store_handle,dispatch}.rs`, `crates/alolite-core/src/core/engine/threads/sync.rs`, `crates/alolite-core/src/core/{events,ipc}.rs`, `crates/alolite-core/tests/ipc_types_sync.rs`
- **Issue Reference**: `#191`

## Decision

1. **SQLCipher schema `v7` read-cache (`quick_messages` + `sync_state`)**:
   - Add a forward-only `migrate_v7` migration in `crates/alolite-core/src/storage/migrations.rs` bumping `CURRENT_SCHEMA_VERSION` from `6` to `7`.
   - Create `quick_messages (id INTEGER PRIMARY KEY NOT NULL, keyword TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', message_params TEXT NOT NULL DEFAULT '', msg_type INTEGER NOT NULL DEFAULT 0, media_json TEXT, raw_json TEXT NOT NULL, created_ts INTEGER NOT NULL DEFAULT 0, updated_ts INTEGER NOT NULL DEFAULT 0)` with `idx_quick_messages_keyword` on `keyword COLLATE NOCASE`.
   - Persist the collection sync cursor in the existing `sync_state` table under `quick_messages_version`.
   - Execute full replace-all (`DELETE` + `INSERT` + cursor upsert) and single-item CRUD cache updates inside `MessageStore::with_immediate_tx` (`BEGIN IMMEDIATE`), keeping `protocol/` free of `rusqlite` and `storage/` free of HTTP (`INV-5`).

2. **Server-first fail-closed CRUD with `media_json` pass-through**:
   - `create`, `update`, and `delete` call the Zalo endpoints first and commit to SQLCipher only after server acknowledgment. Offline or transport failures fail closed and never enqueue into `pending_mutations`.
   - Persist both `media_json` and `raw_json` on sync. On `update`, default media behavior preserves the cached `media_json` and `msg_type` verbatim so editing a media quick message's keyword or text never strips its server-side attachment.
   - Surface `821` (quota reached) and `212` (item not found remotely) cleanly; on `212` during update or delete, trigger a `version = 0` resync so local cache converges with server state.

3. **Three-state version reconciliation, concurrency serialization, and `INV-10` hydration**:
   - Parse `/api/quickmessage/list` into an explicit 3-state enum `QuickMessageListResult`:
     - `NotModified { version }`: `local_version > 0` and (`server_version == local_version` or `server_version == 0` with absent/empty `items`) — keep SQLite untouched and skip emitting redundant events.
     - `FullSnapshot { version, items }`: `local_version == 0` or (`server_version > local_version` with an explicit JSON `items` array, including `[]` when the last quick message was deleted remotely) — atomically replace local cache and update `quick_messages_version`.
     - `AmbiguousOrRegressed`: `server_version < local_version` (non-zero) or `server_version > local_version` with missing `items` — never wipe local cache; issue at most one fallback `version = 0` pull.
   - Serialize all sync and CRUD calls behind `CoreEngine::quick_message_lock: tokio::sync::Mutex<()>`, coalesce overlapping background sync triggers via `AtomicBool`, verify `matches_account_epoch` before RPC and before SQLCipher writes, and clear the in-memory mirror in `reset_runtime_sync_state()`.
   - Hydrate `CoreBootstrapSnapshot.quick_messages` purely from SQLCipher inside `bootstrap_snapshot()` (zero network I/O per `INV-10`), trigger background sync on login, account switch, startup (`start_background_loops`), and offline-to-online recovery, and emit `CoreEvent::QuickMessagesSynced(QuickMessagesSnapshot)` on state changes.

## Positive Consequences

- Cold startup (online or offline) hydrates `/keyword` quick messages locally from encrypted SQLCipher storage in well under 1 second (`INV-10`).
- Server-first CRUD eliminates synthetic-ID remapping, duplicate-create replay bugs, and stale-outbox conflicts on `821`/`212`.
- Preserving `media_json` and `raw_json` protects media quick messages authored on Zalo PC/mobile from accidental corruption during text edits.
- Serialized locking, account-epoch checks, and atomic `BEGIN IMMEDIATE` writes eliminate CRUD-vs-sync and cross-account races.

## Negative Consequences / Risks

- Bumps `CURRENT_SCHEMA_VERSION` from `6` to `7`; older AloLite binaries refuse to open `v7` databases via `check_supported_schema_version`.
- Quick messages are read-only while offline (creating, editing, or deleting requires network connectivity).
- Uploading new media attachments for quick messages remains out of scope for `#191` (existing media descriptors are preserved on sync and update).

## Explicit Tradeoffs

- **SQLCipher read-cache vs. in-memory snapshot (`auto_reply` `#294`)**: Accepts one additive forward-only migration to satisfy `INV-10` offline `/keyword` autocomplete on startup.
- **Server-first fail-closed CRUD vs. ADR-0014 `pending_mutations` outbox**: Deliberately keeps quick messages out of the outbox because creates are non-idempotent with server-minted IDs and no per-item LWW timestamps.
- **Full-snapshot `CoreEvent::QuickMessagesSynced` vs. delta events**: Matches `ConversationLabelsSynced` and `ServerAutoReplyRulesSynced`, keeping frontend stores drift-free for a small bounded collection (`LIMIT 500`).
