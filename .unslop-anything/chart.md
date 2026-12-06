# unslop-anything chart: AloLite Desktop

## Context

- **Product:** AloLite, a lightweight native Linux/desktop Zalo client for daily Vietnamese messaging, voice calls, and contact management.
- **Platforms:** Desktop (Tauri v2: `webkit2gtk-4.1` on Linux, `WebView2` on Windows). Mobile viewports (`375px`) are out of scope for the desktop shell.
- **Stack:** React 19 + React Compiler, TypeScript, Vite 8, Tailwind CSS v4, `@base-ui/react` (`shadcn` `base-nova`/`zinc`), Zustand 5 + Immer, `@tanstack/react-virtual`, `lucide-react`, `sonner`.
- **Top tasks:**
  1. First-run sign-in (QR or password) and saved-account selection.
  2. Returning-user messaging: switch conversations (mouse or keyboard), search/read messages, send text/media/stickers/polls, manage contacts and settings.

## Brand and design system decisions

- **Design system:** `docs/adr/0007-shadcn-base-ui-and-zinc-design-system.md` (with 2026-12-06 amendment).
- **Surfaces:** 3-layer Zinc chrome (`--rail`, `--sidebar`, `--canvas`, `--card`, `--muted`, `--border`) stays neutral in Light and Dark modes.
- **Brand accent:** Restrained AloLite Cobalt (`--primary`: `#0f52ba`/`#ffffff` Light, `#60a5fa`/`#09090b` Dark for >=5.6:1 `text-primary` across all dark Zinc surfaces; `--bubble-out`: `#0f52ba`/`#ffffff` Light, `#1d4ed8`/`#ffffff` Dark; `--ring`: `#0f52ba` Light, `#60a5fa` Dark), meeting WCAG AA in both themes.
- **Semantic status:** `--online` (`#15803d` Light with `#ffffff` `--online-foreground`; `#22c55e` Dark with `#052e16` `--online-foreground`).
- **Typography:** Offline `@fontsource-variable/inter` with `tabular-nums` for counts, badges, file sizes, and timestamps; zero external CDN/Google Fonts requests.
- **Motion:** Explicit property transitions (`<= 220ms`, no `transition-all`) with global `prefers-reduced-motion: reduce` kill-switch in `globals.css`.

## Accepted exceptions

- `default-font` (`Inter Variable`): Waived per `ADR-0007`. Offline `@fontsource-variable/inter` is intentionally bundled for deterministic Vietnamese diacritic and `tabular-nums` rendering on Linux `webkit2gtk-4.1`.
- `reduced-motion` (per-component): Waived because `apps/desktop/src/app/styles/globals.css` enforces a global `@media (prefers-reduced-motion: reduce)` rule across all elements.
- `focus-removed` on Base UI popup/panel containers (`src/shared/ui/{alert-dialog,context-menu,dialog,dropdown-menu,input-otp,popover,tabs}.tsx`): Waived because Base UI manages focus rings on inner focusable controls rather than container shells.

## Automated regression lever

`apps/desktop/scripts/ui-primitives-hygiene.test.ts` enforces:
- No raw `<button>`, `<input>`, `<select>`, `<textarea>`, `<table>`, or `<label>` outside `src/shared/ui/`.
- No focus-ring stripping (`focus-visible:outline-none`, `focus-visible:ring-0` without parent `focus-within:ring-*`).
- No `transition-all`.
- No raw token bypasses (`bg-red-600`, `hover:bg-white/`, `text-[hsl(var(`, `dark:border-[rgba(`).
- Required `aria-label` / `aria-labelledby` / `sr-only` text on icon-only `<Button size="icon*">`.
- No clickable `<div onClick>`, `<img onClick>`, or `<span onClick>` in `src/features/` without semantic `role=` or explicit focus-delegate annotation.
