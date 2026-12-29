# Code review standards

These repository overrides and structural invariants apply during `/code-review`. They complement `.agents/skills/code-review/references/layered-risk-checklist.md`.

## Tool noise boundaries

- **Exclude generated artifacts from primary diff.** Omit `apps/desktop/src/shared/types/ipc.generated.ts`, `Cargo.lock`, `bun.lock`, and `apps/desktop/dist/**`.
- **Skip tool-enforced checks.** Leave Rust formatting and lints to `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`. Leave TypeScript formatting, lints, and types to `bun run check` (`tsc --noEmit`, `oxlint --type-aware`, `lint:tailwind`, `oxfmt --check`).
- **Spot-check generated contracts.** Inspect `apps/desktop/src/shared/types/ipc.generated.ts` when Rust `specta` DTOs (`CoreEventDto`, Tauri commands) change.

## Repo-specific overrides

- **Pure protocol vs. storage boundary.** `crates/alolite-core/src/protocol/` must never import `rusqlite`, and `crates/alolite-core/src/storage/` must never import `Session` or perform HTTP requests (`ADR-0002`).
- **Single outbound HTTP host SSOT.** All host URLs live in `crates/alolite-core/src/protocol/endpoints.rs`, command IDs live in `crates/alolite-core/src/protocol/registry/`, and outbound requests go through `Session::api_get` or `Session::api_post` using `ParamCipher v2`, `signkey`, and cookie attachment. Reuse `wire.rs` helpers (`unwrap_data`, `pick_str`, `strip_group_prefix`) instead of ad-hoc JSON walks.
- **No blocking on the UI thread (INV-3).** Network, SQLite, crypto, and image decoding live inside `CoreEngine` (`crates/alolite-core/src/core/`). `crates/alolite-desktop` and `apps/desktop` only invoke Tauri commands and consume `CoreEventDto`s.
- **UI component icon SSOT.** `apps/desktop` uses `lucide-react` and embedded PNG assets, never raw keyboard emojis. It composes controls from `apps/desktop/src/shared/ui/` (`@base-ui/react`, `ADR-0007`) and Zustand domain stores (`ADR-0006`).
- **No silent error swallowing.** `let _ = ...` is allowed only for best-effort cleanup with a Tier 2 comment (`docs/standards/api-design-and-error-handling.md`).

## Structural design invariants

- **Domain type discipline.** Encode stateful logic and repeated shape assumptions in explicit state machines, tables or registries, or typed wire structs so illegal states are unrepresentable. Parse external Zalo wire payloads at boundaries and keep domain logic pure.
- **Minimal reader load.** Remove dead weight before adding abstractions, collapse one-caller wrappers, and shrink mutable scope.
- **Clean cutover.** When introducing a new internal API or target architecture, migrate all callers and delete legacy APIs or throwaway compatibility shims in the same wave.
- **File size limits (zero grandfathering).** Keep every production Rust file (`crates/**/src/**/*.rs`, excluding inline `#[cfg(test)]` blocks and dedicated test/generated files) and Desktop TypeScript/TSX file (`apps/desktop/src/**/*.{ts,tsx}`, excluding `.test.`, `.spec.`, `.generated.ts`) at or under **1,000 lines**, enforced as a hard error by `bun run check:arch` (`file-size-limit`). Keep Rust functions at or under **150 lines**, enforced via `clippy.toml` (`too-many-lines-threshold = 150`) and `[workspace.lints.clippy]` (`too_many_lines = "warn"`, promoted to error under `-D warnings`).
- **Preparatory refactor PRs.** Do not mix structural file splits into a `feat:` or `fix:` PR when a hot file approaches 1,000 lines; land a small, behavior-preserving `refactor:` preparatory PR beneath the feature PR in the stack first (_make the change easy, then make the easy change_). PR CI emits non-blocking `::notice` annotations and a Job Summary table (`scripts/pr-file-size-notice.ts`) exclusively for PR-touched production files between **850 and 1,000 lines**, while local `pre-commit` and `bun run check:arch` remain silent below 1,000 lines.

## Writing architecture lint rules

When adding or updating a guardrail in `scripts/checks/` (`bun run check:arch`), prefer AST-based analysis over regex or brace-counting text scanners:

- **TypeScript / TSX rules:** Parse with the TypeScript Compiler API via `scripts/checks/ts-ast.ts` (`parseTsSource`, `walkTsAst`, `getModuleSpecifiers`, `extractTsCommentLines`). Do not write ad-hoc comment strippers, delimiter counters, or regex import/call-site matchers for `.ts`/`.tsx` files.
- **Rust rules:** Parse with Tree-sitter via `scripts/checks/rust-ast.ts` (`@ast-grep/napi` + `@ast-grep/lang-rust`: `parseRustFile`, `findProdNodes`, `expandUseDeclarationPaths`, `extractRustCommentLines`). Do not write hand-rolled Rust lexers, brace counters, or regex import/call-site scanners.
- **When AST is not required:** Skip AST parsing only when the target cannot be expressed via a code AST or does not need one — for example JSON/YAML/TOML/Markdown checks (`package.json`, `.github/**`, `AGENTS.md`, `re-notes/**`), filesystem or lockfile hygiene, or plain token/Unicode scans inside already AST-extracted string literals or comments.
- **Regression tests:** Every new or migrated rule must include positive (violation detected) and negative (false-positive guard, e.g., string, regex, or comment traps) unit tests in `scripts/checks/*.test.ts`.

## Rule to enforcer map

| Rule / invariant                                                                                            | Automated enforcer                                                                     |
| :---------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------- |
| `StoreHandle` persistence boundary, `protocol/` and `storage/` purity, Tauri command non-blocking reads     | `bun run check:arch` (`scripts/check-architecture.ts`)                                 |
| UI cross-feature boundary, Bun workspace lockfile hygiene, strict IPC dispatch coverage                     | `bun run check:arch` (`scripts/check-architecture.ts`)                                 |
| `.github` YAML syntax, `labeler.yml` glob safety, `RUNNER_OS` guards for `GITHUB_ENV` paths                 | `bun run check:arch` (`github-yaml-hygiene`)                                           |
| Cross-platform `package.json` lifecycle hooks (no POSIX `./*.sh`) and valid `AGENTS.md` doc links           | `bun run check:arch` (`cross-platform-package-scripts`, `agents-doc-pointers`)         |
| Clean-room `re-notes/` specs (IP boundary, canonical headers, zero secrets/PII, valid repo pointers)        | `bun run check:arch` (`re-notes-clean-room`)                                           |
| Comment & suppression hygiene (banners, bare TODOs, VN prose, RE leaks, rustdoc bloat, TS suppressions)     | `bun run check:arch` (`comment-hygiene`), `[workspace.lints.clippy]`, `.oxlintrc.json` |
| Production file size (`<= 1,000` lines for Rust & Desktop TS/TSX) and Rust function length (`<= 150` lines) | `bun run check:arch` (`file-size-limit`), `clippy.toml` + `too_many_lines`             |
| Cross-OS LF line endings                                                                                    | `.gitattributes` + Rust `ipc_types_sync` test                                          |
| Script lint, unit tests, Rust/UI formatting & guardrails on commit                                          | `.githooks/pre-commit`                                                                 |
| Single-concept labels/headings in templates and docs (no `and`/`&` joiners)                                 | `ngxccc/engineered-skills/.github/actions/docs-lint@main`                              |
