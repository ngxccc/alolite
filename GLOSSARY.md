# Glossary

Ubiquitous language for `alolite`. Use these terms verbatim in issues, ADRs, tests, and code identifiers. Do not drift to synonyms.

This glossary keeps protocol vocabulary, UI vocabulary, and storage vocabulary aligned. Update it via `/domain-modeling` when a term is resolved or renamed.

## Session and authentication

| Term               | Definition                                                                                                                     | Avoid                        |
| :----------------- | :----------------------------------------------------------------------------------------------------------------------------- | :--------------------------- |
| **Session**        | Authenticated Zalo identity persisted in `session.json` containing cookies, `zpw_sek`, `zpw_enk`, IMEI, and user info.         | "login state", "auth blob"   |
| **`zpw_sek`**      | Server-issued session cookie proving an authenticated session, attached to every `*.zaloapp.com` and `*.chat.zalo.me` request. | "session key"                |
| **`zpw_enk`**      | Base64-encoded encryption key used to derive the AES key for `params`.                                                         | "encryption key" (ambiguous) |
| **QR login**       | Login by scanning a QR code, then long-polling `pc-status` until the phone confirms.                                           | "scan login"                 |
| **Password login** | Login with phone number and password via `PasswordCipher`.                                                                     | "manual login"               |

## Protocol

| Term                 | Definition                                                                                                                                                                                              | Avoid                    |
| :------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | :----------------------- |
| **ParamCipher v2**   | Request parameter encoding scheme (`src/protocol/param_cipher.rs`) required by the server.                                                                                                              | "param encryption"       |
| **`signkey`**        | MD5-based signature over selected request parameters (`src/protocol/crypto.rs`), bound to a timestamp or tag.                                                                                           | "checksum", "hash"       |
| **Command registry** | Sorted 437-endpoint HTTP `commandId` catalog and WebSocket `cmd` catalog in `src/protocol/registry/`, dispatched via `Session::api_get` or `Session::api_post`.                                         | "inline endpoint string" |
| **Service map**      | Server-provided `zpw_service_map_v3` mapping logical services (`chat`, `group`, `file`, and others) to hosts, managed by `Domains` (`src/protocol/session/domains.rs`) and `src/protocol/endpoints.rs`. | "host list"              |
| **`error_code`**     | Numeric status inside Zalo JSON responses, classified into `SessionError` or `SessionStatus` (`src/protocol/session/status.rs`). `0` means success.                                                     | "status"                 |
| **Push / Pull**      | WebSocket message classes (`src/protocol/registry/ws.rs`): `501` and `521` push, `510` and `511` pull, `601` to `604` control.                                                                          | "socket message"         |
| **Poll cursor**      | Per-account long-poll watermark (`PollState`: `last_action_id`, `last_action_id_other`, and queue cursors) persisted in `Store` to resume `getChatFromPolling` without replaying from `"1"`.            | "sync token", "offset"   |

## Chat domain

| Term                 | Definition                                                                                                                                                                                              | Avoid                                              |
| :------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | :------------------------------------------------- |
| **Thread**           | A 1:1 user or group conversation (`src/protocol/messaging/threads.rs`), identified by `thread_id`.                                                                                                      | "chat", "conversation" (when the ID matters)       |
| **Message**          | One chat entry (`ChatMessage`) with `msg_id`, `thread_id`, sender, timestamp, type, and raw JSON.                                                                                                       | "text"                                             |
| **Local message ID** | Monotonic client-generated ID (`wire::next_client_message_id`) used to reconcile optimistic UI rows (`MessageIdentityIndex`) with server echoes.                                                        | "temp id"                                          |
| **Recall**           | Server-side removal of a message for all participants (`messaging::send::recall_message`); when `preserve_recalled_messages` is enabled, local prior content may be retained with `is_recalled = true`. | "delete" (that is local-only)                      |
| **Delete for me**    | Local-only removal (`messaging::send::delete_message_for_me`) mirrored into SQLite.                                                                                                                     | "recall"                                           |
| **ZDB4.0 / BinNet**  | Mobile Sync V1 encrypted archive container (`sync::zdb4`) and SQLite attachment/quote TLV blob (`sync::bin_net`), ingested into SQLite by `storage::sync_ingest`.                                       | "raw backup dump"                                  |
| **Read point**       | Monotonic watermark (`last_seen_id` in `UnreadState`) marking the newest seen message in a thread.                                                                                                      | "read receipt" (outbound action), "unread counter" |

