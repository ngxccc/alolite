---
title: "ZChat Minimalist Zinc Layout Polish"
docType: "feature-workflow"
status: "approved"
date: 2026-11-26
author: "ngxccc"
version: "1.0.0"
---

# ZChat minimalist Zinc layout polish

## Overview & Context

Apply the visual hierarchy, 1px border discipline, compact density, and 4-column proportions (`64px / 300px / 1fr / 300px`) from the ZChat minimalist Zinc mockup to `apps/desktop/`, per `docs/adr/0007-shadcn-base-ui-and-zinc-design-system.md`.

### Goals

- Align `apps/desktop/` shell proportions, borders, and token values with the Zinc minimalist layout.
- Keep all existing `CoreEngine` features, `@base-ui/react` components (`ADR-0007`), offline assets (`@fontsource-variable/inter`, `lucide-react`, PNG reaction assets), and Light/Dark theme support.

### Non-goals

- Adding unsupported mockup elements: the `Công việc` nav tab, `Gọi thoại` / `Gọi video` buttons, fabricated group online count or creation date, and raw keyboard emoji reactions remain excluded.
- Modifying `CoreEngine` IPC contracts or backend behavior.

## Architecture

1. **Token adjustments (`apps/desktop/src/app/styles/globals.css`).**
   - Light mode uses the Zinc background and panel hierarchy: `--rail: #fafafa` with `border-r`, `--rail-foreground: #09090b`, `--canvas: #ffffff`, `--bubble-in: #f4f4f5`, and `--bubble-in-border: #e4e4e7`.
   - Dark mode (`[data-theme="dark"]`) retains the Zinc Dark palette (`#09090b`, `#18181b`, `#27272a`).
2. **4-column shell and responsive `InfoDrawer`.**
   - Desktop layout uses `64px` (`NavRail`), `300px` (`ThreadsSidebar`), `1fr` (`ChatArea`), and `300px` (`InfoDrawer`).
   - On viewports narrower than `1024px`, `InfoDrawer` renders as a right-aligned overlay drawer instead of compressing `ChatArea`.
3. **Component refinements.**
   - `NavRail`: light-compatible `bg-rail` with `border-r`, `h-10 w-10 rounded-md` buttons, and `bg-primary` active state.
   - `ThreadsSidebar`: `"Tin nhắn"` header, `Phân loại` filter menu, `"Mới"` button opening `PhoneLookupModal`, `Ctrl+K` / `Cmd+K` search shortcut (`Esc` to clear or blur), and segmented `Tất cả | Chưa đọc (N)` tabs.
   - `ChatHeader` and `PinnedBar`: `64px` header with pill member-count badge and single-line `PinnedBar`.
   - `MessageBubble` and `Composer`: `rounded-lg` 1px-bordered bubbles and a `w-0.5 bg-primary` quote/reply accent bar. PNG reactions, sticker picker, link preview, and file upload remain unchanged.
   - `InfoDrawer`: `bg-muted/20 border-l`, 1px `border-b` dividers in place of 8px `SectionBand`, and `TabsList` (`Ảnh | File | Link`) for shared media.

## Operational Flow

```mermaid
sequenceDiagram
  autonumber
  participant User as Desktop User
  participant Rail as NavRail (64px)
  participant List as ThreadsSidebar (300px)
  participant Chat as ChatArea (1fr)
  participant Info as InfoDrawer (300px)

  User->>Rail: Select messages section
  User->>List: Filter threads or press Ctrl+K / Cmd+K
  User->>List: Click "+" ("Mới") to open PhoneLookupModal
  List->>Chat: Select thread and render ChatHeader + PinnedBar + MessageBubble list
  User->>Chat: Toggle thread inspector
  alt Viewport >= 1024px
    Chat->>Info: Mount 300px static right column
  else Viewport < 1024px
    Chat->>Info: Mount right-aligned overlay drawer without compressing ChatArea
  end
```

## Security & Reliability

- Offline assets (`@fontsource-variable/inter`, `lucide-react`, embedded PNG reaction assets) remain bundled locally with zero external network font or icon requests (`UI-1`).
- Excluded mockup triggers (`Gọi thoại` / `Gọi video`, fabricated group metadata) are omitted so the UI never displays dead actions or synthetic user data.

## Domain Invariant Taxonomy

| ID       | Rule                                                                                                               | Verification                                               |
| :------- | :----------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------- |
| **UI-1** | Light and Dark modes consume only Zinc CSS custom properties in `globals.css` with zero hardcoded Zalo hex colors. | `rg "#(005ae0\|0068ff\|e5f1ff\|1f344d)" apps/desktop/src/` |
| **UI-4** | Interactive layout controls (`NavRail`, `ThreadsSidebar`, `InfoDrawer`) preserve keyboard focus and `aria-label`.  | `(cd apps/desktop && bun run check && bun test)`           |
