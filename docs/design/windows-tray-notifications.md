---
title: "Windows System Notifications When Closed to Tray"
docType: "feature-workflow"
status: "approved"
date: 2026-12-06
author: "ngxccc"
version: "1.0.0"
---

# Windows system notifications when closed to tray

Specification for GitHub Issue [#317](https://github.com/ngxccc/alolite/issues/317): reliable Windows 10/11 toast delivery when `AloLite` is hidden or closed to the system tray, lossless active-thread suspend/restore in Rust, and `notification_show_avatar` live-update parity.

## Overview & Context

### Problem statement

On Windows, closing `AloLite` to the system tray (`minimize_to_tray = true`) causes incoming message notifications to disappear silently. Root-cause analysis identified four defects across `crates/alolite-desktop/`:

1. **Unregistered Windows AUMID and missing process AUMID binding.** `crates/alolite-desktop/Cargo.toml` uses `tauri-plugin-notification = "2.8"` (locked `2.8.1`), which routes Windows toasts through `notify-rust 4.19.0` -> `tauri-winrt-notification 0.8.1` -> `windows 0.62.2`. Although `crates/alolite-desktop/tauri.conf.json` declares `identifier: "io.github.ngxccc.alolite"`, `productName: "AloLite"`, and `bundle.windows.nsis.installMode: "currentUser"`, `alolite-desktop` never calls `SetCurrentProcessExplicitAppUserModelID` at startup and never ensures `HKCU\Software\Classes\AppUserModelId\io.github.ngxccc.alolite` (`DisplayName`, `IconUri`) exists. Outside a freshly installed NSIS Start Menu shortcut (portable runs, `cargo run`, dev builds, moved binaries, or deleted shortcuts), Windows silently drops toasts.
2. **Window hide / close-to-tray leaves `active_thread_id` active.** `main.rs` (`WindowEvent::CloseRequested`), `tray.rs` (`TrayController::hide_main_window`), and `tray.rs` (`toggle_window_visibility`) hide `"main"` without notifying `NotificationController`. `DesktopNotificationTracker::is_thread_suppressed` (`state/notifications.rs`) suppresses notifications when `focus.is_actively_focused() && active_thread_id == Some(thread_id)` and immediately records those message keys in `seen_keys`. Any transient Windows visibility/focus lag during hide silently suppresses and permanently deduplicates incoming messages.
3. **Active-thread restore asymmetry.** `apps/desktop/src/stores/host-sync.ts` memoizes `lastSyncedActiveThreadId` and invokes `set_active_thread` only on Zustand `activeSection` or `selectedThreadId` changes. Naively clearing `active_thread_id = None` on hide without restoring it on show/focus would break active-thread suppression after restoring from tray until the user manually switches threads.
4. **Diagnostics gap and secondary settings bug.** `notifications.rs` logs `.show()` failures but emits no startup AUMID registration diagnostics. Separately, `DesktopNotificationTracker::handle_event_at` (`state/notifications.rs`) handles `CoreEvent::SettingsUpdated` by updating `enable_notifications` and `play_notification_sound`, but omits `self.notification_show_avatar = settings.notification_show_avatar`.

### Goals

- Bind the Windows process AUMID and idempotently register `HKCU\Software\Classes\AppUserModelId\io.github.ngxccc.alolite` (`DisplayName = "AloLite"`, `IconUri`) at startup without admin elevation or blocking the UI thread (`INV-3`).
- Own active-thread suspend/restore in `DesktopNotificationTracker` and `NotificationController` across every window hide/show path so hidden windows never suppress messages and restored windows immediately resume active-thread suppression without frontend IPC changes.
- Fix `CoreEvent::SettingsUpdated` to update `notification_show_avatar` and emit structured, non-panicking `notifications`-tagged diagnostics on AUMID or dispatch failures.

### Non-goals

- Replacing `tauri-plugin-notification` with a custom WinRT toast XML pipeline or rendering per-sender avatar thumbnails via WinRT `<image placement="appLogoOverride">` (`notify-rust`'s `.icon()` is a no-op on Windows; app branding uses AUMID `IconUri`).
- Modifying NSIS installer scripts or creating Start Menu `.lnk` shortcuts at runtime.
- Changing Linux `org.freedesktop.Notifications` D-Bus dispatch, macOS notification handling, or `apps/desktop/` Zustand stores and IPC commands.

## Architecture

All changes stay inside `crates/alolite-desktop/` (respecting `ADR-0004`: window lifecycle and OS notification host integration stay out of `alolite-core`).

```mermaid
flowchart LR
    Startup["main.rs startup"] -->|"1. bind_process_aumid (Win32)"| AUMID["windows_aumid.rs (#[cfg(windows)])"]
    Startup -->|"2. async setup before background loops"| AUMID
    AUMID -->|"HKCU AppUserModelId + IconUri"| Reg["Windows Registry (HKCU)"]

    Hide["CloseRequested / hide_main_window / toggle(hide)"] -->|"on_window_hidden()"| Ctrl["NotificationController"]
    Show["show_main_window / toggle(show) / focus_main_window / Focused(true)"] -->|"on_window_shown()"| Ctrl
    Ctrl -->|"short Mutex lock"| Tracker["DesktopNotificationTracker (window_hidden + suspended_active_thread_id)"]
    Ctrl -->|"spawn_blocking"| Plugin["tauri-plugin-notification 2.8.1"]
```

### 1. Windows AUMID bootstrap (`crates/alolite-desktop/src/windows_aumid.rs`)

Add a `#[cfg(windows)]` module using direct `extern "system"` FFI against `shell32` (`SetCurrentProcessExplicitAppUserModelID`) and `advapi32` (`RegCreateKeyExW`, `RegSetValueExW`, `RegCloseKey`) with zero `Cargo.toml`/`Cargo.lock` changes:

| Step                      | Function                                                                           | Execution context                                                                                 | Behavior                                                                                                                                                                                                                                             |
| :------------------------ | :--------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------ | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Process binding**       | `bind_process_aumid(aumid: &str)`                                                  | `main()` right after `init_desktop_logging`, before `tauri::Builder::build`                       | Converts `aumid` (`"io.github.ngxccc.alolite"`) to a NUL-terminated UTF-16 buffer (`*const u16`) and calls `SetCurrentProcessExplicitAppUserModelID` via `shell32` FFI. Must run before WebView2 window or tray HWND creation.                       |
| **Registry registration** | `ensure_aumid_registry(aumid: &str, display_name: &str, icon_path: Option<&Path>)` | Async setup task in `main.rs` (`spawn_blocking`) before `engine.start_background_loops(api_port)` | Idempotently creates `HKCU\Software\Classes\AppUserModelId\{aumid}` and sets `REG_SZ` `DisplayName` (`"AloLite"`) and, when available, `REG_SZ` `IconUri` pointing to the cached PNG written by `ensure_notification_app_icon_file(&app_cache_dir)`. |

- **SSOT:** Both steps read the AUMID (`"io.github.ngxccc.alolite"`) and display name (`"AloLite"`) from `app.config()` / shared constants matching `tauri.conf.json`.
- **Fail-open (`INV-3`):** Registry and icon I/O never run on the UI thread. Any Win32 `HRESULT` or registry error is logged via `logger::log_tag("notifications", LogLevel::Warn, ...)` without panicking or aborting startup.
- **Cross-platform testability:** Pure helpers (`aumid_registry_subkey(aumid: &str) -> Result<String, &'static str>`, `validate_aumid`, `normalize_display_name`, `format_icon_uri`) compile and run unit tests on Linux, macOS, and Windows.

### 2. Rust-owned active-thread suspend and restore

Extend `DesktopNotificationTracker` (`crates/alolite-desktop/src/state/notifications.rs`) with two fields:

- `window_hidden: bool` (default `false`)
- `suspended_active_thread_id: Option<String>` (default `None`)

State transition rules:

| Event / Call                                  | State mutation                                                                                                                                                                                                                                                                                                                                       |
| :-------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `on_window_hidden()`                          | Sets `window_hidden = true`. If `active_thread_id` is `Some(id)`, moves it into `suspended_active_thread_id = Some(id)` and leaves `active_thread_id = None`. Idempotent on repeated calls.                                                                                                                                                          |
| `on_window_shown()`                           | Sets `window_hidden = false`. If `active_thread_id` is `None`, moves `suspended_active_thread_id.take()` into `active_thread_id`. Otherwise drops `suspended_active_thread_id`.                                                                                                                                                                      |
| `set_active_thread(next)`                     | Normalizes `next`. If `window_hidden == true`, stores `suspended_active_thread_id = next` and keeps `active_thread_id = None`. If `window_hidden == false`, sets `active_thread_id = next` and clears `suspended_active_thread_id = None`.                                                                                                           |
| `clear_session_state()`                       | Clears both `active_thread_id = None` and `suspended_active_thread_id = None` (preserving `window_hidden`), preventing cross-account thread leakage after logout or account switch while hidden.                                                                                                                                                     |
| `is_thread_suppressed(thread_id, focus, now)` | Returns `true` if notifications are disabled or the thread is hidden/muted. Returns `false` immediately if `self.window_hidden` is `true` (defense-in-depth against OS `is_visible()`/`is_focused()` races). Otherwise suppresses iff `focus.is_actively_focused() && !thread_id.is_empty() && self.active_thread_id.as_deref() == Some(thread_id)`. |

`NotificationController` (`crates/alolite-desktop/src/notifications.rs`) exposes `on_window_hidden(&self)` and `on_window_shown(&self)`, each acquiring `self.tracker` for a short in-memory update with zero OS IPC under the lock.

Host wiring across all visibility paths:

| Call site                                                      | Action                                                                                                                                                                                                                                   |
| :------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `main.rs` — `WindowEvent::CloseRequested` (`minimize_to_tray`) | Calls `tray.hide_main_window()` (which invokes `on_window_hidden()`).                                                                                                                                                                    |
| `tray.rs` — `TrayController::hide_main_window`                 | Hides `"main"` and invokes `notifications.on_window_hidden()` via `AppCoreState`. Covers `--start-hidden` and `CloseRequested`.                                                                                                          |
| `tray.rs` — `TrayController::show_main_window`                 | Unminimizes, shows, and focuses `"main"`, then invokes `notifications.on_window_shown()`.                                                                                                                                                |
| `tray.rs` — `toggle_window_visibility`                         | Invokes `on_window_hidden()` on the hide branch and `on_window_shown()` on the show branch.                                                                                                                                              |
| `deep_link.rs` — `focus_main_window`                           | Delegates to `tray.show_main_window()` when tray exists; in the no-tray fallback, invokes `notifications.on_window_shown()`.                                                                                                             |
| `main.rs` — `WindowEvent::Focused(true)`                       | Invokes `state.notifications.on_window_shown()` to catch OS taskbar/Alt+Tab restores that bypass `TrayController`. (`Focused(false)` does not hide the window; `focus.is_actively_focused()` already handles unfocused visible windows.) |

### 3. Secondary fix and diagnostics

- In `DesktopNotificationTracker::handle_event_at` (`state/notifications.rs`), update `self.notification_show_avatar = settings.notification_show_avatar;` inside the `CoreEvent::SettingsUpdated(settings)` arm.
- In `notifications.rs`, log structured `notifications`-tagged warnings on Windows `.show()` failure with notification `id` and `thread_id` (never logging message body text, `INV-2`), and log AUMID binding/registration failures at startup.

## Key Trade-Offs

| Decision                          | Chosen option                                                                             | Alternative rejected                                                 | Rationale                                                                                                                                                                                                                                                                          |
| :-------------------------------- | :---------------------------------------------------------------------------------------- | :------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Windows toast backend**         | Keep `tauri-plugin-notification` 2.8.1 + `#[cfg(windows)]` AUMID bootstrap                | Direct `tauri-winrt-notification` XML dispatch                       | Preserves `on_action` (`Toast::on_activated`), `remove_active`, and `remove_all_active`; adds zero new crates to `Cargo.lock`; fixes the actual root cause (unregistered/unbound AUMID). Per-sender WinRT avatar XML can be layered later without reworking tracker or AUMID code. |
| **Active-thread suspend/restore** | Rust-owned `window_hidden` + `suspended_active_thread_id` in `DesktopNotificationTracker` | Frontend `visibilitychange` listener calling `set_active_thread` IPC | Zero IPC churn, zero `apps/desktop/` diff, and immune to WebView2 `document.visibilityState` suspension lag after `win.hide()`.                                                                                                                                                    |
| **Registry scope**                | `HKCU\Software\Classes\AppUserModelId\...`                                                | `HKLM` or runtime Start Menu `.lnk` creation                         | Matches `installMode: "currentUser"`, requires no UAC elevation, and works identically for NSIS, portable, and `cargo run` launches.                                                                                                                                               |

## Core Invariants

- **INV-N1 (Windows AUMID binding and registration).** On Windows, `bind_process_aumid` runs before window creation and `ensure_aumid_registry` idempotently registers `HKCU\Software\Classes\AppUserModelId\io.github.ngxccc.alolite` (`DisplayName = "AloLite"`, `IconUri`) off the UI thread (`INV-3`) before background message loops start.
- **INV-N2 (Hidden-window non-suppression).** While `window_hidden == true`, `DesktopNotificationTracker::is_thread_suppressed` never suppresses a thread due to active-thread matching regardless of transient `WindowFocusState` values, and `active_thread_id()` returns `None`.
- **INV-N3 (Lossless active-thread restore).** Hiding and restoring `"main"` restores the prior `active_thread_id` (or the latest `set_active_thread` value received while hidden) without frontend IPC; session reset (`LoggedOut`, `AccountSwitched`, `LocalDataWiped`, `SessionExpired`) clears both active and suspended thread IDs.
- **INV-N4 (Settings parity and fail-open diagnostics).** `CoreEvent::SettingsUpdated` updates `notification_show_avatar` alongside `enable_notifications` and `play_notification_sound`; AUMID and toast dispatch errors log structured warnings without message body PII (`INV-2`) and never panic.

## Quality Control Gates & Verification Plan

| Gate     | Requirement                                                                                      | Automated / Manual Verification                                                                                                                                                                                                                                                                                               |
| :------- | :----------------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **QC-1** | Windows AUMID bound and registered (`DisplayName`, `IconUri`); toasts appear when closed to tray | Unit test for `aumid_registry_subkey` and AUMID validation; Windows build check (`cargo check --target x86_64-pc-windows-msvc` / CI Windows job); manual Windows 10/11 verification launching `alolite-desktop.exe` (both NSIS and portable), closing to tray, and receiving a message.                                       |
| **QC-2** | Close/hide to tray clears active-thread suppression and prevents silent `seen_keys` consumption  | Unit tests in `state/notifications.rs`: `on_window_hidden` clears `active_thread_id`; incoming `WsMessagesReceived` for that thread produces a `DesktopNotification` even if `WindowFocusState` transiently reports `{ visible: true, minimized: false, focused: true }` (`INV-N2`).                                          |
| **QC-3** | Restoring from tray resumes active-thread suppression without switching threads                  | Unit tests in `state/notifications.rs`: hide -> receive notification -> `on_window_shown` restores `active_thread_id` -> next message for same thread is suppressed when focused; `set_active_thread` while hidden updates suspended target; `LoggedOut` / `AccountSwitched` while hidden clears suspended target (`INV-N3`). |
| **QC-4** | `notification_show_avatar` live update and non-panicking diagnostics                             | Unit test in `state/notifications.rs` verifying `CoreEvent::SettingsUpdated` toggles `show_avatar_enabled()`; `cargo test --locked`, `cargo clippy --workspace --all-targets -- -D warnings`, and `bun run check:arch`.                                                                                                       |
