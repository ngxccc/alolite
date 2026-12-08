# API, IPC, and error handling standards

This project is a client, not a server. Its external and internal boundaries are:

| Boundary            | Direction     | Module                                                                                                 |
| :------------------ | :------------ | :----------------------------------------------------------------------------------------------------- |
| **Zalo HTTP API**   | outbound      | `protocol/session/`, `protocol/registry/`, `protocol/auth/`, `protocol/social/`, `protocol/messaging/` |
| **Zalo WebSocket**  | bidirectional | `protocol/socket.rs`, `protocol/registry/ws.rs`                                                        |
| **UI and Core IPC** | in-process    | `crates/alolite-core/src/core/` (`CoreEngine` / `CoreEvent`) + `crates/alolite-desktop/` (Tauri IPC)   |

Local filesystem persistence lives in `crates/alolite-core/src/storage/` and `crates/alolite-core/src/protocol/session/persistence.rs`.

---

## 1. Outbound HTTP conventions

- **Hosts come from `crates/alolite-core/src/protocol/endpoints.rs` only.** No literal `*.zalo.me` or `*.zaloapp.com` URLs elsewhere.
- **Command IDs and paths belong in `crates/alolite-core/src/protocol/registry/`.** Invoke via `Session::api_get` or `Session::api_post`; reuse `crates/alolite-core/src/protocol/wire.rs` for JSON unwrapping, `group_` stripping, and control flattening.
- **Every request follows one path.** Build params, apply `ParamCipher v2` (`param_cipher.rs`), compute `signkey` (`crypto.rs`), attach session cookies, and send.
- **No ad-hoc `reqwest::Client` per call.** Reuse the shared client so cookies and TLS config stay consistent.
- **Timeouts are explicit.** Set a timeout on every request; avoid unbounded awaits.
- **Response parsing is strict.** Decode HTTP responses and WebSocket payloads into `serde` `*WireData` structs with `#[serde(default)]`, `wire_identity`, and `unwrap_data`, not ad-hoc `Value` walks. Live ephemeral push parsers (such as typing status) must support `act_type` on `601` (`CTRL_PUSH_CTRL`) and exclude offline pull commands (`603` `CTRL_PULL_CTRL`) so reconnect replays never emit stale live state.

### Response envelope

Zalo responses use `{ error_code, error_message, data }`. Parse once, then branch:

| `error_code`   | Meaning                       | Handling                                                                   |
| :------------- | :---------------------------- | :------------------------------------------------------------------------- |
| `0`            | Success                       | Return typed `data`.                                                       |
| `18012`        | QR scanned, not yet confirmed | Keep long-polling; no user error.                                          |
| `18022`        | Invalid signature             | Bug: wrong `signkey` parameter set. Do not retry; log and fix.             |
| `18060`        | Invalid encryption protocol   | Bug: request bypassed `ParamCipher v2`. Do not retry.                      |
| `600` / `-102` | `zpw_sek` missing or expired  | Fail closed: clear session, restart QR login.                              |
| `114`          | Invalid parameter type        | Bug: malformed nested JSON. Do not retry.                                  |
| `161`          | Invalid or inaccessible group | Poll create (`12080`): invalid group. Do not retry.                        |
| `212`          | Quick message item not found  | Quick message update/delete (`12026`/`12032`): trigger `version=0` resync. |
| `821`          | Quick message quota exceeded  | Quick message create (`12029`): fail closed; do not retry.                 |
| `429`          | Rate limited                  | Back off exponentially; show a retry hint.                                 |

The canonical `error_code` table lives in `re-notes/specs/command-registry.md`. Keep both tables in sync when a new code is observed.

---

## 2. Error taxonomy

Use `anyhow::Result` at module boundaries. Add typed errors only where callers must branch on the cause.

