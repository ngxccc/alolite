# Domain documentation standards

This repository uses a single domain context with one glossary and one ADR log.

## 1. Files

| File                            | Purpose                                                                               |
| :------------------------------ | :------------------------------------------------------------------------------------ |
| `GLOSSARY.md`                   | Ubiquitous language: session, protocol, chat, and runtime terms + `INV-N` invariants. |
| `docs/adr/NNNN-<kebab-name>.md` | One architectural decision per file, numbered from `0001`.                            |
| `docs/adr/README.md`            | ADR template and index table.                                                         |

Do not create `GLOSSARY-MAP.md` or per-module glossaries; this repo is a single context.

## 2. Consumption rules (for agents)

Before exploring or changing the codebase:

1. Read `GLOSSARY.md`. Use its terms verbatim in issue titles, ADR text, test names, and identifiers.
2. Read the ADRs touching the area you are about to modify.
3. If a file is missing, proceed silently. Do not flag its absence or propose creating it. `/domain-modeling` creates entries lazily when a term or decision is resolved.

If your proposal contradicts an accepted ADR, note it explicitly:

> _Contradicts ADR-0003 (single worker owns all network I/O). Reopening because…_

## 3. Glossary rules

- **One term, one definition.** Add a row only for domain concepts with a precise meaning in this repo.
- **Record avoided synonyms** in the `Avoid` column to prevent drift.
- **Every term is testable or observable.** Protocol constants, storage fields, and runtime roles qualify; generic programming words do not.
- **English only**, matching the standards language. Everything under `docs/` is English; Vietnamese remains only for user-facing UI strings in the application.

## 4. Invariant traceability (`INV-N`)

Invariants are declared once in `GLOSSARY.md`, then referenced from code and tests.

```
GLOSSARY.md (INV-N SSOT)
        ↕
Rustdoc `# Invariants` section on the enforcing function
        ↕
Test name / assertion tagged "(INV-N)"
```

Rules:

- **Declaration.** `INV-N` lives only in `GLOSSARY.md`; IDs are never reused after removal.
- **Enforcement.** The public function that enforces an invariant documents it under `# Invariants` in rustdoc.
- **Verification.** At least one test names the invariant, such as `fn upsert_is_idempotent_by_msg_id_inv4()` or an assertion comment `// (INV-4)`.
- **Changing an invariant** requires an ADR when it alters externally observable behaviour.

## 5. ADR rules

| Status                   | Meaning                                            |
| :----------------------- | :------------------------------------------------- |
| `proposed`               | Under discussion; not binding.                     |
| `accepted`               | Binding; code must comply or explicitly supersede. |
| `superseded by ADR-NNNN` | Historical only; do not edit the decision body.    |
| `deprecated`             | No longer relevant; kept for history.              |

- ADRs are append-only: correct with a new ADR, never rewrite an accepted one.
- One ADR per decision. Bundle only tightly coupled choices.
- Include the evidence that justified the decision (capture date, server `error_code`, upstream observation).
- Link the ADR from the issue and the PR (`docs/adr/0007-...`).

## 6. Project and package naming conventions

See the Product and workspace naming section in `GLOSSARY.md` for canonical terms and avoided synonyms:

- **Product display name.** `AloLite` (UI headers, window title, desktop entry name, notifications, documentation headers).
- **Binaries.** `alolite-mcp` (headless MCP stdio server) and `alolite-desktop` (GUI desktop host).
- **Crates and packages.** `alolite-core`, `alolite-desktop` (Rust workspace) and `alolite-desktop` (UI package `apps/desktop/package.json`).
