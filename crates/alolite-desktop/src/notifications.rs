//! Native OS notifications bridge (`org.freedesktop.Notifications` via `notify-rust` on Linux
//! D-Bus with `appname = "AloLite"`, `DesktopEntry` hint, escaped body markup, `image-path`
//! avatar hint, and async click handling; `tauri-plugin-notification` on Windows/macOS).

use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use alolite_core::core::desktop_notifications::{
    DesktopNotification, DesktopNotificationTracker, NotificationActionTarget, WindowFocusState,
};
use alolite_core::protocol::messaging::Thread;
use alolite_core::{logger, AppSettings, CoreEvent};
use tauri::{AppHandle, Emitter, Manager};
#[cfg(not(target_os = "linux"))]
use tauri_plugin_notification::NotificationExt;

use crate::deep_link::{self, DeepLinkAction, PendingDeepLinkState};

const MAX_TRACKED_TARGETS: usize = 256;
#[cfg(target_os = "linux")]
const SOUND_COOLDOWN_MS: u64 = 1_500;
#[cfg(target_os = "linux")]
const LINUX_DBUS_SHOW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
#[cfg(target_os = "linux")]
const LINUX_DBUS_CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Default)]
struct ActiveTargets {
    by_id: HashMap<i32, NotificationActionTarget>,
    by_thread: HashMap<String, Vec<i32>>,
}

impl ActiveTargets {
    fn insert(&mut self, id: i32, target: NotificationActionTarget) {
        if self.by_id.len() >= MAX_TRACKED_TARGETS {
            if let Some(&oldest_id) = self.by_id.keys().min() {
                self.remove_id(oldest_id);
            }
        }
        self.by_thread
            .entry(target.thread_id.clone())
            .or_default()
            .push(id);
        self.by_id.insert(id, target);
    }

    fn contains_id(&self, id: i32) -> bool {
        self.by_id.contains_key(&id)
    }

    fn remove_id(&mut self, id: i32) -> Option<NotificationActionTarget> {
        let target = self.by_id.remove(&id)?;
        if let Some(ids) = self.by_thread.get_mut(&target.thread_id) {
            ids.retain(|&existing| existing != id);
            if ids.is_empty() {
                self.by_thread.remove(&target.thread_id);
            }
        }
        Some(target)
    }

    fn take_thread_ids(&mut self, thread_id: &str) -> Vec<i32> {
        let Some(ids) = self.by_thread.remove(thread_id) else {
            return Vec::new();
        };
        for &id in &ids {
            self.by_id.remove(&id);
        }
        ids
    }

    fn clear(&mut self) {
        self.by_id.clear();
        self.by_thread.clear();
    }
}

fn open_notification_target(app: &AppHandle, target: Option<NotificationActionTarget>) {
    deep_link::focus_main_window(app);

    if let Some(target) = target {
        if !target.thread_id.is_empty() {
            let action = DeepLinkAction::OpenThread {
                thread_id: target.thread_id,
                is_group: target.is_group,
            };
            if let Some(state) = app.try_state::<PendingDeepLinkState>() {
                state.record_or_emit(app, action);
            } else if let Err(emit_err) = app.emit("deep-link", action) {
                logger::log_error(
                    "notifications",
                    &format!("emit deep-link on notification click: {emit_err}"),
                );
            }
        }
    }
}

pub struct NotificationController {
    app: AppHandle,
    // In-memory notification policy state; acquired independently and never held across OS IPC.
    tracker: Mutex<DesktopNotificationTracker>,
    // In-memory notification ID -> thread target map; acquired independently of `tracker` and never held across OS IPC.
    targets: Arc<Mutex<ActiveTargets>>,
    #[cfg(target_os = "linux")]
    linux_handles: Arc<Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>>,
    next_id: AtomicI32,
}

impl NotificationController {
    pub fn new(app: &AppHandle) -> Arc<Self> {
        let targets = Arc::new(Mutex::new(ActiveTargets::default()));

        #[cfg(not(target_os = "linux"))]
        {
            let targets_for_action = Arc::clone(&targets);
            let app_for_action = app.clone();

            if let Err(err) = app.notification().on_action(move |performed| {
                let target = performed.notification().and_then(|notif| {
                    let from_map = targets_for_action
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove_id(notif.id());
                    from_map.or_else(|| target_from_extra(notif.extra()))
                });

                open_notification_target(&app_for_action, target);
            }) {
                logger::log_tag(
                    "notifications",
                    logger::LogLevel::Warn,
                    &format!("failed to register notification click handler: {err}"),
                );
            }
        }

        Arc::new(Self {
            app: app.clone(),
            tracker: Mutex::new(DesktopNotificationTracker::new()),
            targets,
            #[cfg(target_os = "linux")]
            linux_handles: Arc::new(Mutex::new(HashMap::new())),
            next_id: AtomicI32::new(1),
        })
    }

