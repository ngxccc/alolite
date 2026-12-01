---
title: "Frontend Domain Stores & Media Cache Migration"
docType: "infrastructure-workflow"
status: "approved"
date: "2026-11-25"
author: "ngxccc"
version: "1.0.0"
---

# Frontend domain stores and media cache migration

## Overview and context

`apps/desktop/src/` currently has a split state layer. `useAppStore` in `apps/desktop/src/app/store/use-app-store.ts` runs `appReducer` over `AppState`, then calls `syncDomainStores(next)` to overwrite `useAuthStore`, `useUIStore`, `useChatStore`, and `useContactsStore` under `apps/desktop/src/stores/`. Feature components subscribe to `useAppStore()` and `useChatStore()` without selectors. That causes whole-tree re-renders on every `CoreEventDto` and resets domain-local fields (`devDiagnostics`, `sendingMsgIds`, `syncProgress`, `lastSyncStats`). `mediaCache` in `apps/desktop/src/app/store/coreEvents/media.ts` also grows unbounded in the JS heap.

This specification defines the migration to the architecture in `docs/adr/0006-frontend-domain-stores-and-selector-discipline.md`.

### Goals

- Remove `appReducer`, `AppState`, `useAppStore`, and `syncDomainStores` so the four Zustand and Immer stores under `apps/desktop/src/stores/` own all frontend state.
- Route `CoreEventDto` payloads directly to domain store actions.
- Move `mediaCache` into a bounded LRU cache (`useMediaCacheStore`) so sticker and image hydration does not trigger `useChatStore` subscribers or leak WebView memory.
- Require selector-only subscriptions across all 8 feature slices under `apps/desktop/src/features/` so React Compiler memoization remains effective.

### Non-goals

- Changing `CoreEngine` Rust commands, `CoreEventDto` wire schemas, or `apps/desktop/src/shared/types/ipc.generated.ts`.
- Migrating media and sticker transport from base64 `data_url` payloads to Tauri's `asset:` protocol and `convertFileSrc` (tracked in GitHub issue `#64`).

---

## Architecture

```mermaid
flowchart LR
  subgraph Rust["alolite-desktop (Tauri v2 Host)"]
    CE["CoreEngine"] -->|core-event| ES["TauriEventSink"]
    CMD["Tauri Commands"] --> CE
  end

  subgraph IPC["apps/desktop/src/shared/api/"]
    Bridge["ipc.ts (invoke / listen)"]
  end

  subgraph Router["Event & Lifecycle Coordinator"]
    CR["CoreEvent Router"]
  end

  subgraph Stores["apps/desktop/src/stores/ (Single Source of Truth)"]
    Auth["useAuthStore"]
    Chat["useChatStore"]
    Contacts["useContactsStore"]
    UI["useUIStore"]
    Media["useMediaCacheStore (LRU)"]
  end

  subgraph Features["apps/desktop/src/features/ (Selector-Only)"]
    F1["auth / navigation"]
    F2["threads / chat"]
    F3["contacts / sync"]
    F4["settings / devtools"]
  end

  ES --> Bridge
  Bridge --> CR
  CR --> Auth
  CR --> Chat
  CR --> Contacts
  CR --> UI
  CR --> Media

  Auth -.->|selectors| F1
  Chat -.->|selectors| F2
  Contacts -.->|selectors| F3
  UI -.->|selectors| F4
  Media -.->|keyed lookup| F2
  Features -->|commands| Bridge
```

### Target module changes

- **Shared UI types (`apps/desktop/src/stores/types.ts`).** Move `NavSection`, `ContactsSubTab`, `SettingsTab`, and `ImageViewerState` out of `apps/desktop/src/app/store/app-state.ts` so `useUIStore` and `useContactsStore` do not depend on `app/store/`.
- **Bounded media store (`apps/desktop/src/stores/use-media-cache-store.ts`).** Store `mediaCache` as an insertion-ordered LRU `Map<string, string>` capped at 250 entries, along with sticker store and pack metadata, separate from `useChatStore`.
- **Direct event router (`apps/desktop/src/app/store/coreEvents/`).** Update `handleCoreEvent` and domain handlers (`login.ts`, `messages.ts`, `media.ts`, `sync.ts`, `settings.ts`, `contacts.ts`) to call `.getState()` actions on target Zustand stores instead of returning a cloned `AppState`.
- **Feature slice migration (`apps/desktop/src/features/`).** Replace every `useAppStore()` and bare `useChatStore()` call with granular selectors (`useChatStore((s) => s.selectedThreadId)`) and direct store actions or `ipc` calls.