## Runtime

| Term                                  | Definition                                                                                                                                                                                                                      | Avoid                                |
| :------------------------------------ | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | :----------------------------------- |
| **CoreEngine**                        | UI-independent Tokio runtime (`crates/alolite-core/src/core/`) owning `Session`, WebSocket and polling loops, SQLite, and MCP/REST. `crates/alolite-desktop` and `alolite-mcp` act as thin adapters.                            | "backend", "service"                 |
| **UI thread**                         | The Tauri WebView event loop (`apps/desktop/src/`), which must never block on I/O.                                                                                                                                              | "frontend"                           |
| **Store**                             | Local SQLite database managed by `MessageStore` (`crates/alolite-core/src/storage/`), paired with a fast-startup JSON snapshot in `storage::thread_cache`.                                                                      | "cache" (cache is non-authoritative) |
| **Mutation outbox**                   | Per-account SQLCipher table (`pending_mutations`, schema v5+) coalescing offline `setmute`, `pin`, `mark_unread`, `set_archived`, and `set_archived` toggles by `(entity_id, op_kind)` for pull-first reconnect reconciliation. | "retry queue", "offline log"         |
| **Priority / Other (`archivedchat`)** | Binary server-backed inbox classification (`12076`/`12077` on `ApiDomain::Label`, gated by `archived_chat_status`) separating Priority (`Ưu tiên`) from Other (`Khác`); hidden threads never surface in Other.                  | "custom folders", "3-tab archive"    |
| **Reaction read point**               | Monotonic per-thread reaction cursor (`last_seen_react_id`, schema v7) gating unread-reaction jump candidates and synchronized via `12448`/`12449` (`react_seen`) and `CLEAR_UNREAD_TYPE.REACTION` (`type == 1`).               | "reaction badge", "emoji cursor"     |

## Product and workspace naming

| Term                  | Definition                                                                                                                                                       | Avoid                                                                |
| :-------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------- |
| **`AloLite`**         | Canonical product display name for user-facing UI, window title, desktop entry name, notifications, and documentation headers.                                   | "Alolite", "AloLite Linux", "Alolite Linux", "Alo-Lite"              |
| **`alolite`**         | Base data directory (`~/.local/share/alolite`, `%LOCALAPPDATA%\alolite`), system desktop entry file name (`alolite.desktop`), and root npm package name.         | "alo-lite", "alolite-cli" (when referring to a binary)               |
| **`alolite-desktop`** | GUI binary name (`target/release/alolite-desktop`), Tauri host crate name (`crates/alolite-desktop`), and desktop UI package name (`apps/desktop/package.json`). | "alolite-ui", "@alolite/desktop", "AloLite Desktop" (as binary name) |
| **`alolite-core`**    | UI-independent Rust core crate (`crates/alolite-core`).                                                                                                          | "core", "alolite_core"                                               |
| **`alolite-mcp`**     | Headless MCP stdio server binary (`target/release/alolite-mcp`) in `crates/alolite-core` (`src/bin/alolite-mcp.rs`).                                             | "alolite-cli", "alolite-bin", "alolite" (as binary name)             |

## Desktop UI shell

| Term               | Definition                                                                                                                                                     | Avoid                            |
| :----------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------- |
| **NavRail**        | Far-left 64px vertical navigation rail (`features/navigation/components/nav-rail.tsx`) switching sections, sync status, and settings.                          | "left bar", "icon menu"          |
| **ThreadsSidebar** | 300px conversation list column (`features/threads/components/threads-sidebar.tsx`) with `Ctrl+K` / `Cmd+K` search, `Tất cả` and `Chưa đọc` tabs, and filters.  | "chat list", "left drawer"       |
| **ChatArea**       | Flexible (`1fr`) main conversation column (`features/chat/components/chat-area.tsx`) containing `ChatHeader`, `PinnedBar`, message list, and `Composer`.       | "main pane", "chat window"       |
| **InfoDrawer**     | 300px right-hand thread inspector (`features/threads/components/info-drawer.tsx`) with quick actions, group members, and `Ảnh`, `File`, and `Link` media tabs. | "right sidebar", "details modal" |
| **PinnedBar**      | Single-line pinned message banner (`features/chat/components/pinned-bar.tsx`) below `ChatHeader`.                                                              | "pin header", "announcement bar" |
| **Composer**       | Bottom message input bar (`features/chat/components/composer.tsx`) with reply preview, link preview, sticker picker, and attachment upload.                    | "input box", "message bar"       |

