---
title: "shadcn/ui Base UI Migration & Zinc Design System"
docType: "infrastructure-workflow"
status: "approved"
date: 2026-11-25
author: "ngxccc"
version: "1.0.0"
---

# shadcn/ui Base UI migration and Zinc design system

## Overview and context

`apps/desktop` implements 14 UI primitives in `apps/desktop/src/shared/ui/` on top of 9 `@radix-ui/react-*` packages without a `components.json` manifest. Feature modules (`settings/`, `contacts/`, `threads/`, `chat/`, `devtools/`, `navigation/`) still contain raw `<select>`, `<button>`, `<input>`, ad-hoc modal and card markup, and hardcoded Zalo Blue hex values.

### Goals

- Add `apps/desktop/components.json` configured for shadcn/ui Base UI (`@base-ui/react`) and Tailwind CSS v4.
- Replace all `@radix-ui/react-*` dependencies and `asChild` / `Slot` usage with `@base-ui/react` and the `render` prop pattern.
- Audit `apps/desktop/src/features/` and install only required shadcn/ui components (`select`, `alert-dialog`, `card`, `textarea`, `label`) to replace duplicated raw HTML controls.
- Apply the Zinc palette (`#FFFFFF`, `#18181B`, `#E4E4E7` in light mode; `#09090B`, `#FAFAFA`, `#27272A` in dark mode) to the 3-layer CSS variable schema in `apps/desktop/src/app/styles/globals.css`.
- Bundle `@fontsource-variable/inter` offline for Vietnamese rendering and `tabular-nums` on Linux `webkit2gtk-4.1`.

### Non-goals

- Installing unused shadcn/ui registry components (Chart, Carousel, Calendar, Menubar, Pagination, DataTable).
- Introducing Material Design 3 token names (`surface-container-lowest`, `on-surface-variant`) into `globals.css`.
- Modifying Rust `CoreEngine`, Tauri IPC commands, or Zustand domain stores (`ADR-0006`).
- Rewriting domain chat components (`src/shared/ui/chat/chat-bubble.tsx`, `src/shared/ui/chat/chat-message-list.tsx`, `src/shared/ui/image-viewer-modal.tsx`) into generic primitives.

---

## Architecture

The frontend UI layer separates upstream Base UI primitives managed by `components.json` from domain wrappers and feature slices, sharing a single 3-layer token stylesheet.

```mermaid
flowchart TD
    Tokens["globals.css (3-Layer Zinc Tokens + @fontsource-variable/inter)"]
    Config["components.json (Base UI Style)"]
    Primitives["src/shared/ui/* (Pure @base-ui/react Primitives)"]
    DomainUI["Domain UI (src/shared/ui/chat/*, image-viewer-modal.tsx, settings/primitives.tsx)"]
    Features["src/features/* (auth, navigation, threads, chat, contacts, sync, settings, devtools)"]

    Config -->|manages| Primitives
    Tokens -->|styles| Primitives
    Tokens -->|styles| DomainUI
    Primitives -->|composed via render prop| DomainUI
    Primitives -->|imported by| Features
    DomainUI -->|imported by| Features
```

### Token and component boundaries

| Layer               | Location                                                                               | Ownership                        | Rules                                                                                                                                      |
| :------------------ | :------------------------------------------------------------------------------------- | :------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------- |
| **Design tokens**   | `apps/desktop/src/app/styles/globals.css`                                              | Hand-maintained SSOT             | 3 layers only (`--rail`/`--sidebar`/`--canvas`, shadcn core, `--bubble-in`/`--bubble-out`/`--online`/`--warning`). CLI must not overwrite. |
| **Pure primitives** | `apps/desktop/src/shared/ui/*.tsx`                                                     | `shadcn` CLI (`components.json`) | Built on `@base-ui/react`. No `asChild`, no `@radix-ui/*`, no domain store imports.                                                        |
| **Domain wrappers** | `src/shared/ui/chat/*`, `image-viewer-modal.tsx`, `settings/components/primitives.tsx` | Feature/App maintained           | Compose `shared/ui/` primitives (`SwitchRow`, `SelectRow`, `SettingCard`).                                                                 |
| **Feature views**   | `apps/desktop/src/features/*`                                                          | Feature slices                   | No raw `<select>`, no ad-hoc confirm modals, no hardcoded theme hexes.                                                                     |

---

## Operational flow

Migration proceeds in strict dependency order so `tsc --noEmit`, `oxlint --type-aware`, and `vite build` remain verifiable at completion.