---

## Operational flow

```mermaid
sequenceDiagram
  autonumber
  participant App as App (apps/desktop/src/app/app.tsx)
  participant IPC as ipc.ts
  participant Core as CoreEngine (Tauri)
  participant Router as CoreEvent Router
  participant Chat as useChatStore
  participant Media as useMediaCacheStore
  participant UI as useUIStore

  App->>IPC: bootstrapState()
  IPC->>Core: invoke("bootstrap_state")
  Core-->>IPC: CoreBootstrapSnapshot
  IPC-->>App: hydrate stores (Auth, Chat, UI)
  App->>IPC: onCoreEvent(handler)

  loop Live Core Events
    Core-->>IPC: emit "core-event" (CoreEventDto)
    IPC->>Router: dispatchCoreEvent(event)
    alt Message / Thread event
      Router->>Chat: appendMessage / setThreads
    else StickerImageReady
      Router->>Media: putMedia(key, data_url) with LRU eviction
    else Status / Modal / Toast event
      Router->>UI: setToast / setDevDiagnostics
    end
  end
```

### Cross-store lifecycle transitions

1. **Bootstrap (`CoreBootstrapSnapshot`).** Hydrate `useAuthStore` (identity and saved accounts), `useChatStore` (threads, settings, and pinned packs), and `useUIStore` (theme, `devMode`, `activeDbPath`, `inlineVideoSupported`) in one coordinator function.
2. **Logout, account switch, and wipe (`LoggedOut`, `AccountSwitched`, `LocalDataWiped`).** Reset `useChatStore`, `useContactsStore`, and `useMediaCacheStore` alongside `useAuthStore.setLoggedOut()` so stale messages or media cannot leak across accounts.

---

## Security and reliability

- **UI thread non-blocking (`INV-3`).** Network, SQLite, and image decoding stay inside `CoreEngine`. Store actions and selectors run synchronous in-memory updates only.
- **Account isolation on switch or wipe.** Resetting `useChatStore`, `useContactsStore`, and `useMediaCacheStore` on `LoggedOut`, `AccountSwitched`, and `LocalDataWiped` prevents cross-account data exposure in the WebView.
- **Bounded WebView memory.** `useMediaCacheStore` evicts oldest entries at capacity so base64 `data_url` payloads do not accumulate without bound in the WebKit process before issue `#64` (`convertFileSrc`) lands.
- **No silent state loss.** Removing `syncDomainStores` stops hardcoded resets of `devDiagnostics`, `sendingMsgIds`, `syncProgress`, and `lastSyncStats`.
- **Verification gate.** Each migration step must pass `(cd apps/desktop && bun run check && bun test && bun run build)`.

---

## Domain invariant taxonomy

| ID           | Invariant                                                                                                                                               | Verification Mapping                                                                               |
| :----------- | :------------------------------------------------------------------------------------------------------------------------------------------------------ | :------------------------------------------------------------------------------------------------- |
| **INV-3**    | The UI thread (`apps/desktop/src/`) never performs blocking I/O; all I/O delegates to `CoreEngine` via `apps/desktop/src/shared/api/ipc.ts`.            | Code review & `oxlint --type-aware` boundary checks                                                |
| **INV-4**    | Message rows in `useChatStore` remain idempotent by `msg_id` / `cli_msg_id` during optimistic send and server echo reconciliation.                      | `apps/desktop/src/stores/stores.test.ts` & `apps/desktop/src/features/chat/utils/messages.test.ts` |
| **INV-FE-1** | Every `apps/desktop/src/stores/` slice is the sole owner of its state; no secondary shadow reducer or `setState` mirror (`syncDomainStores`) may exist. | Removal of `use-app-store.ts` / `app-reducer.ts` + `tsc --noEmit`                                  |
| **INV-FE-2** | Feature components must subscribe via granular Zustand selectors (`useStore((s) => s.field)`); bare `useStore()` calls are disallowed.                  | `rg "use(Auth                                                                                      | UI  | Chat | Contacts)Store\(\)" apps/desktop/src/` returns zero matches |
| **INV-FE-3** | `useMediaCacheStore` enforces a strict upper bound on cached `data_url` entries via LRU eviction.                                                       | Unit test in `apps/desktop/src/stores/stores.test.ts`                                              |
