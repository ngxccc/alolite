---
status: Accepted
date: 2026-12-06
deciders: ngxccc
---

# 15. zBusiness Profile, Catalog/Product IPC Boundary, and Hardened Multipart Photo Upload

## Context

Issue `#192` adds zBusiness profile lookup (`12074 /api/social/friend/get-bizacc`, `12193 /api/enterprise/profiles`), Product Catalog & Product CRUD (`12031`, `12038`, `12073`, `12078`, `12079`, `12039`, `12057`, `12040`, `12041`, `12042`, `12127`), and product photo upload (`12036 /api/product/upload/photo`) to `alolite-core` and exposes them over the desktop IPC boundary.

Reusing two existing patterns verbatim introduces architectural and security defects:

1. **PR `#294` (`ServerAutoReply`) snapshot-cache IPC model does not generalize to paginated/keyed reads or uploads.** Auto-reply caches a single small rule list for the logged-in user and broadcasts `CoreEvent::ServerAutoReplyRulesSynced(snapshot)` on every read/write. By contrast, `12074` is keyed by arbitrary `fid`, `12038`/`12039` are paginated (`page`, `limit`, `last_product_id`, `has_more`), and `12036` returns a CDN photo URL needed immediately by a subsequent product mutation. Fire-and-forget `CoreCommand -> Result<(), CoreErrorDto>` + broadcast `CoreEventDto` without request correlation causes race conditions under concurrent uploads or rapid contact/catalog switching, while adding 13 flat variants to `CoreCommand` (already 74 variants) bloats the top-level IPC enum. Furthermore, `alolite-mcp` shares `CoreEngine` over local JSON-RPC (ADR-0013) without subscribing to Tauri events, so `CoreEngine` methods must return typed `Result<T>` values directly.
2. **`Session::post_multipart` (`protocol/session/transport.rs`) bypasses transport invariants.** It takes a single raw URL without `Session::request_with_candidates` host failover, attaches the `zpw_sek` cookie unconditionally without checking `is_zalo_cookie_host(url)` (`INV-2`), logs raw response text instead of `format_dev_response_preview`, and interpolates unredacted URLs (including `params=...`) into error strings.
3. **Unrestricted local-path upload over IPC is a file-exfiltration vector**, and coupling multi-photo upload inside `CreateProduct`/`UpdateProduct` leaves orphaned CDN assets on partial failure with no idempotent retry path.

- **Target Module**: `crates/alolite-core/src/protocol/business/{mod,profile,catalog,product}.rs`, `crates/alolite-core/src/protocol/registry/mod.rs`, `crates/alolite-core/src/protocol/wire.rs`, `crates/alolite-core/src/protocol/session/{transport,failover}.rs`, `crates/alolite-core/src/core/{ipc.rs,events.rs,engine/business.rs,engine/dispatch.rs}`
- **Issue Reference**: `#192`

## Decision

