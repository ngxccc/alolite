---
title: "Desktop UI Audit: Custom Controls and shared/ui Components"
docType: "infrastructure-workflow"
status: "completed"
date: 2026-12-01
author: "ngxccc"
version: "1.0.0"
---

# Desktop UI audit: custom controls and `shared/ui/` components

## Overview & Context

This audit covers `apps/desktop/src/` (`app/`, `features/`, and `shared/ui/`) against `docs/standards/ui-and-frontend.md` (UI-2), `docs/adr/0007-shadcn-base-ui-and-zinc-design-system.md`, and `apps/desktop/components.json`.

### Goals

- Inventory Base UI components present in `apps/desktop/src/shared/ui/` and missing components referenced in standards.
- Identify custom or bypassed HTML controls across `apps/desktop/src/features/` for migration onto `shared/ui/` components.

### Non-goals

- Implementing the component migrations inside `apps/desktop/src/` in this audit report.

## Architecture

### 1. Baseline: available and missing components

- **Present in `apps/desktop/src/shared/ui/`.** `alert-dialog.tsx`, `avatar.tsx`, `badge.tsx`, `button.tsx`, `card.tsx`, `context-menu.tsx`, `dialog.tsx`, `dropdown-menu.tsx`, `input.tsx`, `label.tsx`, `popover.tsx`, `scroll-area.tsx`, `select.tsx`, `separator.tsx`, `slider.tsx`, `sonner.tsx`, `switch.tsx`, `tabs.tsx`, `textarea.tsx`, `tooltip.tsx`, plus domain components (`user-avatar.tsx`, `image-viewer-modal.tsx`, `chat/chat-bubble.tsx`, `chat/chat-message-list.tsx`).
- **Referenced in standards and UI but missing from `shared/ui/`.** `Alert`, `Progress`, `RadioGroup`.
- **Compliant baseline.** Zero raw `<button>`, `<input>`, `<select>`, `<textarea>`, or `<label>` elements exist in `apps/desktop/src/features/` or `apps/desktop/src/app/`. `Dialog`, `AlertDialog`, `DropdownMenu`, `ContextMenu`, `Popover`, `Switch`, and `Select` are already adopted for core overlays and form controls.

### 2. Findings: custom and bypassed UI controls

#### 2.1 Hand-rolled component inside `shared/ui/`

| Location                                     | Symbol   | Current implementation                                                                                                                                                                                                                                                                                                                  | Target component                                                       |
| :------------------------------------------- | :------- | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------- |
| `apps/desktop/src/shared/ui/slider.tsx:6-18` | `Slider` | Raw `<input type="range" data-slot="slider" ... />` instead of `@base-ui/react/slider`; callers (`apps/desktop/src/features/call/components/active-call-bar.tsx:302-318`, `:384-400`; `apps/desktop/src/features/settings/components/tabs/call-tab.tsx:218-225`, `:242-249`, `:283-292`) bind `onChange` with `Number(e.target.value)`. | `Slider` (`@base-ui/react/slider` via `bunx shadcn@latest add slider`) |

#### 2.2 Clickable `<div>` elements acting as interactive controls

| Location                                                                  | Symbol            | Current implementation                                                                                       | Target component                      |
| :------------------------------------------------------------------------ | :---------------- | :----------------------------------------------------------------------------------------------------------- | :------------------------------------ |
| `apps/desktop/src/features/contacts/components/contacts-view.tsx:324-343` | `FriendRow`       | `<div onClick={() => onSelectThread(thread.id)} className="group flex h-14 cursor-pointer ...">`             | `Button` (`variant="ghost"`)          |
| `apps/desktop/src/features/contacts/components/contacts-view.tsx:345-369` | `GroupRow`        | `<div onClick={() => onSelectThread(thread.id)} className="group flex h-15 cursor-pointer ...">`             | `Button` (`variant="ghost"`)          |
| `apps/desktop/src/features/threads/components/info-drawer.tsx:333-358`    | `InfoDrawer`      | `<div key={key} onClick={() => setImageViewerState(...)} className="aspect-square cursor-pointer ...">`      | `Button` (`variant="ghost"`)          |
| `apps/desktop/src/features/chat/components/message-bubble.tsx:141-152`    | `MessageBubble`   | `<div onClick={() => jumpToQuoted(msg)} className="mb-2 flex cursor-pointer ...">`                           | `Button` (`variant="ghost"`)          |
| `apps/desktop/src/features/chat/components/message-media.tsx:294-323`     | `LinkPreviewCard` | `<div onClick={() => void ipc.openExternalUrl(msg.link_url!)} className="mt-2 max-w-90 cursor-pointer ...">` | `Button` (`variant="ghost"`) or `<a>` |
| `apps/desktop/src/features/chat/components/pinned-bar.tsx:18-28`          | `PinnedBar`       | `<div onClick={() => onJumpToPinned(pinnedMessage)} className="flex min-w-0 flex-1 cursor-pointer ...">`     | `Button` (`variant="ghost"`)          |
| `apps/desktop/src/features/settings/components/primitives.tsx:60-70`      | `ChevronRow`      | `<div className="flex min-h-11 cursor-pointer items-center justify-between ...">`                            | `Button` (`variant="ghost"`)          |

