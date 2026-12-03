# Code comment taxonomy and standards

## Core philosophy

> **Code tells you HOW. Comments tell you WHY.**
> Code-first, minimal comments: expressive types and names replace prose. A comment that restates the code or duplicates `re-notes/` is a defect.

---

## 1. The 3-tier policy

| Tier                        | Form                     | Scope                                                                                                              | Requirement                                       |
| :-------------------------- | :----------------------- | :----------------------------------------------------------------------------------------------------------------- | :------------------------------------------------ |
| **1. Mandatory invariants** | `// SAFETY:`             | Above every `unsafe` block                                                                                         | Mandatory (enforced by Clippy)                    |
| **1. Contract (opt-in)**    | `///` (1–3 lines, max 6) | Only when types/names cannot express an `INV-N`, wire/absence quirk, or panic rule                                 | Opt-in on `pub` items only; none on private items |
| **2. Rationale & debt**     | `//`, `// TODO(id):`     | Non-obvious server quirks, ordering constraints, best-effort `let _ = ...` cleanup                                 | Only where WHY cannot be encoded in types         |
| **3. Prohibited**           | None                     | Echoes, rustdoc dumps, banners, dead code, bare TODOs, non-English prose, RE bundle leaks, unreasoned suppressions | Banned (enforced by lint)                         |

`//!` module docs are optional and capped at 2 lines for architectural boundary notes only.

---

## 2. Tier 1: invariants and minimal contracts

- **`// SAFETY:` is mandatory** above every `unsafe` block, naming the invariant that makes it sound.
- Use `///` **only** when a caller cannot infer a contract from the signature and types alone (for example, `INV-N` invariants, counter-intuitive wire semantics such as `isOnMic: 1` meaning muted, or panic conditions).
- Keep any `///` block to **1–3 lines** (hard cap: **6 lines**). Do not add `# Arguments`, `# Returns`, `# Algorithm`, `# Wire Response Example`, or fenced code blocks in source comments; wire schemas belong in `re-notes/specs/*.md`.
- Private functions, structs, enums, and constants carry zero `///` doc comments; use a 1-line `//` rationale only if an internal quirk is non-obvious.

---

## 3. Tier 2: rationale and tracked debt

Write concise English prose next to the decision:

```rust
// The server's `zlpws` front end answers 501 to an empty path, so always send `/`.
```

Tracked debt must name an issue number or stable context token:

```rust
// TODO(#142): drop this fallback once password login supports 2FA.
// TODO(protocol): revisit when zpw_ver advances past 694.
```

---

## 4. Tier 3: prohibited patterns

| Banned                                                                                                       | Why                                     | Do instead                                            |
| :----------------------------------------------------------------------------------------------------------- | :-------------------------------------- | :---------------------------------------------------- |
| Echoing `///` or `//` comments                                                                               | Restates identifier/types               | Delete it.                                            |
| `# Wire Response Example`, `# Core Transformation`, `# Arguments`, `# Returns`, `# Algorithm`, fenced blocks | Duplicates `re-notes/` and narrates HOW | Link or keep schema in `re-notes/specs/*.md`.         |
| `///` or `//!` blocks > 6 lines                                                                              | Reader load and staleness               | Trim to invariant or delete.                          |
| Banner art (`// ====`, `// ----`)                                                                            | Visual noise                            | Delete it.                                            |
| Commented-out code                                                                                           | Git preserves history                   | Delete it.                                            |
| Bare `TODO`, `FIXME`, `HACK`, `XXX`                                                                          | Untracked debt                          | Use `TODO(#id): <context>` or fix it.                 |
| Non-English prose in comments                                                                                | Mixed-language drift                    | English comments; Vietnamese only in UI/user strings. |
| RE bundle filenames, chunk hashes, binary offsets in source comments                                         | Clean-room IP violation                 | Keep clean-room wire specs in `re-notes/specs/*.md`.  |
| `#[allow(...)]` without `reason = "..."`; `eslint-disable`, `oxlint-disable`, `@ts-ignore`, `@ts-nocheck`    | Hides real type/lint issues             | Fix root cause or supply explicit `reason = "..."`.   |

---

## 5. Automated enforcement

| Rule                                                                                                                        | Enforcer                                                                            |
| :-------------------------------------------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------- |
| `unsafe` without `// SAFETY:`                                                                                               | `[workspace.lints.clippy]` (`undocumented_unsafe_blocks`)                           |
| `#[allow(...)]` without `reason = "..."`                                                                                    | `[workspace.lints.clippy]` (`allow_attributes_without_reason`)                      |
| `eslint-disable` abuse, `@ts-ignore`, `@ts-nocheck`                                                                         | `.oxlintrc.json` (`unicorn/no-abusive-eslint-disable`, `typescript/ban-ts-comment`) |
| Banners, bare TODOs/FIXME/HACK/XXX, Vietnamese prose, RE bundle leaks, rustdoc bloat/fences/>6-line blocks, TS suppressions | `bun run check:arch` (`scripts/checks/comment-hygiene.ts`)                          |
