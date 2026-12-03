---
status: Accepted
date: 2026-11-08
deciders: ngxccc
---

# 4. Unified Cargo workspace (`alolite-core`, `alolite-cli`, `apps/desktop`)

## Context

During initial Tauri integration, the repository carried two separate Rust graphs: a root `Cargo.toml` bundling `eframe` and `egui` together with core protocol and storage code, plus an isolated `ui/tauri/src-tauri/Cargo.toml` depending back up on root. That caused:

- Duplicate `Cargo.lock` and duplicate multi-gigabyte `target/` directories.
- `alolite-tauri` transitively compiling `eframe`, `egui`, `glutin`, and `winit` despite running WebKitGTK (~442 MB debug binary).
- Three competing `src/` trees (`src/`, `ui/tauri/src/`, `ui/tauri/src-tauri/src/`), leftover `src/bin/` probe binaries, and root-level documentation clutter.

- **Target Module**: `Cargo.toml`, `crates/alolite-core/`, `crates/alolite-desktop/`, `apps/desktop/`

## Decision

1. **Single root Cargo workspace (`Cargo.toml`).**
   - Set `members = ["crates/alolite-core", "crates/alolite-cli", "crates/alolite-desktop"]` so all three Rust crates share a single `Cargo.lock` and `target/` directory.
2. **UI-free core (`crates/alolite-core/`).**
   - Owns `core/`, `protocol/`, `storage/`, `mcp/`, `services/`, `common/`, and `assets/` with zero `eframe`, `egui`, or WebKit dependencies.
3. **Dual focused binaries and pure TypeScript app.**
   - `crates/alolite-cli/` (`alolite`) provides the headless CLI, `--mcp` stdio server, `--api-only` REST server, `--qr` terminal login, and desktop launcher.
   - `crates/alolite-desktop/` (`alolite-desktop`) provides the Tauri v2 Rust host embedding `../../apps/desktop/dist`.
   - `apps/desktop/` is a pure feature-based TypeScript app (`src/{app,shared,features}/`) with zero Rust files inside `apps/`.
4. **Root hygiene.**
   - Remove legacy `src/gui/` (`egui`, preserved on `main` at `ce798e6`), legacy `src/bin/` probes, and `egui`-only fonts (`BeVietnamPro`, `lucide.ttf`).
   - Move `book.toml`, `DESIGN.md`, `ROADMAP.md`, and `LEGAL.md` under `docs/`.

## Positive Consequences

- Eliminates duplicate `Cargo.lock` files and multi-gigabyte `target/` directories across Rust binaries.
- Keeps headless MCP builds small (`8.9 MiB` release binary, `7.87 MiB` `PSS`) without pulling GUI or WebKit dependencies.

### Measured release binary and RAM benchmark (Arch Linux x86_64, 32 threads, 961 messages)

| Mode / Architecture                                  | Release Binary | Processes / Threads (`t=10s`) | Total `PSS` (`t=10s`) | Total `Private_Dirty` (`t=10s`) | Total `VmRSS` (`t=10s`) |
| :--------------------------------------------------- | -------------: | ----------------------------: | --------------------: | ------------------------------: | ----------------------: |
| **Headless MCP (`alolite --mcp`)**                   |    **8.9 MiB** |           1 proc / 13 threads |          **7.87 MiB** |                    **1.90 MiB** |           **10.36 MiB** |
| **Legacy `egui` (`main` @ `ce798e6`)**               |       16.1 MiB |           1 proc / 43 threads |             85.20 MiB |                       47.00 MiB |              118.40 MiB |
| **Tauri Desktop (`alolite-desktop`, total 3 procs)** |   **17.0 MiB** |         3 procs / 113 threads |        **373.96 MiB** |                  **228.15 MiB** |          **571.51 MiB** |
| `alolite-desktop` (Rust CoreEngine + GTK3 host)      |            N/A |                    44 threads |            107.99 MiB |                       66.30 MiB |              189.70 MiB |
| `WebKitNetworkProcess` (HTTP/TLS cache)              |            N/A |                    18 threads |             48.73 MiB |                       33.56 MiB |               84.90 MiB |
| `WebKitWebProcess` (DOM/CSS/JS + GPU tiles)          |            N/A |                    51 threads |            217.24 MiB |                      128.30 MiB |              296.91 MiB |

## Negative Consequences / Risks

- Removing `src/gui/` (`egui`) ends in-tree maintenance of the legacy desktop UI, requiring anyone needing it to check out `ce798e6`.
- `alolite-desktop` requires building `apps/desktop/dist` before compiling or embedding frontend assets.

## Explicit Tradeoffs

- **Unified Cargo workspace vs. separate Rust graphs.** Accept restructuring paths under `crates/` and `apps/desktop/` once to share one `Cargo.lock`, one `target/`, and zero duplicate dependencies.
- **Two focused binaries (`alolite-core` MCP and `alolite-desktop`) vs. bundling `egui` + Tauri.** Accept dropping `egui` maintenance to eliminate ~442 MB debug bloat and keep `alolite-core` UI-independent.