#### 2.3 Custom tab switchers and radio controls

| Location                                                                      | Symbol           | Current implementation                                                                                                        | Target component                                           |
| :---------------------------------------------------------------------------- | :--------------- | :---------------------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------- |
| `apps/desktop/src/features/threads/components/threads-sidebar.tsx:291-318`    | `ThreadsSidebar` | `<div className="grid grid-cols-2 rounded-md bg-muted p-1">` with two `<Button variant="ghost">` toggles (`unreadOnly` state) | `Tabs` / `TabsList` / `TabsTrigger` (`shared/ui/tabs.tsx`) |
| `apps/desktop/src/features/chat/components/composer.tsx:320-347`              | `Composer`       | `<div className="flex gap-1 overflow-x-auto ...">` with `<Button variant="ghost" size="xs">` (`stickerTab` state)             | `Tabs` / `TabsList` / `TabsTrigger` (`shared/ui/tabs.tsx`) |
| `apps/desktop/src/features/settings/components/settings-modal.tsx:93-117`     | `SettingsModal`  | `<nav>` with `<Button variant="ghost">` items for vertical settings tabs                                                      | `Tabs orientation="vertical"` (`shared/ui/tabs.tsx`)       |
| `apps/desktop/src/features/contacts/components/contacts-view.tsx:131-160`     | `ContactsView`   | `<nav>` with `<Button variant="ghost">` items for `CONTACT_TABS`                                                              | `Tabs orientation="vertical"` (`shared/ui/tabs.tsx`)       |
| `apps/desktop/src/features/settings/components/tabs/appearance-tab.tsx:12-45` | `AppearanceTab`  | `<Button variant="ghost">` cards with custom radio dot `<div className="h-3.5 w-3.5 rounded-full border-2 ..." />`            | `RadioGroup` / `RadioGroupItem` (add via shadcn)           |

#### 2.4 Custom progress and level bars

| Location                                                                            | Symbol           | Current implementation                                                               | Target component            |
| :---------------------------------------------------------------------------------- | :--------------- | :----------------------------------------------------------------------------------- | :-------------------------- |
| `apps/desktop/src/features/sync/components/phone-sync-modal.tsx:46-53`              | `PhoneSyncModal` | Nested `<div>` bar (`bg-muted` + `bg-primary` with inline `width`)                   | `Progress` (add via shadcn) |
| `apps/desktop/src/features/call/components/active-call-bar.tsx:325-330`, `:407-412` | `ActiveCallBar`  | Nested `<div>` audio level meter (`bg-muted` + `bg-emerald-500` with inline `width`) | `Progress` (add via shadcn) |
| `apps/desktop/src/features/settings/components/tabs/call-tab.tsx:189-194`           | `CallTab`        | Nested `<div>` mic level meter (`bg-muted` + `bg-online` with inline `width`)        | `Progress` (add via shadcn) |

#### 2.5 Custom alerts, cards, badges, dividers, input wrappers, tooltips, and scroll containers

- **Alerts missing `Alert` component in `shared/ui/`.**
  - `apps/desktop/src/features/auth/components/login-view.tsx:338-346` (`LoginView` password error banner)
  - `apps/desktop/src/features/contacts/components/phone-lookup-modal.tsx:72-76` (`PhoneLookupModal` error banner)
  - `apps/desktop/src/features/chat/components/composer.tsx:207-217` (`Composer` locked-group notice)
- **Dividers instead of `Separator` (`shared/ui/separator.tsx`).**
  - `apps/desktop/src/features/settings/components/primitives.tsx:88-90` (`RowDivider`: `<div className="mx-4 h-px bg-border" />`)
  - `apps/desktop/src/features/settings/components/tabs/call-tab.tsx:150`, `:170`, `:227`, `:260` (inline `<div className="border-t border-border" />`)
