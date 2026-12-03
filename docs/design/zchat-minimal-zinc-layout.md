---
title: ZChat Minimalist Zinc Layout Polish
author: ngxccc
date: 2026-11-26
status: Approved
adr: docs/adr/0007-shadcn-base-ui-and-zinc-design-system.md
---

# ZChat minimalist Zinc layout polish

## Goal

Apply the visual hierarchy, 1px border discipline, compact density, and 4-column proportions (`64px / 300px / 1fr / 300px`) from the ZChat minimalist Zinc mockup to `apps/desktop/`. Keep all existing `CoreEngine` features, `@base-ui/react` components (`ADR-0007`), offline assets (`@fontsource-variable/inter`, `lucide-react`, PNG reaction assets), and Light/Dark theme support.

## Scope and decisions

1. **Token adjustments (`apps/desktop/src/app/styles/globals.css`).**
   - Light mode uses the Zinc background and panel hierarchy: `--rail: #fafafa` with `border-r`, `--rail-foreground: #09090b`, `--canvas: #ffffff`, `--bubble-in: #f4f4f5`, and `--bubble-in-border: #e4e4e7`.
   - Dark mode (`[data-theme="dark"]`) retains the Zinc Dark palette (`#09090b`, `#18181b`, `#27272a`).
2. **4-column shell and responsive `InfoDrawer`.**
   - Desktop layout: `64px` (`NavRail`), `300px` (`ThreadsSidebar`), `1fr` (`ChatArea`), and `300px` (`InfoDrawer`).
   - On viewports narrower than `1024px`, `InfoDrawer` renders as a right-aligned overlay drawer instead of compressing `ChatArea`.
3. **Unsupported mockup elements excluded.**
   - Omit the `Công việc` nav tab, `Gọi thoại` / `Gọi video` buttons, fabricated group online count or creation date, and raw keyboard emoji reactions.
   - `+ Mới` in `ThreadsSidebar` opens the existing `PhoneLookupModal`.
4. **Component refinements.**
   - `NavRail`: light-compatible `bg-rail` with `border-r`, `h-10 w-10 rounded-md` buttons, and `bg-primary` active state.
   - `ThreadsSidebar`: `"Tin nhắn"` header, `Phân loại` filter menu, `"Mới"` button, `Ctrl+K` / `⌘K` search shortcut (`Esc` to clear or blur), and segmented `Tất cả | Chưa đọc (N)` tabs.
   - `ChatHeader` and `PinnedBar`: `64px` header with pill member-count badge and single-line `PinnedBar`.
   - `MessageBubble` and `Composer`: `rounded-lg` 1px-bordered bubbles and a `w-0.5 bg-primary` quote/reply accent bar. PNG reactions, sticker picker, link preview, and file upload remain unchanged.
   - `InfoDrawer`: `bg-muted/20 border-l`, 1px `border-b` dividers in place of 8px `SectionBand`, and `TabsList` (`Ảnh | File | Link`) for shared media.
