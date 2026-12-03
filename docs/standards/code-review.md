# Code review standards

Repo-specific overrides and structural invariants for `/code-review` (complements `.agents/skills/code-review/references/layered-risk-checklist.md`).

## Tool and noise boundaries

- **Exclude generated artifacts from primary diff.** Omit `apps/desktop/src/shared/types/ipc.generated.ts`, `Cargo.lock`, `bun.lock`, and `apps/desktop/dist/**`.
- **Skip tool-enforced checks.** Leave Rust formatting and lints to `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`, and TypeScript formatting, lints, and types to `bun run check` (`tsc --noEmit`, `oxlint --type-aware`, `lint:tailwind`, `oxfmt --check`).
- **Spot-check generated contracts.** Inspect `apps/desktop/src/shared/types/ipc.generated.ts` when Rust `specta` DTOs (`CoreEventDto`, Tauri commands) change.

## Repo-specific overrides

- **Pure protocol vs. storage boundary.** `crates/alolite-core/src/protocol/` must never import `rusqlite`, and `crates/alolite-core/src/storage/` must never import `Session` or perform HTTP requests (`ADR-0002`).
- **Single outbound HTTP and host SSOT.** All host URLs live in `crates/alolite-core/src/protocol/endpoints.rs`, command IDs live in `crates/alolite-core/src/protocol/registry/`, and outbound requests go through `Session::api_get` or `Session::api_post` (`ParamCipher v2`, `signkey`, cookie attachment). Reuse `wire.rs` helpers (`unwrap_data`, `pick_str`, `strip_group_prefix`) instead of ad-hoc JSON walks.
- **No blocking on the UI thread (INV-3).** Network, SQLite, crypto, and image decoding live inside `CoreEngine` (`crates/alolite-core/src/core/`); `crates/alolite-desktop` and `apps/desktop` only invoke Tauri commands and consume `CoreEventDto`s.
- **UI icon and primitives SSOT.** `apps/desktop` uses `lucide-react` and embedded PNG assets (never raw keyboard emojis) and composes controls from `apps/desktop/src/shared/ui/` (`@base-ui/react`, `ADR-0007`) and Zustand domain stores (`ADR-0006`).
- **No silent error swallowing.** `let _ = ...` is allowed only for best-effort cleanup with a Tier 2 comment (`docs/standards/api-design-and-error-handling.md`).

## Design and structural invariants

- **Model the domain and type discipline.** Encode stateful logic and repeated shape assumptions in explicit state machines, tables or registries, or typed wire structs so illegal states are unrepresentable; parse external Zalo wire payloads at boundaries and keep domain logic pure.
- **Minimize reader load and subtract first.** Remove dead weight before adding abstractions, collapse one-caller wrappers, and shrink mutable scope.
- **Clean cutover (migrate and delete in one wave).** When introducing a new internal API or target architecture, migrate all callers and delete legacy APIs or throwaway compatibility shims in the same wave.

## Rule to Enforcer map

| Rule / invariant                                                                                        | Automated enforcer                                                                     |
| :------------------------------------------------------------------------------------------------------ | :------------------------------------------------------------------------------------- |
| `StoreHandle` persistence boundary, `protocol/` ↔ `storage/` purity, Tauri command non-blocking reads   | `bun run check:arch` (`scripts/check-architecture.ts`)                                 |
| UI cross-feature boundary, Bun workspace lockfile hygiene, strict IPC dispatch coverage                 | `bun run check:arch` (`scripts/check-architecture.ts`)                                 |
| `.github` YAML syntax, `labeler.yml` glob safety, `RUNNER_OS` guards for `GITHUB_ENV` paths             | `bun run check:arch` (`github-yaml-hygiene`)                                           |
| Cross-platform `package.json` lifecycle hooks (no POSIX `./*.sh`) and valid `AGENTS.md` doc links       | `bun run check:arch` (`cross-platform-package-scripts`, `agents-doc-pointers`)         |
| Clean-room `re-notes/` specs (IP boundary, canonical headers, zero secrets/PII, valid repo pointers)    | `bun run check:arch` (`re-notes-clean-room`)                                           |
| Comment & suppression hygiene (banners, bare TODOs, VN prose, RE leaks, rustdoc bloat, TS suppressions) | `bun run check:arch` (`comment-hygiene`), `[workspace.lints.clippy]`, `.oxlintrc.json` |
| Cross-OS LF line endings                                                                                | `.gitattributes` + Rust `ipc_types_sync` test                                          |
| Script lint, unit tests, Rust/UI formatting & guardrails on commit                                      | `.githooks/pre-commit`                                                                 |