```mermaid
sequenceDiagram
    autonumber
    participant Dev as Engineer / CLI
    participant Deps as package.json & components.json
    participant CSS as globals.css & index/main
    participant UI as src/shared/ui/*
    participant Feat as src/features/*

    Dev->>Deps: Initialize components.json (Base UI) & install @base-ui/react, @fontsource-variable/inter
    Dev->>CSS: Map Zinc palette to 3-layer tokens + configure Inter & tabular-nums + <=220ms motion
    Dev->>UI: Regenerate/migrate 13 primitives to Base UI + add select, alert-dialog, card, textarea, label
    Dev->>Feat: Rewrite asChild -> render prop (nav-rail, threads-sidebar, message-actions, composer)
    Dev->>Feat: Replace data-[state=checked] -> data-checked & replace raw <select>/<button>/hexes
    Dev->>Deps: Uninstall all @radix-ui/* packages & verify typecheck + lint + test + Tauri build
```

### Critical breaking-change transitions

- **Trigger composition (`asChild` to `render`).** Nested triggers in `apps/desktop/src/features/navigation/components/nav-rail.tsx` (such as `TooltipTrigger`, `DropdownMenuTrigger`, and `Button`) must compose via Base UI's `render` prop so refs, ARIA attributes, and event handlers merge without extra wrapper DOM nodes.
- **Stateful CSS selectors (`data-[state=*]` to `data-*`).** Base UI exposes `data-checked`, `data-unchecked`, `data-open`, `data-closed`, and `data-disabled` directly. All custom overrides, including `SwitchRow` in `apps/desktop/src/features/settings/components/primitives.tsx` and `utilities-tab.tsx`, must migrate off `data-[state=checked]`.
- **High-contrast outgoing bubbles.** In Light mode, `--canvas` (`#FAFAFA`), `--bubble-in` (`#FFFFFF` with `#E4E4E7` border), and `--bubble-out` (`#18181B` with `#FAFAFA` text) keep visual separation while `--rail` uses `#18181B` in Light mode and `#09090B` in Dark mode.

---

## Security and reliability

- **Zero external font or asset requests.** Bundling `@fontsource-variable/inter` via Vite removes external CDN calls (`fonts.googleapis.com`), keeps offline rendering intact, and prevents network metadata leakage.
- **No protocol or store coupling.** UI primitives in `src/shared/ui/` remain stateless presentation and interaction wrappers. `CoreEngine` IPC (`apps/desktop/src/shared/api/ipc.ts`) and Zustand selectors (`ADR-0006`) stay unchanged.
- **Destructive action guardrails.** `WipeConfirmModal` (`apps/desktop/src/features/settings/components/wipe-confirm-modal.tsx`) migrates to Base UI `AlertDialog` so accidental `Escape`, backdrop clicks, or focus loss cannot trigger `ipc.wipeLocalData()`.
- **Reduced motion compliance.** All transition utilities respect `@media (prefers-reduced-motion: reduce)` and cap durations at `120ms` to `220ms` to avoid frame drops on `webkit2gtk-4.1`.

---

## Domain invariant taxonomy

| Invariant ID | Rule                                                                                                                                                                                     | Enforcement Mechanism                                                                                           | Verification                                                                                                                                       |
| :----------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :-------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------- |
| **INV-1**    | Zero `@radix-ui/*` packages and zero `asChild` props remain in `apps/desktop`.                                                                                                           | `rg "@radix-ui\|asChild" apps/desktop/` returns 0 matches; `package.json` dependency check.                     | `bun run typecheck && bun run lint`                                                                                                                |
| **INV-2**    | `globals.css` retains the 3-layer token schema (`--rail`/`--sidebar`/`--canvas`, core shadcn, chat semantic) with zero Material 3 token names and zero hardcoded Zalo hexes in features. | Manual & grep audit of `globals.css` and `src/features/` (`ThemeThumbnail`, `contacts-view.tsx`, `avatar.tsx`). | `rg "#(005ae0\|0068ff\|e5f1ff\|1f344d\|00378a)" apps/desktop/src/` returns 0 matches                                                               |
| **INV-3**    | Every `Switch`, `Tabs`, `Dialog`, `Popover`, `ContextMenu`, and `DropdownMenu` uses Base UI `data-checked`/`data-open` attributes rather than `data-[state=*]`.                          | Grep audit for `data-\[state=` across `apps/desktop/src/`.                                                      | `rg "data-\[state=" apps/desktop/src/` returns 0 matches + manual toggle/menu check in `alolite-desktop`                                           |
| **INV-4**    | Desktop UI passes full static, unit, and native WebKitGTK build gates after migration.                                                                                                   | CI/local command chain.                                                                                         | `(cd apps/desktop && bun run typecheck && bun run lint && bun run format:check && bun test && bun run build) && cargo build --bin alolite-desktop` |
