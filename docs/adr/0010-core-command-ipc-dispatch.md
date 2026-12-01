---
status: Accepted
date: 2026-12-01
deciders: ngxc
---

# 10. Consolidated `CoreCommand` Tauri IPC Dispatch

## Context

`crates/alolite-desktop/src/commands.rs` (689 lines) exposes 61 individual `#[tauri::command]` wrappers that forward calls 1:1 to `CoreEngine`, mirrored by 61 wrappers in `apps/desktop/src/shared/api/ipc.ts` (223 lines). Adding one user action requires editing 5–6 files, `commands.rs` leaks `MessageStore::PRELOAD_MSGS` orchestration into the Tauri adapter, and commands return `Ok(())` even when `CoreEngine` rejects an action synchronously.

- **Target Module**: `crates/alolite-core/src/core/ipc.rs`, `crates/alolite-desktop/src/commands.rs`, `apps/desktop/src/shared/api/ipc.ts`
- **Spec Reference**: `docs/design/architecture-deepening-train.md`

## Decision

Replace the 61 shallow pass-through action commands in `alolite-desktop` with a single Specta-typed `CoreCommand` enum in `alolite-core::core::ipc`, dispatched through one `dispatch_command` Tauri command that returns `Result<(), CoreErrorDto>` on synchronous precondition failures (while keeping typed read queries `bootstrap_state` and `get_dev_diagnostics` separate). `alolite-cli` REST and MCP HTTP/JSON-RPC endpoints remain independent to preserve external contracts.

## Positive Consequences

- Collapses 61 shallow Tauri wrappers into one typed dispatch seam, reducing cross-crate boilerplate per action.
- Moves storage orchestration (`MessageStore::PRELOAD_MSGS` on phone sync) back inside `CoreEngine`.
- Gives frontend callers deterministic `Err(CoreErrorDto)` feedback on synchronous precondition failures (`NotLoggedIn`, `CallAlreadyActive` per `INV-7`).

## Negative Consequences / Risks

- Requires regenerating Specta TypeScript bindings (`apps/desktop/src/shared/types/ipc.generated.ts`) and updating `apps/desktop/src/shared/api/ipc.ts` in lockstep.
- Coarse command dispatch reduces per-command Tauri capability granularity unless capabilities are scoped at the `CoreCommand` level later.

## Explicit Tradeoffs

- **Unified `CoreCommand` Enum vs. Per-Action `#[tauri::command]` Functions**: Accept one larger tagged enum at the Tauri seam to eliminate 61 shallow wrappers and centralize precondition error handling.
- **Desktop-Only `CoreCommand` vs. Unifying `alolite-cli` REST/MCP**: Keep `alolite-cli` REST and MCP handlers independent so headless HTTP/JSON-RPC contracts do not couple to desktop UI command shapes.
