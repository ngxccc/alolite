//! System tray icon, context menu (Show/Hide, Quit), window visibility toggling,
//! and serialized real-time unread badge synchronization.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(not(target_os = "linux"))]
use crate::state::tray::format_tray_tooltip;
#[cfg(target_os = "linux")]
use crate::state::tray::{format_tray_title, format_tray_unread_summary};
use crate::state::tray::{BadgeIconCompositor, UnreadBadgeTracker};
use alolite_core::clock;
use alolite_core::protocol::messaging::Thread;
use alolite_core::{logger, AppSettings, CoreEvent};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WebviewWindowBuilder, Wry};
use tauri_plugin_window_state::WindowExt;
use tokio::sync::watch;

use crate::commands::AppCoreState;
use crate::launcher_badge;
use crate::tray_host::TrayHostMonitor;

const TRAY_ID: &str = "alolite-tray";
const MENU_TOGGLE_ID: &str = "tray-toggle-visibility";
const MENU_NOTIFICATIONS_ID: &str = "tray-toggle-notifications";
const MENU_QUIT_ID: &str = "tray-quit";
const TRAY_ICON_SIZE: u32 = 64;
const APP_ICON_PNG: &[u8] = alolite_core::APP_ICON_PNG;

const LABEL_SHOW: &str = "Mở AloLite";
const LABEL_HIDE: &str = "Ẩn AloLite";
const LABEL_NOTIFICATIONS_ON: &str = "Thông báo tin nhắn: Bật";
const LABEL_NOTIFICATIONS_OFF: &str = "Thông báo tin nhắn: Tắt";
const LABEL_QUIT: &str = "Thoát AloLite";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrayDesiredState {
    unread_count: u32,
    notifications_enabled: bool,
}

pub struct TrayController {
    app: AppHandle,
    profile: Option<String>,
    compositor: BadgeIconCompositor,
    host_monitor: Arc<TrayHostMonitor>,
    tracker: Mutex<UnreadBadgeTracker>,
    state_tx: watch::Sender<TrayDesiredState>,
    seeded: AtomicBool,
    webview_unloaded: AtomicBool,
    toggle_item: MenuItem<Wry>,
    notifications_item: CheckMenuItem<Wry>,
    tray: TrayIcon<Wry>,
}

