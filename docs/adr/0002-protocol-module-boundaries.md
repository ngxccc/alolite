---
status: Accepted
date: 2026-11-08
deciders: ngxccc
---

# 2. Single-responsibility protocol and storage module boundaries

## Context

Before this refactoring, three monolithic files (`src/protocol/chat.rs` at 8,275 lines and 95 `pub` items, `src/protocol/history_sync.rs` at 2,281 lines, and `src/protocol/session.rs` at 2,191 lines) accumulated ~70% of the entire `src/protocol/` directory. This created three structural defects:

1. **Broken layering.** `src/protocol/history_sync.rs` opened `rusqlite::Connection` and `MessageStore` directly, while `src/protocol/chat.rs` read and wrote `threads_cache.json` (`load_threads_cache` and `save_threads_cache`), violating the pure-protocol boundary in `AGENTS.md`.
2. **Split domain ownership.** Reaction sending (`send_reaction`) and seen/mute REST calls (`send_seen_v2`, `set_unread_mark`, `set_mute_conversation`) lived in `chat.rs` alongside separate `reactions.rs` and `unread.rs` modules.
3. **Duplicated wire helpers.** Identical JSON unwrapping (`unwrap_data`, `pick_str`), `group_` prefix stripping, control-event flattening (`controls`, `content`, stringified `data`), monotonic `clientId` generation, and MD5/timestamp helpers were duplicated across multiple files.

- **Target Module**: `crates/alolite-core/src/protocol/`, `crates/alolite-core/src/storage/`, `crates/alolite-core/src/core/`

## Decision

Decompose the protocol and persistence layers into cohesive single-responsibility modules without maintaining legacy re-export shims:

1. **Shared foundation (`src/protocol/wire.rs` and `src/protocol/registry/`).**
   - `wire.rs` is the single source of truth for `require_login`, `obj`, `unwrap_data`, `pick_str`, `val_i64`, `val_u64`, `wire_identity`, `is_group_flag`, `strip_group_prefix`, `iter_control_items`, `parse_control_data`, `next_client_message_id`, and host helpers `domain_or` and `chat_send_host`.
   - `registry/` splits into `registry/mod.rs` (`ApiDomain`, `CommandSpec`, `lookup_command`, domain command constants), `registry/http_table.rs` (437-entry sorted `COMMAND_REGISTRY`), and `registry/ws.rs` (complete WebSocket `cmd` and close-code catalog).

2. **Session transport (`src/protocol/session/`).**
   - `session/mod.rs` holds `Session` HTTP transport (`reqwest`, `ParamCipher`, candidate failover, `api_get`, `api_post`).
   - `session/domains.rs` holds `Domains` routing table, `heal_from_verified`, `apply_service_map`, and candidate ranking.
   - `session/persistence.rs` holds `SavedSession`, `LoginInfo`, `DeviceIdentity`, `save_to_file`, `load_from_file`, and `official_imei`.
   - `session/privacy.rs` holds Privacy Guard toggles (`block_typing`, `block_delivered`, `block_seen`), `redact_*`, `urlencode`, and `truncate`.
   - `session/status.rs` holds `SessionError`, `SessionStatus`, and `AUTH_ERROR_CODES`.

3. **Domain-grouped protocol subdirectories (`src/protocol/{auth,social,messaging}/`).**
   - `auth/` contains `login.rs` (password and server/login info), `qr.rs` (QR1/QR2 flow), and `trust/*` (Curve25519/XEdDSA Trusted Companion Device crypto).
   - `social/` contains `friends.rs` (`get_friends`, `FriendshipStatus`, `PhoneLookupResult`, `find_user_by_phone`, friend requests, online status) and `groups.rs` (`get_groups`, `fetch_group_profiles`, `get_mini_profiles`, `get_group_history*`, `resolve_thread_names`).
   - `messaging/` contains `model.rs` (`WireMessageRef`, `MessageKind`, `DeliveryState`, `UnreadPolicy`), `threads.rs` (`ChatMessage`, `Thread`, `SidebarPresentation`, `MessageIdentityIndex`, `merge_thread_into`, `deduplicate_threads`, pin/hide/delete conversation ops), `send.rs` (outbound text/RTF/quote/forward/recall/delete/typing), `polling.rs` (`PollState`, `QueueCursor`, `lp_chat`, `get_last_msgs`, `get_cloud_messages`, `merge_previews`, `merge_group_history`, `parse_chat_message`), `attachments.rs` (chunked image/asyncfile uploads, `FileDoneRegistry`, CDN URL/filename helpers), `links.rs` (`LinkMetadata`, `extract_first_url`, `/api/message/parselink`, OpenGraph HTML fallback), `stickers.rs` (sticker store, category detail, Vietnamese keyword search, `send_sticker*`), `reactions.rs` (`send_reaction`, `icon_to_emoji`, `reaction_code_and_type`), and `unread.rs` (`send_seen_v2`, `set_unread_mark`, `set_mute_conversation`, `get_mute_conversations`, `MuteControlEvent`, `extract_mute_controls`).

