---
status: Accepted
date: 2026-11-08
deciders: ngxccc
---

# 3. Tauri v2 feature-based TypeScript UI architecture

## Context

`CoreEngine` (`src/core/`) owns the single live `Session`, WebSocket push loop, long-poll loop, SQLite persistence, and image and sticker decoding without any GUI framework dependency. To deliver a native WebView UI alongside the `egui` binary and headless `--mcp` server, the Tauri v2 UI must share `CoreEngine` directly without duplicating Zalo protocol, crypto, or SQLite logic in TypeScript.

- **Target Module**: `crates/alolite-desktop/`, `apps/desktop/src/`
- **Superseded (partial)**: Workspace layout superseded by `ADR-0004`, state management by `ADR-0006`, and UI component library and color tokens by `ADR-0007`

## Decision

1. **Tauri host (`crates/alolite-desktop/`).**
   - `crates/alolite-desktop/Cargo.toml` depends only on `alolite-core` inside the root Cargo workspace, so headless CLI and MCP builds stay free of `webkit2gtk-4.1`.
   - `TauriEventSink` (`crates/alolite-desktop/src/events.rs`) implements `CoreEventSink` and forwards `CoreEventDto` over `"core-event"`. `crates/alolite-desktop/src/commands.rs` exposes 47 thin `#[tauri::command]` wrappers delegating directly to `CoreEngine`.

2. **WebView-friendly core projections (`src/core/ipc.rs`, `settings.rs`, `stickers.rs`).**
   - `CoreImageData::to_png_data_url()` encodes decoded RGBA8 buffers into compact `data:image/png;base64,...` URLs before crossing IPC.
   - `CoreBootstrapSnapshot` hydrates initial logged-in state, threads, `AppSettings`, saved accounts, built-in sticker packs, and embedded PNG reaction and logo assets in one round trip.

3. **Feature-based TypeScript frontend (`apps/desktop/src/`).**
   - `src/app/styles/globals.css` is the single-source-of-truth Tailwind CSS v4 (`@tailwindcss/vite`) `@theme inline` token stylesheet with 3 layers (`--rail`, `--sidebar`, `--canvas` shell tokens, `shadcn/ui` semantic tokens, and `--bubble-in`, `--bubble-out`, `--online`, `--warning` chat tokens) for Light (`Zalo Slate`) and Dark (`Zinc Dark`) modes.
   - `src/app/store/` holds pure `appReducer.ts` state transitions backed by `useAppStore.ts` (`zustand` v5 selector store).
   - `src/shared/ui/` holds the centralized `shadcn/ui` component library built on `@radix-ui/*`, `class-variance-authority`, `clsx`, and `tailwind-merge` (`button`, `input`, `badge`, `dialog`, `dropdown-menu`, `context-menu`, `popover`, `tabs`, `switch`, `scroll-area`, `tooltip`, `separator`, `Avatar`, `ImageViewerModal`).
   - `src/features/` holds domain-sliced UI and logic for `auth`, `navigation`, `threads` (virtualized via `@tanstack/react-virtual`), `chat`, `contacts`, `sync`, `settings`, and `devtools`.
   - Built with Vite 8, React 19, Tailwind CSS v4, Radix UI, `shadcn/ui`, Zustand 5, TanStack Virtual 3, Lucide SVG icons, and TypeScript `6.0.x` (`>=6.0.3 <7.0.0`).

## Positive Consequences

- Keeps `CoreEngine` (`alolite-core`) free of WebKit dependencies so headless `--mcp` builds compile without `webkit2gtk-4.1`.
- Hydrates bootstrap state in a single round trip (`CoreBootstrapSnapshot`) and delivers virtualized timelines via `@tanstack/react-virtual`.
- Isolates Zalo protocol, cryptography, and SQLite persistence in Rust (`INV-3`).

## Negative Consequences / Risks

- Tauri v2 (`wry`) links dynamically to `webkit2gtk-4.1` (`2.54.x` on Arch Linux, GTK3 and libsoup3). Linux distributions must ship `.deb`, `.rpm`, or `PKGBUILD` packages with `webkit2gtk-4.1` declared as a dependency, or an `.AppImage` bundling WebKit libraries, while `alolite` (`egui` or `--mcp`) serves zero-WebKit portable `.tar.gz` targets.
- Sending Base64 PNG `data_url` payloads across IPC increases WebView heap usage until replaced with an `asset:` protocol or bounded cache.

## Explicit Tradeoffs

- **Shared `CoreEngine` over IPC vs. duplicating protocol in TypeScript.** Accept serializing IPC projections across the Tauri boundary so protocol, cipher, and SQLite invariants remain enforced once in Rust.
- **System WebKitGTK dynamic linking vs. static Chromium bundling.** Accept distro `webkit2gtk-4.1` runtime dependency in exchange for small binary sizes and zero bundled Chromium overhead.