## Voice and call domain

| Term                 | Definition                                                                                                                                            | Avoid                         |
| :------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------- | :---------------------------- |
| **ZRTC**             | Zalo's custom UDP call transport: `0x01`/`0x02` ZRTP control frames, `0x03..0x0f` relay media datagrams, and `0x7f` direct P2P extension packets.     | "WebRTC", "standard SIP/RTP"  |
| **CallSession**      | Single active 1-1 audio call lifecycle (`Idle`, `OutgoingRinging`, `IncomingRinging`, `Connecting`, `Active`, `Ending`) coordinated by `CallManager`. | "call object", "voice thread" |
| **NetEq Buffer**     | Adaptive jitter buffer decoding 20/40/60 ms Opus packets into a 1920-sample scratch buffer and draining 20 ms (`320`-sample) ticks via `carry_pcm`.   | "ring buffer", "audio queue"  |
| **Network Handover** | P2P-to-Relay failover sequence (`0x7f kind=5 subCmd=2` + `REQ_FORWARD subCmd=2` + `CHANGE_ADDRESS cmd=14`) triggered on local IPv4 route change.      | "reconnect", "ICE restart"    |

## Business and catalog domain

| Term                   | Definition                                                                                                                                                         | Avoid                              |
| :--------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------- | :--------------------------------- |
| **zBusiness account**  | Commercial Zalo account tier with a business profile (`bizPkg`, category, description, address, website, email) and access to catalogs and server-side auto-reply. | "business user", "pro account"     |
| **Catalog**            | Named collection of product items owned by a zBusiness account, optionally carrying a cover photo and a relative storefront path under `catalog.zalo.me`.          | "shop", "category", "folder"       |
| **Product item**       | Single catalog entry containing a name, string-formatted price, currency unit, description, and up to five uploaded product photo URLs.                            | "listing", "SKU", "good"           |
| **Product photo**      | Image asset uploaded to the file service and referenced by its returned CDN URL inside a product item or catalog cover.                                            | "attachment", "product image blob" |
| **Enterprise profile** | Organization-level account profile record retrieved in batches for enterprise-tier accounts, distinct from a personal zBusiness profile.                           | "company bizacc", "org user"       |

## Invariants

Domain invariants are tagged `INV-N` here and referenced verbatim from code and tests.

- **INV-1.** No request leaves the process without `ParamCipher v2` encoding and a valid `signkey`.
- **INV-2.** `session.json` is never logged, committed, or transmitted outside Zalo endpoints.
- **INV-3.** The UI thread never performs blocking I/O. SQLite queries and `ZDB4.0` unpacking execute on `spawn_blocking` inside the worker.
- **INV-4.** A message row is idempotent by `msg_id`. Re-delivery never duplicates history.
- **INV-5.** `crates/alolite-core/src/protocol/` handles only protocol logic, crypto, and wire parsing. SQLite (`rusqlite`) and `threads_cache.json` persistence live only under `crates/alolite-core/src/storage/`.
- **INV-6.** A thread's `last_seen_id` is monotonic and never regresses to an older numeric message ID, and `PollState` advances atomically in the same SQLite transaction as the ingested messages.
- **INV-7.** At most one `CallSession` is active at any time under the Single-Call Invariant. Duplicate `callId` invites are deduplicated, and concurrent incoming calls while non-`Idle` are rejected.
- **INV-8.** Call media uses SRTP (`srtpMode: 1`, `AES-128-CM + HMAC-SHA1-80`) by default, and raw SRTP keys, unredacted peer IPs, and PCM audio are never written to logs.
- **INV-9.** UDP media sockets and audio I/O threads never hold the `CoreEngine::session` mutex. Signaling borrows `Session` only for transient HTTP requests.
- **INV-10.** `CoreEngine::bootstrap_snapshot` performs zero blocking network I/O, offline state mutations (`setmute`, `pin`, `mark_unread`, `set_archived`) coalesce per `(entity_id, op_kind)` in SQLCipher, and reconnect reconciliation pulls authoritative server state first and drops stale local mutations whenever `server_ts > client_updated_at_ms`.
