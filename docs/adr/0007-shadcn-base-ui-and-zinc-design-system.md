---
status: Accepted
date: 2026-11-25
deciders: ngxccc
---

# 7. shadcn/ui Base UI components and Zinc design system

## Context

`ADR-0003` established `apps/desktop/src/shared/ui/` as a hand-maintained collection of 14 components built on `@radix-ui/react-*`, `asChild` with `@radix-ui/react-slot`, and a 3-layer Zalo Slate and Zinc Dark token stylesheet (`apps/desktop/src/app/styles/globals.css`). Over time, three structural problems emerged:

- Feature slices (`settings/`, `contacts/`, `threads/`, `chat/`, `devtools/`, `navigation/`) still contain duplicated raw `<button>`, `<input>`, `<select>`, `<textarea>`, and ad-hoc modal or card markup instead of shared components.
- `apps/desktop/` has no `components.json`. That blocks `shadcn` CLI upgrades or additions and causes drift across shared UI components.
- Radix `asChild` composition creates nested trigger wrappers (such as `TooltipTrigger asChild` wrapping `DropdownMenuPrimitive.Trigger asChild` wrapping `<button>` in `nav-rail.tsx`), while hardcoded Zalo hex colors (`#005ae0`, `#e5f1ff`, `#1f344d`, `#00378a`) are scattered across feature components.

- **Target module.** `apps/desktop/components.json`, `apps/desktop/src/shared/ui/`, `apps/desktop/src/app/styles/globals.css`, `apps/desktop/src/features/`
- **Spec reference.** `docs/design/shadcn-base-ui-zinc-migration.md`
- **Supersedes (partial).** `docs/adr/0003-tauri-feature-ui-architecture.md` (Section 2.3 UI component library and color theme tokens)

## Decision

Migrate `apps/desktop/` UI components to a single-stack shadcn/ui Base UI (`@base-ui/react`) foundation and adopt the Zinc minimalist design system:

1. **Single-stack Base UI (`@base-ui/react`).** Initialize `apps/desktop/components.json` with a Base UI style preset, replace all 9 `@radix-ui/react-*` packages and `@radix-ui/react-slot` with `@base-ui/react`, and migrate every `asChild` call site to Base UI's `render` prop pattern.
2. **Demand-driven component catalog.** Manage pure UI components in `apps/desktop/src/shared/ui/` via `components.json` and install only components that replace duplicated or raw UI in `features/` (`select`, `alert-dialog`, `card`, `textarea`, `label`). Keep `src/shared/ui/chat/*` and `image-viewer-modal.tsx` as domain components. Unused registry components (Chart, Carousel, Calendar, Menubar, Pagination) are excluded.
3. **3-layer Zinc token normalization.** Preserve the 3-layer CSS variable schema in `apps/desktop/src/app/styles/globals.css` (`--rail`, `--sidebar`, `--canvas`, shadcn core tokens, `--bubble-in`, `--bubble-out`, `--online`, `--warning`) mapped to the Zinc palette (`#FFFFFF`, `#18181B`, and `#E4E4E7` in Light; `#09090B`, `#FAFAFA`, and `#27272A` in Dark), without introducing Material 3 token names. Remove all hardcoded Zalo hex colors from feature components.
4. **Offline `Inter` typography and motion.** Bundle `@fontsource-variable/inter` locally for deterministic Linux `webkit2gtk-4.1` rendering with `tabular-nums`, and constrain UI transition durations to `<= 220ms` with `prefers-reduced-motion` support.

## Positive consequences

- Eliminates 9 separate `@radix-ui/react-*` dependencies and `Slot` or `asChild` indirection in favor of one `@base-ui/react` component model using the `render` prop.
- Replaces duplicated raw HTML controls (`<select>`, `<button>`, `<input>`, ad-hoc confirm modals, settings cards) across `features/` with accessible, keyboard-navigable Base UI components.
- Unifies Light and Dark themes under a high-contrast Zinc palette with zero external font or CDN network calls.

## Negative consequences and risks

- **Breaking selector and composition changes.** Base UI uses `data-checked` and `data-unchecked` instead of Radix's `data-[state=checked]` and `data-[state=unchecked]`, and `render` instead of `asChild`. Missing any call site (such as `SwitchRow` in `primitives.tsx` or nested triggers in `nav-rail.tsx`) causes silent visual or focus regressions.
- **WebKitGTK runtime verification.** Verify portals, focus trapping, and positioning in `@base-ui/react` inside the live `alolite-desktop` (`webkit2gtk-4.1`) binary in addition to running `bun test`.
- **Bundle footprint.** Bundling `@fontsource-variable/inter` adds ~300 KB to `apps/desktop/dist`.

## Explicit tradeoffs

- **Single-stack component swap vs. dual-stack incremental migration.** Accept updating all `asChild` call sites in one coordinated migration instead of running `@radix-ui/*` and `@base-ui/react` simultaneously to avoid competing portal or focus-trap stacks and double bundle weight.
- **Demand-driven registry audit vs. full shadcn dump.** Install only components with concrete feature demand (`Select`, `AlertDialog`, `Card`, `Textarea`, `Label`) instead of adding all ~50+ registry components to avoid unused dependencies (`recharts`, `react-day-picker`, `embla-carousel-react`) and unnecessary `oxlint` or `tsc` overhead.
- **Offline `@fontsource-variable/inter` vs. system font fallback.** Accept ~300 KB local font asset overhead to guarantee consistent Vietnamese `Inter` and `tabular-nums` rendering across Linux distributions without CDN requests.