1. **Nested `CoreCommand::Business(BusinessCommand)` with `request_id`-correlated `CoreEventDto` and typed `CoreEngine` methods**:
   - Group zBusiness profile, catalog, product, and product-photo commands under a nested tagged enum `CoreCommand::Business(BusinessCommand)` (avoiding 13 new flat top-level variants on `CoreCommand` while preserving ADR-0010's single command dispatch boundary).
   - Every read and upload command carries a caller-supplied `request_id: String` echoed verbatim in the corresponding `CoreEventDto` result so concurrent uploads and rapid contact/catalog switches cannot clobber each other in the UI.
   - `CoreEngine` methods return typed `Result<T>` directly for `alolite-mcp` (ADR-0013) and unit/integration tests, while `dispatch_command` emits the correlated `CoreEvent` on success.
   - Keep catalog and product lists stateless in `CoreEngine` (no unbounded in-memory snapshot cache of paginated lists); optionally cache only `12074` (`get-bizacc`) in a bounded per-account LRU (max 128 entries, short TTL) cleared on logout/account switch (`INV-10`: zero network calls during `bootstrap_snapshot`).

2. **Decoupled `UploadProductPhoto` (`12036`) over a hardened `Session::api_post_multipart`**:
   - Expose `UploadProductPhoto` as a standalone command returning `{ photo_id, normal_url, hd_url, thumb_url }`. `CreateProduct` and `UpdateProduct` accept only pre-uploaded, validated `product_photos: Vec<String>` (max 5 URLs), making retries idempotent without orphaning CDN uploads on partial failure.
   - Add `Session::api_post_multipart` in `protocol/session/failover.rs` (backed by hardened multipart transport in `transport.rs`) that:
     - resolves hosts via `request_with_candidates(spec.domain.service_key(), ...)` (`ApiDomain::File` failover),
     - enforces `privacy.is_url_blocked` and gates `zpw_sek` with `is_zalo_cookie_host(url)` (`INV-2`),
     - redacts URLs (`RedactedUrl::redact`) and response previews (`format_dev_response_preview`) in logs and errors,
     - runs response decryption and shared `wire::check_envelope_error`.
   - Validate local file inputs inside `tokio::task::spawn_blocking` (`INV-3`): reject symlinks (`symlink_metadata`) and non-regular files, enforce a hard `<= 10 MiB` size cap via `metadata.len()` before reading into memory, verify image magic bytes (JPEG, PNG, or WebP — never trusting file extensions), and sanitize `fileName`.
   - Use `send2me_id` as `toid` for `12036`, falling back to `login.uin` when `send2me_id` is empty and failing fast with `InvalidInput` if both are empty.

3. **Clean-room wire contract, URL sanitization, and error classification**:
   - Use `Session::api_post` (`application/x-www-form-urlencoded` body `params=<encrypted>`) for all non-upload zBusiness profile and catalog/product endpoints (`12074`, `12031`, `12038`, `12073`, `12078`, `12079`, `12039`, `12040`, `12041`, `12127`).
   - Align request parameter keys with verified wire payloads (`12038`: `version_list_catalog`, `limit`, `last_product_id`, `page`; `12039`: `catalog_id`, `limit`, `version_catalog`, `last_product_id`, `page`; `12040`/`12041`: configurable `currency_unit` defaulting to `"₫"`).
   - Expose `12127` (`/api/prodcatalog/product/mdelete`, `product_ids: Vec<String>`) as the single canonical IPC product-deletion command (handling both single and batch deletes without duplicating `12042` on the IPC surface).
   - Keep `12057` (`/api/prodcatalog/product/view`) and `12193` (`/api/enterprise/profiles`) at the protocol layer with permissive `*WireData` parsing until live response fixtures confirm exact response schemas; do not lock speculative `12193` DTOs into Specta IPC bindings prematurely.
   - Validate all outbound/inbound `product_photos` and `catalog_photo` URLs as `https://` on allowlisted Zalo photo CDN hosts, and reject path-traversal/scheme injection (`..`, leading `/`, `@`, `://`) in relative `path` and `cta_catalog` segments under `https://catalog.zalo.me/`.
   - Promote `check_envelope_error` from `protocol/business/auto_reply.rs` to `protocol/wire.rs` so all business/catalog/upload parsers share one outer+nested error envelope check, and classify non-zBusiness server rejections explicitly in `CoreErrorCode` rather than falling back to `Internal`.

## Positive Consequences

- Preserves ADR-0010 (single command dispatch boundary) and ADR-0013 (direct `CoreEngine` `Result<T>` APIs for `alolite-mcp`) without bloating the top-level `CoreCommand` enum or introducing unbounded in-engine caches.
- Fixes pre-existing `INV-2` cookie-gating, log-redaction, and failover gaps in multipart uploads via reusable `Session::api_post_multipart`.
- Eliminates orphaned CDN uploads on partial product-save failure and mitigates arbitrary local file exfiltration and SSRF/XSS via photo URLs.
- Keeps unverified `12193` response schemas out of generated TypeScript IPC types until confirmed by captured fixtures.

## Negative Consequences / Risks

- Desktop UI callers must correlate `request_id` on `CoreEventDto` for zBusiness reads and photo uploads (slightly more frontend glue than direct request-response `#[tauri::command]` wrappers).
- Decoupled upload requires a two-step client flow (`UploadProductPhoto` then `CreateProduct`/`UpdateProduct`).
- `12036` uses single-chunk upload (`totalChunk: 1, chunkId: 1`); if upstream enforces a stricter single-chunk byte cap below `10 MiB`, the client cap will need tuning after live verification.

## Explicit Tradeoffs

- **Nested `CoreCommand::Business` + `request_id` events vs. PR `#294` full-snapshot caching vs. direct Tauri read commands.** Full-snapshot caching breaks down for paginated catalogs/products and arbitrary `fid` lookups. Direct Tauri read commands reduce frontend glue but split one domain across two IPC surfaces and add pass-through boilerplate in `alolite-desktop`. Nested `CoreCommand::Business` with `request_id` keeps one uniform IPC contract while letting `CoreEngine` return `Result<T>` directly for MCP.
- **Decoupled `UploadProductPhoto` (validated local path) vs. coupled `files` in product mutations vs. raw `Vec<u8>` over JSON IPC.** Coupled uploads orphan CDN photos on partial failure; raw `Vec<u8>` bloats JSON payloads 3–4× and risks breaching ADR-0013's `16 MiB` local IPC line cap. Decoupled path upload with `spawn_blocking` symlink/size/magic-byte validation balances safety, memory overhead, and retry idempotency.
- **Canonical `12127` (`mdelete`) and protocol-only `12193` vs. exposing all 14 endpoints immediately on IPC.** Consolidating delete onto `12127` avoids duplicate IPC commands, and holding `12193` off Specta IPC until response fixtures exist avoids breaking TypeScript contracts later.
