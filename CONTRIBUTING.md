# Contributing to AloLite

This guide defines engineering standards, repository architecture, clean-room policies, and pull request workflows for AloLite contributors.

## 1. Principles and clean-room standards

AloLite is an independent, clean-room software client built for platform interoperability on Linux and Windows. Contributors must follow these compliance rules:

- **Clean-room re-implementation.** Analyze only wire specifications, cryptographic handshakes, and public network protocols. Never commit decompiled source code, disassembly dumps from Ghidra, IDA, or Hopper, or proprietary binaries.
- **Zero copyrighted media.** Do not commit official brand logos, proprietary sticker packs, notification sounds, or commercial artwork. Fetch user-facing media dynamically at runtime into local cache.
- **Zero secret ingestion.** Personal session files (`session.json`), SQLite databases (`*.db`), authentication cookies, device IMEIs, and session encryption keys (`zpw_sek`, `zpw_enk`) are gitignored and must never enter Git history.
- **License agreement.** By submitting pull requests or issues, you agree that your contributions are licensed under the [Alolite Source-Available and Non-Commercial License](LICENSE). Contributions must be free of third-party commercial claims.

See [`docs/LEGAL.md`](docs/LEGAL.md) and [`docs/standards/compliance-and-ip.md`](docs/standards/compliance-and-ip.md) for full legal rules.

## 2. Development setup

### Prerequisites

- **Rust.** Version 1.100+ (stable toolchain with `cargo`, `rustfmt`, and `clippy`).
- **Fast linker.** `mold` and `clang` configured in `.cargo/config.toml` for fast linking (`sudo apt install mold clang` or `sudo pacman -S mold clang`).
- **Bun.** JavaScript and TypeScript runtime and package manager.
- **Linux packages.** `gtk3`, `webkit2gtk-4.1`, and `libsoup-3.0` for the Tauri v2 desktop host.

### Common commands

| Task                | Command                                                                   |
| :------------------ | :------------------------------------------------------------------------ |
| Build core and MCP  | `cargo build`                                                             |
| Build desktop app   | `(cd apps/desktop && bun run build) && cargo build --bin alolite-desktop` |
| Run desktop app     | `cargo run --bin alolite-desktop`                                         |
| Run MCP (stdio)     | `cargo run -p alolite-core --bin alolite-mcp`                             |
| Test Rust workspace | `cargo test --locked`                                                     |
| Test desktop UI     | `(cd apps/desktop && bun run typecheck && bun test && bun run build)`     |
| Format check        | `cargo fmt --all -- --check`                                              |
| Lint                | `cargo clippy --workspace --all-targets -- -D warnings`                   |

## 3. Architecture overview

AloLite is organized as a Cargo workspace with a dedicated web frontend:

```text
alolite/
├── crates/
│   ├── alolite-core/      # Protocol state machines, crypto, SQLite storage, MCP runtime, and `alolite-mcp`
│   └── alolite-desktop/   # Tauri v2 native desktop host embedding frontend dist
├── apps/
│   └── desktop/           # Feature-based React 19 + TypeScript frontend
└── docs/
    └── standards/         # Engineering standards and ADRs
```

### Architectural non-negotiables

1. **No UI-thread blocking.** Network, disk I/O, SQLite access, and image decoding live inside `alolite-core` (`CoreEngine`). The desktop frontend communicates asynchronously through Tauri commands and `CoreEventDto` streams.
2. **SSOT protocol endpoints.** All server host definitions live in `crates/alolite-core/src/protocol/endpoints.rs`. Never hardcode API hostnames elsewhere.
3. **Pure protocol boundary.** Keep `rusqlite` out of `src/protocol/`, and keep HTTP and `Session` transports out of `src/storage/`.
4. **UI icon standards.** Use SVG icons (`lucide-react`) or embedded SVG/PNG assets. Never use raw emoji characters as functional UI elements.

## 4. Git flow and commit guidelines

The repository enforces Conventional Commits 1.0.0 and atomic commit slicing.

### Branch naming

Branch from `main` using standard prefixes:

- `feature/<kebab-name>` for a new capability
- `fix/<kebab-name>` for a bug fix
- `core/<kebab-name>` for an architecture, protocol, crypto, or database schema refactor
- `docs/<kebab-name>` for documentation updates
- `chore/<kebab-name>` for tooling, dependency, or packaging updates