- **Badges and pills instead of `Badge` (`shared/ui/badge.tsx`).**
  - `apps/desktop/src/features/navigation/components/nav-rail.tsx:69-73` (`RailBtn` unread count pill)
  - `apps/desktop/src/features/threads/components/threads-sidebar.tsx:415-419` (`ThreadsSidebar` unread count pill)
  - `apps/desktop/src/features/chat/components/chat-header.tsx:52-56` (`ChatHeader` member count pill)
  - `apps/desktop/src/features/call/components/active-call-bar.tsx:198-203` (`ActiveCallBar` peer-muted pill)
  - `apps/desktop/src/features/chat/components/message-reactions.tsx:234-240` (`MessageReactionsChip` reaction count pills)
  - `apps/desktop/src/features/chat/components/message-media.tsx:67-69`, `:174-176` (`PhotoMessageMedia` / `VideoMessageMedia` `"HD"` pill)
- **Cards instead of `Card` (`shared/ui/card.tsx`).**
  - `apps/desktop/src/app/app.tsx:121-124` (`App` boot error card)
  - `apps/desktop/src/features/auth/components/login-view.tsx:109` (`LoginView` outer login card)
  - `apps/desktop/src/features/settings/components/tabs/sync-tab.tsx:21-62` (`SyncTab` top hero `bg-card` box)
  - `apps/desktop/src/features/devtools/components/dev-tools-modal.tsx:116-125`, `:130-145` (`DevToolsModal` scanner findings and crypto parameter boxes)
- **Custom `Input` wrappers stripping `Input`'s own border and ring.**
  - `apps/desktop/src/features/contacts/components/contacts-view.tsx:110-118`, `:239-247`
  - `apps/desktop/src/features/contacts/components/phone-lookup-modal.tsx:61-69`
  - `apps/desktop/src/features/threads/components/threads-sidebar.tsx:252-289`
  - `apps/desktop/src/features/chat/components/in-chat-search.tsx:16-34`
- **Native `title` attributes instead of `Tooltip` (`shared/ui/tooltip.tsx`).**
  - `apps/desktop/src/features/chat/components/chat-header.tsx:84`, `:114`, `:125`
  - `apps/desktop/src/features/threads/components/threads-sidebar.tsx:173`, `:211`, `:279`
  - `apps/desktop/src/features/call/components/active-call-bar.tsx:215`, `:236`
  - `apps/desktop/src/shared/ui/image-viewer-modal.tsx:128`, `:140`, `:149`, `:174`
  - `apps/desktop/src/features/chat/components/composer.tsx:309`, `:428`, `:439`, `:462`, `:484`
  - `apps/desktop/src/features/contacts/components/contacts-view.tsx:123`
- **Raw `overflow-y-auto` containers instead of `ScrollArea` (`shared/ui/scroll-area.tsx`).**
  - `threads-sidebar.tsx:321`, `contacts-view.tsx:169`, `forward-modal.tsx:49`, `settings-modal.tsx:93,130`, `dev-tools-modal.tsx:61,84,113,129`, `info-drawer.tsx:178,281`, `login-view.tsx:377`, `composer.tsx:376,401`, `pinned-bar.tsx:46`.
- **Responsive `fixed` drawer.**
  - `apps/desktop/src/features/threads/components/info-drawer.tsx:175-179` (`InfoDrawer` uses `fixed inset-y-0 right-0 z-40 ... lg:static`).

## Operational Flow

```mermaid
sequenceDiagram
  autonumber
  participant Audit as UI Audit Findings
  participant CLI as shadcn CLI (components.json)
  participant Shared as src/shared/ui/*
  participant Features as src/features/*
  participant Gate as Check & Test Gate

  Audit->>CLI: Add missing components (alert, progress, radio-group, slider)
  CLI->>Shared: Generate Base UI components in src/shared/ui/
  Audit->>Features: Replace clickable divs, custom tabs, badges, cards, dividers, and title attributes
  Features->>Gate: Run bun run check && bun test && bun run build
```

## Security & Reliability

- Keeps Base UI portal, focus-trap, and keyboard semantics centralized in `apps/desktop/src/shared/ui/` rather than ad-hoc clickable `<div>` handlers (`UI-2`, `UI-4`).
- Replacing native `title` attributes and custom range/progress markup prevents inconsistent screen-reader and keyboard behavior on `webkit2gtk-4.1`.

## Domain Invariant Taxonomy

| ID       | Rule                                                                                                               | Verification                                                                  |
| :------- | :----------------------------------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------- |
| **UI-2** | Feature modules compose controls from `apps/desktop/src/shared/ui/` rather than raw HTML inputs or clickable divs. | `bun run check:arch` and `apps/desktop/scripts/ui-primitives-hygiene.test.ts` |
| **UI-4** | Icon-only controls and interactive rows preserve `aria-label`, keyboard focus, and `focus-visible` styling.        | `(cd apps/desktop && bun run check && bun test && bun run build)`             |