impl TrayController {
    pub fn new(
        app: &AppHandle,
        profile: Option<String>,
        initially_visible: bool,
    ) -> anyhow::Result<Arc<Self>> {
        let host_monitor = TrayHostMonitor::start();
        let compositor = BadgeIconCompositor::from_png_bytes(APP_ICON_PNG, TRAY_ICON_SIZE)?;
        let base = compositor.base_icon();
        let base_image = Image::new_owned(base.rgba, base.width, base.height);

        let initial_label = if initially_visible {
            LABEL_HIDE
        } else {
            LABEL_SHOW
        };
        let toggle_item =
            MenuItem::with_id(app, MENU_TOGGLE_ID, initial_label, true, None::<&str>)?;
        let notifications_item = CheckMenuItem::with_id(
            app,
            MENU_NOTIFICATIONS_ID,
            LABEL_NOTIFICATIONS_ON,
            true,
            true,
            None::<&str>,
        )?;
        let separator = PredefinedMenuItem::separator(app)?;
        let quit_item = MenuItem::with_id(app, MENU_QUIT_ID, LABEL_QUIT, true, None::<&str>)?;
        let menu = Menu::with_items(
            app,
            &[&toggle_item, &notifications_item, &separator, &quit_item],
        )?;

        let toggle_for_menu = toggle_item.clone();
        let toggle_for_click = toggle_item.clone();
        let notifications_for_menu = notifications_item.clone();

        let builder = TrayIconBuilder::with_id(TRAY_ID)
            .icon(base_image)
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(move |app_handle, event| match event.id().as_ref() {
                MENU_TOGGLE_ID => toggle_window_visibility(app_handle, &toggle_for_menu),
                MENU_NOTIFICATIONS_ID => {
                    toggle_notifications(app_handle, &notifications_for_menu);
                }
                MENU_QUIT_ID => quit_application(app_handle),
                _ => {}
            })
            .on_tray_icon_event(move |tray_icon, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    toggle_window_visibility(tray_icon.app_handle(), &toggle_for_click);
                }
            });

        #[cfg(target_os = "linux")]
        let builder = builder.title(format_tray_title(profile.as_deref()));
        #[cfg(not(target_os = "linux"))]
        let builder = builder.tooltip(format_tray_tooltip(profile.as_deref(), 0));

        let tray = builder.build(app)?;

        let initial_state = TrayDesiredState {
            unread_count: 0,
            notifications_enabled: true,
        };
        let (state_tx, mut state_rx) = watch::channel(initial_state);
        let ctrl = Arc::new(Self {
            app: app.clone(),
            profile,
            compositor,
            host_monitor,
            tracker: Mutex::new(UnreadBadgeTracker::new()),
            state_tx,
            seeded: AtomicBool::new(false),
            webview_unloaded: AtomicBool::new(false),
            toggle_item,
            notifications_item,
            tray,
        });

        // Single serialized consumer coalesces badge/menu bursts, offloads blocking tray
        // main-thread round-trips onto `spawn_blocking`, and wakes when a temporary mute expires.
        let weak = Arc::downgrade(&ctrl);
        tauri::async_runtime::spawn(async move {
            let mut applied = initial_state;
            loop {
                let next_expiry = weak.upgrade().and_then(|c| {
                    let guard = c
                        .tracker
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.next_mute_expiry(clock::unix_now())
                });

                let changed = match next_expiry {
                    Some(until) => {
                        let wait_secs = (until - clock::unix_now()).max(1) as u64;
                        tokio::select! {
                            res = state_rx.changed() => res.is_ok(),
                            () = tokio::time::sleep(std::time::Duration::from_secs(wait_secs)) => {
                                if let Some(c) = weak.upgrade() {
                                    let refreshed = {
                                        let guard = c
                                            .tracker
                                            .lock()
                                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                                        guard.total_unread()
                                    };
                                    c.publish_desired_state(Some(refreshed), None);
                                }
                                true
                            }
                        }
                    }
                    None => state_rx.changed().await.is_ok(),
                };

                if !changed {
                    break;
                }
                let Some(c) = weak.upgrade() else {
                    break;
                };
                let target = *state_rx.borrow_and_update();
                if target == applied {
                    continue;
                }
                let count_changed = target.unread_count != applied.unread_count;
                let notif_changed = target.notifications_enabled != applied.notifications_enabled;
                applied = target;

                let c_for_tray = Arc::clone(&c);
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort tray icon and menu update task"
                )]
                let _ = tokio::task::spawn_blocking(move || {
                    if count_changed {
                        c_for_tray.apply_tray_visuals(target.unread_count);
                    }
                    if notif_changed {
                        sync_notifications_item(
                            &c_for_tray.notifications_item,
                            target.notifications_enabled,
                        );
                    }
                })
                .await;
                if count_changed {
                    launcher_badge::update_launcher_badge_async(&c.app, target.unread_count).await;
                }
            }
        });

        Ok(ctrl)
    }

    pub fn is_tray_available(&self) -> bool {
        self.host_monitor.is_available()
    }

    pub fn is_webview_unloaded(&self) -> bool {
        self.webview_unloaded.load(Ordering::Acquire)
    }

    pub fn apply_initial_settings(&self, settings: &AppSettings) {
        let count = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.apply_settings(settings)
        };
        self.publish_desired_state(Some(count), Some(settings.enable_notifications));
    }

    pub fn show_main_window(&self) {
        if let Some(win) = self.app.get_webview_window("main") {
            self.webview_unloaded.store(false, Ordering::Release);
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort tray window restore"
            )]
            {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        } else if let Some(cfg) = self.app.config().app.windows.first() {
            match WebviewWindowBuilder::from_config(&self.app, cfg).and_then(|b| b.build()) {
                Ok(win) => {
                    self.webview_unloaded.store(false, Ordering::Release);
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort window state restore and focus after recreating unloaded webview"
                    )]
                    {
                        let _ = win.restore_state(crate::WINDOW_STATE_FLAGS);
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                }
                Err(err) => {
                    logger::log_tag(
                        "tray",
                        logger::LogLevel::Warn,
                        &format!("failed to recreate main webview from tray: {err}"),
                    );
                    return;
                }
            }
        }
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort tray menu label sync"
        )]
        let _ = self.toggle_item.set_text(LABEL_HIDE);
        if let Some(state) = self.app.try_state::<AppCoreState>() {
            state.notifications.on_window_shown();
        }
    }

    pub fn hide_main_window(&self) {
        let should_unload = self.is_tray_available()
            && self
                .app
                .get_webview_window(crate::call_pip::CALL_PIP_WINDOW_LABEL)
                .is_none()
            && self
                .app
                .try_state::<AppCoreState>()
                .is_some_and(|s| s.engine.settings().unload_webview_in_tray);

        if let Some(state) = self.app.try_state::<AppCoreState>() {
            state.notifications.on_window_hidden();
            state.engine.trim_caches_for_background();
        }

        if let Some(win) = self.app.get_webview_window("main") {
            if should_unload {
                self.webview_unloaded.store(true, Ordering::Release);
                if let Err(err) = win.destroy() {
                    self.webview_unloaded.store(false, Ordering::Release);
                    logger::log_tag(
                        "tray",
                        logger::LogLevel::Warn,
                        &format!("failed to unload main webview on tray hide, falling back to hide: {err}"),
                    );
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "best-effort tray window hide fallback"
                    )]
                    let _ = win.hide();
                } else {
                    if let Some(pending) = self
                        .app
                        .try_state::<crate::deep_link::PendingDeepLinkState>()
                    {
                        pending.mark_frontend_unloaded();
                    }
                    if let Some(pending) = self
                        .app
                        .try_state::<crate::screenshot::PendingScreenshotState>()
                    {
                        pending.mark_frontend_unloaded();
                    }
                }
            } else {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort tray window hide"
                )]
                let _ = win.hide();
            }
        }
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort tray menu label sync"
        )]
        let _ = self.toggle_item.set_text(LABEL_SHOW);
        crate::memory::request_trim();
    }

    /// Re-syncs the Show/Hide tray menu label after OS taskbar minimize/restore/focus events.
    pub fn sync_visibility_label(&self) {
        let Some(win) = self.app.get_webview_window("main") else {
            return;
        };
        let shown = win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false);
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort tray menu label sync"
        )]
        let _ = self
            .toggle_item
            .set_text(if shown { LABEL_HIDE } else { LABEL_SHOW });
    }

    pub fn seed_from_snapshot_once(&self, threads: &[Thread], settings: &AppSettings) {
        if self.seeded.swap(true, Ordering::AcqRel) {
            return;
        }
        let count = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.seed_from_snapshot(threads, settings)
        };
        self.publish_desired_state(Some(count), Some(settings.enable_notifications));
    }

    pub fn handle_core_event(&self, event: &CoreEvent) {
        let notifications_enabled = match event {
            CoreEvent::SettingsUpdated(settings) => Some(settings.enable_notifications),
            _ => None,
        };
        let unread_count = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.apply_event(event)
        };
        if unread_count.is_some() || notifications_enabled.is_some() {
            self.publish_desired_state(unread_count, notifications_enabled);
        }
    }

    fn publish_desired_state(
        &self,
        unread_count: Option<u32>,
        notifications_enabled: Option<bool>,
    ) {
        self.state_tx.send_if_modified(|state| {
            let mut changed = false;
            if let Some(count) = unread_count {
                if state.unread_count != count {
                    state.unread_count = count;
                    changed = true;
                }
            }
            if let Some(enabled) = notifications_enabled {
                if state.notifications_enabled != enabled {
                    state.notifications_enabled = enabled;
                    changed = true;
                }
            }
            changed
        });
    }

    fn apply_tray_visuals(&self, count: u32) {
        let icon = self.compositor.tray_icon_for_count(count);
        let tauri_img = Image::new_owned(icon.rgba, icon.width, icon.height);
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort tray icon/title/tooltip update"
        )]
        {
            let _ = self.tray.set_icon(Some(tauri_img));
            #[cfg(target_os = "linux")]
            {
                let _ = self
                    .tray
                    .set_title(Some(format_tray_title(self.profile.as_deref())));
                let _ = self.tray.set_tooltip(format_tray_unread_summary(count));
            }
            #[cfg(not(target_os = "linux"))]
            let _ = self
                .tray
                .set_tooltip(Some(format_tray_tooltip(self.profile.as_deref(), count)));
        }
    }
}