4. **Pure sync vs. SQLite storage boundary (`src/protocol/sync/` vs. `src/storage/`).**
   - `src/protocol/sync/` contains zero `rusqlite` or `MessageStore` imports. It includes `sync/mod.rs` (sync key/status state and cursor helper), `sync/controls.rs` (`pull_mobile_msg`, `cancel_phone_sync`, `clean_sync`, `/api/znoise`, `MobileSyncControlEvent`), `sync/zdb4.rs` (RSA-2048 sync keys and `ZDB4.0` decryptor), `sync/bin_net.rs` (`BinNet` TLV decoder), `sync/v2_proto.rs` (`proto.Sync2` chunk parser), `sync/history.rs` (thread history cloud fetch loop), `sync/phone.rs` (pure phone message sync and polling queue drain), and `sync/container.rs` (mobile backup container and Sync V2 chunk download/crypto).
   - `src/storage/sync_ingest.rs` and `src/storage/thread_cache.rs` own all pure SQLite archive ingestion (`extract_conv_archives_from_entries`, `commit_conv_archives_to_store`, `commit_mobile_backup_to_store`, `commit_sync_v2_messages_to_store`, `commit_phone_sync_to_store`, `persist_thread_snapshot`) and `threads_cache.json` persistence (`load_threads_cache`, `save_threads_cache`), free of `Session` or HTTP transport. `CoreEngine` composes protocol fetch with storage persistence.

5. **Typed protocol boundary and UI-free `CoreEngine` (`src/core/`).**
   - Public endpoints in `src/protocol/` return typed structs (`SendMessageReceipt`, `ActionAck`, `PollBatch`, `CloudMessagesPage`, `LastMsgsBatch`, `MuteSnapshot`, `QrScannedProfile`, `QrConfirmResult`) instead of raw `serde_json::Value`.
   - `src/core/` (`CoreEngine`, `CoreEvent`, `CoreImageData`) contains zero `egui` imports and drives both the GUI worker adapter (`src/gui/worker/`) and MCP/REST (`src/mcp/`).

### Mandatory module and boundary rules

1. **No `rusqlite` or local disk cache I/O inside `src/protocol/`.** The only exceptions are explicit credential persistence in `session/persistence.rs` and read-only media cache lookup in `messaging/stickers.rs`. All SQLite queries, migrations, and `threads_cache.json` writes belong in `src/storage/`.
2. **All service hosts live only in `src/protocol/endpoints.rs`.** Outbound HTTP endpoints should be declared in `src/protocol/registry/` and dispatched via `Session::api_get` or `Session::api_post`.
3. **One cohesive responsibility per file under domain subdirectories.** New protocol features must join `auth/`, `social/`, `messaging/`, `session/`, `registry/`, or `sync/` rather than adding root-level files or expanding `send.rs` or `threads.rs`. Internal helpers shared across siblings stay `pub(super)`.
4. **No duplicate wire or JSON helpers.** Reuse `crate::protocol::wire::*` (including `strip_vn_diacritics`), `crate::clock::now_ms`, and `crate::crypto::md5_hex_bytes` instead of reimplementing ad-hoc parsers.
5. **Clean cutover over shims.** Do not re-add deprecated wildcard re-exports; update callers directly to canonical domain paths.
6. **Integration fixtures vs. unit tests.** Keep focused unit tests inline under `#[cfg(test)] mod tests`; place multi-module integration and large binary or JSON fixture tests under `tests/protocol_*.rs`.

## Positive Consequences

- Isolates pure protocol parsing and crypto (`src/protocol/`) from SQLite and cache I/O (`src/storage/`), enabling offline unit tests without database setup (`INV-5`).
- Eliminates duplicated JSON coercion, `group_` stripping, and control-flattening helpers across `wire.rs` and domain submodules.
- Enforces typed return structs (`SendMessageReceipt`, `PollBatch`, `MuteSnapshot`) across `protocol/` boundaries.

## Negative Consequences / Risks

- Moving types out of monolithic files requires updating import paths across `core/`, `mcp/`, and integration tests in one wave.
- `CoreEngine` must coordinate fetch-then-persist pipelines explicitly rather than calling a single combined sync helper.

## Explicit Tradeoffs

- **Clean cutover vs. wildcard re-export shims.** Accept updating all callers directly to canonical domain paths rather than keeping legacy `pub use` shims to prevent split ownership and stale imports.
- **Strict `protocol/` vs. `storage/` split vs. convenience SQLite helpers.** Accept passing parsed batches through `CoreEngine` instead of letting `protocol/sync/` open `MessageStore` directly so protocol codecs remain pure and testable without SQLite.
