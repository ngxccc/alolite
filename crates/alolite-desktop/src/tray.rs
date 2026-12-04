//! System tray icon, context menu (Show/Hide, Quit), window visibility toggling,
//! and real-time unread badge synchronization.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use alolite_core::core::desktop_tray::{
    format_tray_tooltip, BadgeIconCompositor, UnreadBadgeTracker,
};
use alolite_core::protocol::messaging::Thread;
use alolite_core::{AppSettings, CoreEvent};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::launcher_badge;
use crate::tray_host::TrayHostMonitor;

const TRAY_ID: &str = "alolite-tray";
const MENU_TOGGLE_ID: &str = "tray-toggle-visibility";
const MENU_QUIT_ID: &str = "tray-quit";
const TRAY_ICON_SIZE: u32 = 64;
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/app_icon.png");

const LABEL_SHOW: &str = "Mở AloLite";
const LABEL_HIDE: &str = "Ẩn AloLite";
const LABEL_QUIT: &str = "Thoát AloLite";

pub struct TrayController {
    app: AppHandle,
    profile: Option<String>,
    compositor: BadgeIconCompositor,
    host_monitor: Arc<TrayHostMonitor>,
    tracker: Mutex<UnreadBadgeTracker>,
    last_count: AtomicU32,
    toggle_item: MenuItem<Wry>,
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
        let separator = PredefinedMenuItem::separator(app)?;
        let quit_item = MenuItem::with_id(app, MENU_QUIT_ID, LABEL_QUIT, true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&toggle_item, &separator, &quit_item])?;

        let tooltip = format_tray_tooltip(profile.as_deref(), 0);
        let toggle_for_menu = toggle_item.clone();
        let toggle_for_click = toggle_item.clone();

        let tray = TrayIconBuilder::with_id(TRAY_ID)
            .icon(base_image)
            .tooltip(tooltip)
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(move |app_handle, event| match event.id().as_ref() {
                MENU_TOGGLE_ID => toggle_window_visibility(app_handle, &toggle_for_menu),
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
            })
            .build(app)?;

        Ok(Arc::new(Self {
            app: app.clone(),
            profile,
            compositor,
            host_monitor,
            tracker: Mutex::new(UnreadBadgeTracker::new()),
            last_count: AtomicU32::new(0),
            toggle_item,
            tray,
        }))
    }

    pub fn is_tray_available(&self) -> bool {
        self.host_monitor.is_available()
    }

    pub fn show_main_window(&self) {
        if let Some(win) = self.app.get_webview_window("main") {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
        let _ = self.toggle_item.set_text(LABEL_HIDE);
    }

    pub fn hide_main_window(&self) {
        if let Some(win) = self.app.get_webview_window("main") {
            let _ = win.hide();
        }
        let _ = self.toggle_item.set_text(LABEL_SHOW);
    }

    pub fn seed_from_snapshot(&self, threads: &[Thread], settings: &AppSettings) {
        let count = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.seed_from_snapshot(threads, settings)
        };
        self.apply_unread_count(count);
    }

    pub fn handle_core_event(&self, event: &CoreEvent) {
        let maybe_count = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.apply_event(event)
        };
        if let Some(count) = maybe_count {
            self.apply_unread_count(count);
        }
    }

    pub fn mark_thread_read(&self, thread_id: &str) {
        let count = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.mark_thread_read(thread_id)
        };
        self.apply_unread_count(count);
    }

    pub fn mark_thread_unread(&self, thread_id: &str, unread: bool) {
        let count = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.mark_thread_unread(thread_id, unread)
        };
        self.apply_unread_count(count);
    }

    pub fn clear_badges(&self) {
        self.apply_unread_count(0);
    }

    fn apply_unread_count(&self, count: u32) {
        let prev = self.last_count.swap(count, Ordering::Relaxed);
        if prev == count {
            return;
        }
        let icon = self.compositor.tray_icon_for_count(count);
        let tauri_img = Image::new_owned(icon.rgba, icon.width, icon.height);
        let _ = self.tray.set_icon(Some(tauri_img));
        let _ = self
            .tray
            .set_tooltip(Some(format_tray_tooltip(self.profile.as_deref(), count)));
        launcher_badge::update_launcher_badge(&self.app, count);
    }
}

fn toggle_window_visibility(app: &AppHandle, toggle_item: &MenuItem<Wry>) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let is_visible = win.is_visible().unwrap_or(false);
    let is_minimized = win.is_minimized().unwrap_or(false);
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

pub fn quit_application(app: &AppHandle) {
    launcher_badge::update_launcher_badge(app, 0);
    app.exit(0);
}