### Commit message format

```text
<type>(<scope>): <summary>

- Bulleted rationale explaining why the change is necessary
- Concise summary of implementation details or protocol invariants
```

- **Header.** Use 72 characters or fewer, imperative mood, lowercase, and no trailing period.
- **Allowed types.** `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `chore`, `ci`, `style`, `core`, `security`.
- **Allowed scopes.** `auth`, `core`, `net`, `chat`, `media`, `mcp`, `ui`, `store`, `crypto`, `session`, `ci`, `docs`, `harness`.
- **No premature closes.** Do not use `Fixes #...` or `Closes #...` in commit messages. Auto-closing keywords belong only in PR descriptions.

## 5. Pull request process

Before opening a PR, classify its tier by risk and scope using the 3-tier PR matrix:

| Tier                   | Scope                                            | Requirements                                                        |
| :--------------------- | :----------------------------------------------- | :------------------------------------------------------------------ |
| **Tier 1: Patch**      | Typos, docs, non-breaking dependency updates     | Single-sentence summary, all CI checks green                        |
| **Tier 2: Standard**   | Features, bug fixes, routine refactors           | 5-section PR body, tests pass, zero clippy warnings                 |
| **Tier 3: Enterprise** | Protocol, cipher, DB schema, or breaking changes | Atomic commits, ADR/RFC reference, protocol evidence, rollback plan |

### Pull request template

Pull requests must follow `.github/PULL_REQUEST_TEMPLATE.md`:

```markdown
## Summary

<!-- Concise explanation of what this PR changes and the technical rationale -->

## Context

- Resolves: # <!-- If closing an issue, e.g. Resolves: #123 -->
- Relates to: # <!-- If referencing an issue without closing -->
- None <!-- If standalone change -->

## Type

- [ ] feat: New feature
- [ ] fix: Bug fix
- [ ] refactor: Code refactoring
- [ ] perf: Performance improvement
- [ ] test: Testing updates
- [ ] docs: Documentation update
- [ ] ci: CI/CD or workflow update
- [ ] chore: Maintenance or dependencies

## Verification & Evidence

- **Platform(s) Tested**:
  - Architecture: [ ] x86_64 [ ] aarch64
  - Display Server: [ ] Wayland [ ] X11
  - Distribution: <!-- e.g. Arch, Ubuntu 24.04, Fedora 40 -->
- **Evidence**:
  - Output / Screenshots / Test logs: <!-- Attach screenshots for UI changes, or paste cargo test output -->

## Checklist

- [ ] `cargo test` passes locally.
- [ ] No proprietary binaries, secrets, or generated files (`target/`, `dist/`, `session*.json`) are committed.
- [ ] No RE code violates the Clean-Room & IP guidelines in `LEGAL.md` and `docs/standards/compliance-and-ip.md`.
- [ ] Documentation updated if introducing new features, flags, or configuration options.
```

Tier 3 PRs also require an ADR link under `## Summary`, protocol capture evidence references (`re-notes/...`), and a rollback plan under `## Verification & Evidence`.

## 6. Code style and comment taxonomy

- **Source code comments.** Write English only (`// SAFETY:`, minimal `///` invariants, `//` rationale).
- **User-facing UI strings.** Write Vietnamese for UI labels, error toasts, and desktop dialogs.
- **`// SAFETY:` comments.** Mandatory above every `unsafe` block explaining sound reasoning.
- **`///` contracts.** Opt-in, 1 to 3 lines (max 6), only where types or names cannot express an invariant (`INV-N`), wire quirk, or panic rule on `pub` items. Never place them on private items or include wire examples.
- **`// TODO(context-or-issue):` comments.** Use tracked debt tokens (`#id` or scope token) only.
- **Banned comments.** Echoing comments, rustdoc dumps or fences, commented-out code, banners, bare `TODO`/`FIXME`/`HACK`/`XXX`, RE bundle hashes or offsets, and unreasoned lint suppressions.

Read [`docs/standards/code-comment-taxonomy.md`](docs/standards/code-comment-taxonomy.md) for full rules.