    pub fn apply_initial_settings(&self, settings: &AppSettings) {
        let mut guard = self
            .tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.apply_settings(settings);
    }

    pub fn seed_from_snapshot(&self, threads: &[Thread], settings: &AppSettings) {
        let mut guard = self
            .tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.seed_from_snapshot(threads, settings);
    }

    pub fn set_active_thread(&self, thread_id: Option<String>) {
        {
            let mut tracker = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            tracker.set_active_thread(thread_id.clone());
        }

        let dismissed_ids = thread_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(|id| {
                self.targets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take_thread_ids(id)
            })
            .unwrap_or_default();

        if !dismissed_ids.is_empty() {
            #[cfg(target_os = "linux")]
            {
                let handles_to_close: Vec<_> = {
                    let mut guard = self
                        .linux_handles
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    dismissed_ids
                        .iter()
                        .filter_map(|id| guard.remove(id))
                        .collect()
                };
                if !handles_to_close.is_empty() {
                    tauri::async_runtime::spawn(async move {
                        for handle in handles_to_close {
                            #[allow(
                                clippy::let_underscore_must_use,
                                reason = "best-effort Linux D-Bus CloseNotification timeout"
                            )]
                            let _ = tokio::time::timeout(
                                LINUX_DBUS_CLOSE_TIMEOUT,
                                handle.close_async(),
                            )
                            .await;
                        }
                    });
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let app = self.app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(err) = app.notification().remove_active(dismissed_ids) {
                        logger::log_tag(
                            "notifications",
                            logger::LogLevel::Debug,
                            &format!("remove_active on thread open: {err}"),
                        );
                    }
                });
            }
        }
    }

    pub fn handle_core_event(&self, event: &CoreEvent) {
        if matches!(
            event,
            CoreEvent::LoggedOut
                | CoreEvent::AccountSwitched { .. }
                | CoreEvent::LocalDataWiped
                | CoreEvent::SessionExpired(_)
        ) {
            self.targets
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
            #[cfg(target_os = "linux")]
            {
                let handles_to_close: Vec<_> = {
                    let mut guard = self
                        .linux_handles
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.drain().map(|(_, handle)| handle).collect()
                };
                if !handles_to_close.is_empty() {
                    tauri::async_runtime::spawn(async move {
                        for handle in handles_to_close {
                            #[allow(
                                clippy::let_underscore_must_use,
                                reason = "best-effort Linux D-Bus CloseNotification timeout"
                            )]
                            let _ = tokio::time::timeout(
                                LINUX_DBUS_CLOSE_TIMEOUT,
                                handle.close_async(),
                            )
                            .await;
                        }
                    });
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let app = self.app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(err) = app.notification().remove_all_active() {
                        logger::log_tag(
                            "notifications",
                            logger::LogLevel::Debug,
                            &format!("remove_all_active on session reset: {err}"),
                        );
                    }
                });
            }
        }

        let focus = self.current_window_focus();
        let to_send = {
            let mut guard = self
                .tracker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.handle_event(event, focus)
        };

        for note in to_send {
            self.dispatch_os_notification(note);
        }
    }

    fn current_window_focus(&self) -> WindowFocusState {
        let Some(win) = self.app.get_webview_window("main") else {
            return WindowFocusState::default();
        };
        WindowFocusState {
            visible: win.is_visible().unwrap_or(false),
            minimized: win.is_minimized().unwrap_or(false),
            focused: win.is_focused().unwrap_or(false),
        }
    }

    fn allocate_notification_id(&self) -> i32 {
        let next = self.next_id.fetch_add(1, Ordering::Relaxed);
        if next <= 0 {
            self.next_id.store(2, Ordering::Relaxed);
            1
        } else {
            next
        }
    }

    fn dispatch_os_notification(&self, note: DesktopNotification) {
        let id = self.allocate_notification_id();
        self.targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, note.target.clone());

        let show_avatar = note.show_avatar;
        let app = self.app.clone();
        let targets = Arc::clone(&self.targets);
        #[cfg(target_os = "linux")]
        let linux_handles = Arc::clone(&self.linux_handles);

        tauri::async_runtime::spawn(async move {
            let icon_cache_dir = app
                .path()
                .app_cache_dir()
                .unwrap_or_else(|_err| std::env::temp_dir());
            let rendered_media_cache_dir = app
                .try_state::<crate::commands::AppCoreState>()
                .map(|s| s.engine.paths().rendered_media_cache_dir());

            #[cfg(target_os = "linux")]
            {
                let app_icon_dir = icon_cache_dir.clone();
                let app_icon = tauri::async_runtime::spawn_blocking(move || {
                    cached_linux_app_icon_path(&app_icon_dir)
                })
                .await
                .ok()
                .flatten();

                let avatar_path =
                    alolite_core::core::desktop_notifications::prepare_notification_avatar_file(
                        &icon_cache_dir,
                        rendered_media_cache_dir.as_deref(),
                        &note.target.thread_id,
                        note.avatar_url.as_deref(),
                        show_avatar,
                    )
                    .await;

                // Abort if the thread was opened or session reset while avatar download was in flight.
                let still_active = targets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains_id(id);
                if !still_active {
                    return;
                }

                let escaped_body =
                    alolite_core::core::desktop_notifications::escape_freedesktop_notification_markup(
                        &note.body,
                    );
                let mut notif = notify_rust::Notification::new();
                notif
                    .appname("AloLite")
                    .summary(&note.title)
                    .body(&escaped_body)
                    .action("default", "Mở")
                    .hint(notify_rust::Hint::DesktopEntry(linux_desktop_entry_name()));
                if let Some(path) = app_icon.as_deref() {
                    let uri = path_to_file_uri(path);
                    notif.icon(&uri);
                }
                if let Some(path) = avatar_path.as_deref() {
                    notif.hint(notify_rust::Hint::ImagePath(path_to_file_uri(path)));
                }

                let show_res =
                    tokio::time::timeout(LINUX_DBUS_SHOW_TIMEOUT, notif.show_async()).await;
                match show_res {
                    Ok(Ok(handle)) => {
                        let still_active_after_show = targets
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .contains_id(id);
                        if !still_active_after_show {
                            #[allow(
                                clippy::let_underscore_must_use,
                                reason = "best-effort close of notification dismissed mid-flight"
                            )]
                            let _ = tokio::time::timeout(
                                LINUX_DBUS_CLOSE_TIMEOUT,
                                handle.close_async(),
                            )
                            .await;
                            return;
                        }

                        let handle = Arc::new(handle);
                        {
                            let mut guard = linux_handles
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if guard.len() >= MAX_TRACKED_TARGETS {
                                if let Some(&oldest_id) = guard.keys().min() {
                                    guard.remove(&oldest_id);
                                }
                            }
                            guard.insert(id, Arc::clone(&handle));
                        }

                        let app_for_click = app.clone();
                        let targets_for_click = Arc::clone(&targets);
                        let handles_for_click = Arc::clone(&linux_handles);
                        tauri::async_runtime::spawn(async move {
                            let mut clicked = false;
                            handle
                                .wait_for_action_async(|response| {
                                    if matches!(
                                        response,
                                        notify_rust::NotificationResponse::Default
                                            | notify_rust::NotificationResponse::Action(_)
                                    ) {
                                        clicked = true;
                                    }
                                })
                                .await;
                            handles_for_click
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .remove(&id);
                            let target = targets_for_click
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .remove_id(id);
                            if clicked {
                                open_notification_target(&app_for_click, target);
                            }
                        });

                        if note.play_sound {
                            let app_for_sound = app.clone();
                            tauri::async_runtime::spawn_blocking(move || {
                                play_linux_notification_sound(&app_for_sound);
                            });
                        }
                    }
                    Ok(Err(err)) => {
                        targets
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .remove_id(id);
                        logger::log_tag(
                            "notifications",
                            logger::LogLevel::Warn,
                            &format!("failed to show OS notification: {err}"),
                        );
                    }
                    Err(_elapsed) => {
                        targets
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .remove_id(id);
                        logger::log_tag(
                            "notifications",
                            logger::LogLevel::Warn,
                            "timed out waiting for Linux D-Bus notification daemon",
                        );
                    }
                }
            }

            #[cfg(not(target_os = "linux"))]
            {
                let icon_path =
                    alolite_core::core::desktop_notifications::prepare_notification_icon_file(
                        &icon_cache_dir,
                        rendered_media_cache_dir.as_deref(),
                        &note.target.thread_id,
                        note.avatar_url.as_deref(),
                        show_avatar,
                    )
                    .await;

                // Abort if the thread was opened or session reset while avatar download was in flight.
                let still_active = targets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains_id(id);
                if !still_active {
                    return;
                }

                let app_for_show = app.clone();
                let show_res = tauri::async_runtime::spawn_blocking(move || {
                    let builder = app_for_show
                        .notification()
                        .builder()
                        .id(id)
                        .title(&note.title)
                        .body(&note.body)
                        .extra("thread_id", &note.target.thread_id)
                        .extra("is_group", note.target.is_group);

                    let builder = if let Some(path) = icon_path.as_deref() {
                        builder.icon(path.to_string_lossy().as_ref())
                    } else {
                        builder
                    };

                    #[cfg(windows)]
                    let builder = if note.play_sound {
                        builder.sound("Default")
                    } else {
                        builder
                    };

                    builder.show()
                })
                .await;

                match show_res {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => {
                        targets
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .remove_id(id);
                        logger::log_tag(
                            "notifications",
                            logger::LogLevel::Warn,
                            &format!("failed to show OS notification: {err}"),
                        );
                    }
                    Err(err) => {
                        targets
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .remove_id(id);
                        logger::log_tag(
                            "notifications",
                            logger::LogLevel::Warn,
                            &format!("notification show task panicked: {err}"),
                        );
                    }
                }
            }
        });
    }
}

