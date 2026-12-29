# E2E Testing Standard

AloLite uses a **3-tier E2E testing architecture** so every pull request gets fast, deterministic coverage without depending on live third-party Zalo servers, while still providing an explicit live-contract smoke suite for manual protocol verification.

## Tier Overview

| Tier                                   | Location                                          | Runtime & Network                          | CI Execution               | Purpose                                                                                                               |
| -------------------------------------- | ------------------------------------------------- | ------------------------------------------ | -------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| **Tier 1: Hermetic Core E2E**          | `crates/alolite-core/tests/core_e2e/`             | Offline (`< 1s`), loopback `127.0.0.1:0`   | Every PR (`cargo nextest`) | Real `CoreEngine`, real `zpw_enk` AES-128-CBC wire crypto, real SQLCipher DB, and `CoreEvent` stream                  |
| **Tier 2: Desktop UI E2E**             | `apps/desktop/test/e2e/`                          | Offline (`~10s`), headless Chromium + Vite | Every PR (`frontend` job)  | Real React/TipTap UI hydrated through `tauri-mock.helper.ts` against typed `CoreBootstrapSnapshot` and `CoreEventDto` |
| **Tier 3: Opt-In Live Contract Smoke** | `crates/alolite-core/tests/core_contract_live.rs` | Live Zalo network, **read-only**           | Manual / opt-in only       | Verifies live session, profile, account settings, and label endpoints against upstream Zalo protocol drift            |

## Running Tests Locally

```bash
# Tier 1: Hermetic Rust Core E2E
bun run test:e2e:core

# Tier 2: Desktop UI E2E (Playwright Chromium)
bun run test:e2e

# Tier 3: Opt-In Live Zalo Read-Only Contract Smoke (requires local logged-in session)
ALOLITE_LIVE_SMOKE=1 bun run test:e2e:live
```

Optional environment variables for Tier 3:

- `ALOLITE_LIVE_SMOKE=1` — Required runtime guard (if unset, every live test prints `SKIP:` and exits `0`).
- `ALOLITE_QC_UIN=<uin>` — Target a specific saved multi-account profile instead of the default session file.

## Authoring Rules

### Tier 1 (`crates/alolite-core/tests/core_e2e/`)

- Keep all helpers inside the `core_e2e/` directory integration test so Cargo compiles a single binary with zero `dead_code` warnings under Clippy `-D warnings`.
- Never use `tokio::time::sleep()` for synchronization; assert directly on `CapturedRequest`, `RecordingEventSink`, and SQLCipher rows (`db_assert.rs`).
- Keep every test function and helper concise (`<= 120` lines) to stay comfortably under the workspace Clippy `too_many_lines` threshold.

### Tier 2 (`apps/desktop/test/e2e/`)

- Always install the Tauri v2 runtime mock via `installTauriMock(page, ...)` and construct fixtures with `chat-fixtures.ts` (`CoreBootstrapSnapshot`, `Thread`, `ChatMessage`).
- Never use fixed `waitForTimeout()` delays; synchronize deterministically with `waitForInvoke`, `waitForSelector`, and `waitForFunction`.
- Keep tests independent: each test opens a fresh page and closes it in a `finally` block.

### Tier 3 (`crates/alolite-core/tests/core_contract_live.rs`)

- **Dual opt-in required**: Every test must carry `#[ignore = ...]` AND check `ALOLITE_LIVE_SMOKE=1` at runtime.
- **Strictly read-only**: Never send messages, mutate contacts, or alter account state in `core_contract_live.rs`.
- **Zero secret or PII logging**: Never print cookies, `zpw_sek`, `zpw_enk`, phone numbers, display names, or message bodies — log only status codes, booleans, lengths, and counts.
- Always run with `--test-threads=1` to avoid triggering upstream rate limits.

## Mandatory E2E Policy for `feat` PRs

To prevent future refactors from silently breaking shipped features, CI enforces `scripts/pr-feat-e2e-gate.ts` on every pull request whose title starts with `feat`:

- **Rust production changes** (`crates/*/src/**/*.rs`) must add or update **Tier 1** E2E coverage (`crates/alolite-core/tests/core_e2e/` or `crates/*/tests/*_e2e.rs`).
- **Desktop UI production changes** (`apps/desktop/src/**/*.{ts,tsx}`) must add or update **Tier 2** E2E coverage (`apps/desktop/test/e2e/*.spec.ts`).
- **Cross-layer features** touching both Rust and Desktop UI must include **both** Tier 1 and Tier 2 E2E tests.
- **Explicit exemption (scaffolding / driver-only PRs)**: If a `feat` PR genuinely has no user-facing or wire-level E2E entrypoint yet, declare `E2E-Exempt: <concrete justification (>= 10 chars)>` in the PR body. CI will pass with a visible warning and summary entry for reviewers.
