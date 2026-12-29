# Frontend UI standards

These standards govern `apps/desktop`, which runs Tauri v2, React 19, TypeScript, Tailwind CSS v4, and `@base-ui/react`. Apply layers bottom-up from `UI-1` to `UI-5`.

## UI-1: design tokens, typography, assets

- **3-layer Zinc tokens.** Define and consume CSS custom properties in `apps/desktop/src/app/styles/globals.css` (`--rail`, `--sidebar`, `--canvas`, shadcn core tokens, `--bubble-in`, `--bubble-out`, `--online`, `--warning`) mapped to the Zinc palette (`ADR-0007`). Never scatter hardcoded Zalo hex colors (`#005ae0`, `#e5f1ff`, `#1f344d`) across feature components.
- **Restrained semantic styles.** Use neutral backgrounds at rest for destructive triggers (`Button variant="destructive"`) and status notices, reserving solid `bg-destructive` fills for hover and active destructive states. Keep UI transition durations `<= 220ms` with `prefers-reduced-motion` support.
- **Icons without raw emojis.** Import SVG icons from `lucide-react` and use embedded PNG reaction and logo assets from `assets/`. Never use raw keyboard emojis in UI code (`AGENTS.md`). Use icons only where they add functional clarity, and do not decorate repetitive static rows with redundant icons.
- **Offline `Inter` typography.** Bundle `@fontsource-variable/inter` locally for deterministic Linux `webkit2gtk-4.1` rendering (`ADR-0007`). Apply `tabular-nums` to counts, unread badges, file sizes, and timestamps. Never make external Google Fonts or CDN font requests.

## UI-2: feature component architecture

- **Shadcn Base UI components SSOT.** Compose controls, inputs, labels, alerts, cards, badges, dialogs, dropdowns, context menus, switches, tabs, and tooltips from `apps/desktop/src/shared/ui/` (`@base-ui/react`, `ADR-0007`) instead of hand-rolling raw `<button>`, `<input>`, `<select>`, `<textarea>`, or modal markup in `features/`. Keep domain chat widgets (including `<TypingDots />`) in `apps/desktop/src/shared/ui/chat/` and `image-viewer-modal.tsx`; never hand-roll `animate-bounce` dot markup in `features/` (`no-handrolled-typing-dots`).
- **Shadcn CLI-first components.** Whenever a standard Shadcn Base UI component is missing from `apps/desktop/src/shared/ui/`, add it via `cd apps/desktop && bunx shadcn@latest add <component>` configured by `apps/desktop/components.json`. Never import `@radix-ui/*` or use `asChild`. Compose triggers using Base UI's `render` prop and `data-checked` or `data-unchecked` selectors (`ADR-0007`).
- **Flat container hierarchy.** Keep at most one `Card` or `border` container per visual region. Do not nest decorative inner bordered or tinted sub-boxes around static metadata or descriptions. Reserve inner borders for interactive controls, discrete list rows with per-item actions, alert banners, and dialogs.
- **Feedback channels.** Use inline status or alert banners for persistent connection, login, or validation errors that require user action. Use ephemeral notifications only for standalone background confirmations whose result is not already visible in place.

## UI-3: Tauri IPC, stores, trust boundaries

- **Feature-based layout.** Organize `apps/desktop/src/` by `app/`, `features/<domain>/`, `shared/`, and `stores/` (`ADR-0003`). Cross-feature dependencies must remain acyclic, and shared utilities live in `shared/`.
- **Strict IPC boundary under INV-3.** `apps/desktop` never performs direct HTTP requests, SQLite queries, file decryption, or blocking I/O. Invoke Tauri commands and consume typed `CoreEventDto` payloads from `apps/desktop/src/shared/types/ipc.generated.ts`.
- **Zustand domain store selectors.** Keep domain state in dedicated Zustand stores under `apps/desktop/src/stores/` with Immer updates where appropriate (`ADR-0006`). Components must subscribe via fine-grained atomic selectors (`useThreadsStore((s) => s.activeThreadId)`) and never destructure whole stores at high-frequency render boundaries such as the chat list or message stream.
- **Bulk thread updates bypass Immer.** `hydrateBootstrap`, `setThreads`, `mergeThreadsUpdate`, and `applyThreadSettings` in `use-chat-store.ts` must call plain `set({ ... })` rather than `set((draft) => ...)` so Immer does not traverse and auto-freeze `threads`/`threadsById` on hot sync paths (`no-immer-bulk-thread-update`).
- **Store-owned timers for shared ephemeral TTL state.** Ephemeral state rendered across multiple views (such as `typingByThread` in `ChatArea` and `ThreadsSidebar`) must own a single expiry timer in the store with a small positive buffer (`>= 16ms`) and clear it on thread switch, bootstrap, and session reset. Never rely on a component-local `useEffect` scoped only to the selected item.
- **Virtualization.** Long message histories and thread lists use `@tanstack/react-virtual` so scrolling stays constant-time.
- **Strict IPC session guards in batch loops.** Any IPC command whose caller relies on `try/catch` or `.catch()` for rollback or partial-failure reporting must route through `dispatchStrict()` in `apps/desktop/src/shared/api/ipc.ts` and return `Result<(), CoreErrorDto>` from `CoreEngine::dispatch_command`. Sequential async batch loops (forward, delete, download) must capture the active account `uin` before starting and abort immediately if `useAuthStore.getState().uin` changes mid-batch.
- **Store lifecycle parity for modal selection state.** Any transient message-selection or batch-modal state in `useChatStore` must reset on thread switch, session reset, bootstrap hydration, active thread removal, and local wipe, and must prune deleted or recalled items in place. Grouped timeline rows (such as photo albums) must toggle and reflect all underlying message keys atomically.

## UI-4: error recovery accessibility

- **Sanitized error messages.** Show safe Vietnamese user-facing error messages. Never dump raw cookies, `zpw_sek`, tokens, stack traces, or internal session fragments into the DOM.
- **Localized accessibility.** All user-facing copy is Vietnamese, while code, symbols, and comments are English (`docs/standards/code-comment-taxonomy.md`). Mark decorative icons `aria-hidden="true"`, provide `aria-label` on icon-only controls, preserve keyboard navigation and `focus-visible` rings, and verify Base UI portals and dialogs in live `webkit2gtk-4.1`.
- **Overlay `Escape` hygiene with `inert` selection wrappers.** Window-level `Escape` listeners must check `e.defaultPrevented` and yield whenever a dialog, modal, or in-chat search bar is open. Selection rows (`role="checkbox"`) wrapping interactive message bubbles must apply `inert` (not only `pointer-events-none`) to the inner bubble container so nested buttons cannot capture keyboard focus.

## UI-5: UI verification tests

- **Store unit specs.** Write `*.test.ts` and `*.spec.ts` tests under `apps/desktop/` for pure state transitions, store timers, `dispatchCoreEvent` handlers, and formatting helpers using `bun test`. Do not test dead code or constant tautologies.
- **Required gates.** Run `(cd apps/desktop && bun run check && bun test && bun run build)` before review (`oxfmt --check .`, `oxlint --type-aware`, `lint:tailwind`, `tsc --noEmit`, `bun test`, `vite build`).