| Category      | Examples                                       | Retry?              | User message                      |
| :------------ | :--------------------------------------------- | :------------------ | :-------------------------------- |
| `Network`     | DNS, TLS, timeout, socket reset                | Yes, with backoff   | "Mất kết nối, đang thử lại…"      |
| `Auth`        | expired `zpw_sek`, invalid credentials         | No                  | Prompt re-login                   |
| `Protocol`    | bad `signkey`, cipher mismatch, decode failure | No (bug)            | Log + generic error               |
| `RateLimit`   | `429`                                          | Yes, honoring delay | "Thao tác quá nhanh, thử lại sau" |
| `Io`          | SQLite, file, media read/write                 | Conditional         | Context-specific                  |
| `Unsupported` | missing `ffmpeg`, missing audio device         | No                  | Actionable hint                   |

Rules:

- **No `unwrap()` or `expect()` on network, parse, file, or user-input paths.** Allowed in tests and in compile-time invariants with a message.
- **`?` over manual matching.** Add `.context("...")` when the error crosses a module boundary.
- **Never swallow errors silently.** `let _ = ...` is allowed only for best-effort cleanup, and requires a Tier 2 comment. Do not turn a fallible operation into an ignored `bool` or `Option` return; log rejections and early-returns at `Warn`/`Error` via `logger::log_tag` or `logger::log_error` unless the path is an intentional stale-epoch cancellation.
- **Never include secrets in error text.** Omit cookies, `zpw_sek`, `zpw_enk`, tokens, and raw `session.json` fragments.
- **User-facing messages are Vietnamese; log messages are English.**

---

## 3. Retry and backoff

- Retry only `Network` and `RateLimit` categories.
- Exponential backoff with jitter: `250ms`, `500ms`, `1s`, `2s`, capped at 8s, max 4 attempts.
- Honor `Retry-After` and `429` delay when present.
- Never retry:
  - Auth failures (must re-authenticate instead).
  - Protocol bugs (`18022`, `18060`, `114`).
  - Non-idempotent operations without a stable idempotency key.
- Background polling (`POLL_SECS`) is not a retry loop; log failures and schedule the next tick.

---

## 4. Idempotency

- Client-generated message IDs are created once per user action and reused across retries; never regenerate on retry.
- Local persistence is idempotent by `msg_id` (`INSERT OR IGNORE`), so re-delivery cannot duplicate history (INV-4).
- Optimistic UI rows reconcile by local message ID; a server echo updates the row instead of inserting a second one.

---

## 5. WebSocket conventions

- Command IDs are constants in `crates/alolite-core/src/protocol/registry/ws.rs`; never inline magic numbers.
- A push frame is acknowledged and parsed without blocking the read loop; heavy decoding moves to `spawn_blocking`.
- Reconnect uses jittered backoff and re-authenticates before resubscribing.
- Unknown frame types are logged and skipped, never fatal.

---

## 6. UI and worker IPC

- The UI thread sends `WorkerCmd` and renders `WorkerEvent`; it never performs I/O (INV-3).
- One command variant maps to one user intent. Do not add a generic `Do(String)` escape hatch.
- Every command or async auth flow that can fail emits a terminal event (success or error) and never drops a `false`/`None` failure silently; the UI must not hang on a dropped command.
- Long-running tasks report progress events rather than blocking the channel.
- Channels are unbounded today for UI responsiveness; any producer that can flood must rate-limit at the source.

---

## 7. Local persistence boundary

- `crates/alolite-core/src/storage/` (`MessageStore`, `sync_ingest`) returns `anyhow::Result`; callers decide whether the failure is fatal.
- A failed history write must never block message delivery or UI rendering.
- Schema and migration rules: `docs/standards/database-and-migrations.md`.

---

## 8. Two-tier architecture and code as SSOT

AloLite separates upstream server wire responses from in-process frontend IPC:

### Tier 1: upstream wire protocol (`protocol/`)

- **Audience.** Core protocol engineers working in `crates/alolite-core/src/protocol/`.
- **SSOT.** Rust `serde::Deserialize` structs (`ZaloWireEnvelope`, `SendMessageReceipt`, `ActionAck`, `PhoneLookupResult`, `ChatMessage`).
- **Documentation.** HTTP and WebSocket wire schemas and sanitized JSON references live in `re-notes/specs/*.md`, with the command catalog in `re-notes/specs/command-registry.md` and index in `re-notes/README.md`. Source comments follow `docs/standards/code-comment-taxonomy.md`. Upstream schemas stay excluded from public AloLite web documentation per `docs/standards/compliance-and-ip.md`.
- **Isolation.** The UI thread and frontend React code never see or parse raw Zalo wire payloads.