fn toggle_window_visibility(app: &AppHandle, toggle_item: &MenuItem<Wry>) {
    if let Some(state) = app.try_state::<AppCoreState>() {
        if let Some(tray) = &state.tray {
            let currently_shown = app.get_webview_window("main").is_some_and(|w| {
                w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
            });
            if currently_shown {
                tray.hide_main_window();
            } else {
                tray.show_main_window();
            }
            return;
        }
    }
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let is_visible = win.is_visible().unwrap_or(false);
    let is_minimized = win.is_minimized().unwrap_or(false);
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort tray window toggle and menu label sync"
    )]
    if is_visible && !is_minimized {
        let _ = win.hide();
        let _ = toggle_item.set_text(LABEL_SHOW);
    } else {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = toggle_item.set_text(LABEL_HIDE);
    }
}

fn quit_application(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(state) = handle.try_state::<AppCoreState>() {
            let engine = Arc::clone(&state.engine);
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort call teardown before process exit"
            )]
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(1),
                engine.dispatch_command(alolite_core::core::ipc::CoreCommand::EndCall),
            )
            .await;
        }
        let h_for_clear = handle.clone();
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort badge/log flush before process exit"
        )]
        let _ = tokio::task::spawn_blocking(move || {
            launcher_badge::clear_launcher_badge_sync(&h_for_clear);
            logger::flush_log_file();
        })
        .await;
        handle.exit(0);
    });
}

fn notifications_label(enabled: bool) -> &'static str {
    if enabled {
        LABEL_NOTIFICATIONS_ON
    } else {
        LABEL_NOTIFICATIONS_OFF
    }
}

fn sync_notifications_item(item: &CheckMenuItem<Wry>, enabled: bool) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort tray notifications check and label sync"
    )]
    {
        let _ = item.set_checked(enabled);
        let _ = item.set_text(notifications_label(enabled));
    }
}

fn toggle_notifications(app: &AppHandle, item: &CheckMenuItem<Wry>) {
    if let Some(state) = app.try_state::<AppCoreState>() {
        let next = !state.engine.settings().enable_notifications;
        let saved = state.engine.set_notifications_enabled(next);
        sync_notifications_item(item, saved.enable_notifications);
    }
}