#[cfg(target_os = "linux")]
fn linux_desktop_entry_name() -> String {
    if let Ok(flatpak_id) = std::env::var("FLATPAK_ID") {
        let trimmed = flatpak_id.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "alolite".to_string()
}

#[cfg(target_os = "linux")]
fn path_to_file_uri(path: &std::path::Path) -> String {
    url::Url::from_file_path(path)
        .map(String::from)
        .unwrap_or_else(|()| path.to_string_lossy().into_owned())
}

#[cfg(target_os = "linux")]
fn cached_linux_app_icon_path(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static APP_ICON_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    APP_ICON_PATH
        .get_or_init(|| {
            match alolite_core::core::desktop_notifications::ensure_notification_app_icon_file(dir)
            {
                Ok(path) => Some(path),
                Err(err) => {
                    logger::log_tag(
                        "notifications",
                        logger::LogLevel::Debug,
                        &format!("prepare notification app icon failed: {err}"),
                    );
                    None
                }
            }
        })
        .clone()
}

#[cfg(target_os = "linux")]
fn play_linux_notification_sound(app: &AppHandle) {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::sync::atomic::AtomicU64;
    use std::sync::OnceLock;

    static LAST_PLAYED_MS: AtomicU64 = AtomicU64::new(0);
    static CHIME_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

    let now_ms = alolite_core::clock::now_ms();
    let prev = LAST_PLAYED_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) < SOUND_COOLDOWN_MS {
        return;
    }
    if LAST_PLAYED_MS
        .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }

    let wav_path = CHIME_PATH.get_or_init(|| {
        let dir = app
            .path()
            .app_cache_dir()
            .unwrap_or_else(|_| std::env::temp_dir());
        match alolite_core::core::desktop_notifications::ensure_notification_chime_wav_file(&dir) {
            Ok(path) => Some(path),
            Err(err) => {
                logger::log_tag(
                    "notifications",
                    logger::LogLevel::Debug,
                    &format!("prepare notification chime wav failed: {err}"),
                );
                None
            }
        }
    });

    if let Some(path) = wav_path.as_deref() {
        let players: [(&str, &[&str]); 3] = [("pw-play", &[]), ("paplay", &[]), ("aplay", &["-q"])];
        for (bin, args) in players {
            if let Ok(status) = Command::new(bin)
                .args(args)
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                if status.success() {
                    return;
                }
            }
        }
    }

    if let Err(err) = Command::new("canberra-gtk-play")
        .args(["-i", "message-new-instant"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        logger::log_tag(
            "notifications",
            logger::LogLevel::Debug,
            &format!("fallback notification sound unavailable: {err}"),
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn target_from_extra(
    extra: &HashMap<String, serde_json::Value>,
) -> Option<NotificationActionTarget> {
    let thread_id = extra
        .get("thread_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let is_group = extra
        .get("is_group")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Some(NotificationActionTarget {
        thread_id,
        is_group,
    })
}