### Tier 2: frontend IPC and state contracts (`core/ipc/` and `apps/desktop`)

- **Audience.** Desktop frontend engineers working in `apps/desktop/` (React and TypeScript).
- **SSOT.** Rust IPC event projection `CoreEventDto` and snapshot `CoreBootstrapSnapshot`.
- **Automated codegen.** Generated via `specta` from Rust structs to `apps/desktop/src/shared/types/ipc.generated.ts`. JSDoc comments on Rust structs propagate to IDE tooltips.
- **Drift prevention.** Verified in CI by `cargo test -p alolite-core --test ipc_types_sync`. Modifying Rust IPC structs without regenerating TypeScript types fails the test.

### Wire struct convention for Tier 1

Every protocol function that reads an upstream JSON response names its payload with a typed
`*WireData` struct instead of walking `serde_json::Value` inline.

| Rule                         | Detail                                                                                                                                                                                                                                                                                                |
| :--------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Location**                 | Same module as the endpoint function (e.g. `social/friends.rs`).                                                                                                                                                                                                                                      |
| **Name**                     | `<Thing>WireData` (e.g. `LastOnlineWireData`, `GroupProfileWireData`).                                                                                                                                                                                                                                |
| **Derives**                  | `#[derive(Debug, Clone, Default, Serialize, Deserialize)]` + `#[serde(default)]`.                                                                                                                                                                                                                     |
| **Field mapping**            | Mirror the raw Zalo keys with `#[serde(rename = "...")]` / `#[serde(alias = "...")]`.                                                                                                                                                                                                                 |
| **Type-inconsistent fields** | Keep the field as `Option<serde_json::Value>` and expose a typed accessor using the existing `protocol::wire` helpers (`val_i64`, `val_u64`, `pick_str`, `unwrap_data`). Never add new ad-hoc coercion.                                                                                               |
| **Comments**                 | Follow `docs/standards/code-comment-taxonomy.md`: zero `///` on private `*WireData` structs, opt-in 1 to 3 line `///` contract (max 6) on `pub` items only when types or names cannot express an invariant or wire quirk, and keep wire schemas and sanitized JSON examples in `re-notes/specs/*.md`. |
| **Constructor**              | `pub fn from_value(v: &Value) -> Self { serde_json::from_value(v.clone()).unwrap_or_default() }`; the parse must never fail, so an unexpected scalar cannot silently turn a payload into `Default`.                                                                                                   |
| **Envelope head**            | Use `wire::ErrorEnvelopeWireData` instead of reading `error_code` / `error_message` inline. `code()` treats a missing code as success (`0`); use `code_opt()` when "absent" must stay distinct from `0`.                                                                                              |
| **Shared coercion**          | Multi-alias lookups keep `wire::pick_str`; an already-selected field uses `wire::field_str` so alias order lives in the accessor.                                                                                                                                                                     |
| **Behaviour**                | Behaviour-preserving: no public signature change, no change to emitted values.                                                                                                                                                                                                                        |

Reference implementations: `protocol/social/friends.rs` (`FriendWireData`,
`PhoneProfileWireData`), `protocol/messaging/polling/parse.rs` (`ChatMessageWireData`,
`QuoteWireData`), `protocol/messaging/unread/mute.rs` (`MuteSnapshotWireData`).

---

## 9. Review checklist

- [ ] No hardcoded host outside `endpoints.rs`.
- [ ] New request uses the standard cipher/sign path.
- [ ] Error branch added for any new `error_code`.
- [ ] Retries limited to idempotent / transient failures.
- [ ] No secret in logs, errors or issue reports.
- [ ] New `WorkerCmd` has a matching completion event.
- [ ] Rust IPC changes re-generate and pass `cargo test -p alolite-core --test ipc_types_sync`.
