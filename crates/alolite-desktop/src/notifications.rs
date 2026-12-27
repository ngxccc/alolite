//! Native OS notifications bridge (`org.freedesktop.Notifications` via `notify-rust` on Linux
//! D-Bus with `appname = "AloLite"`, `DesktopEntry` hint, escaped body markup, `image-path`
//! avatar hint, and async click handling; `tauri-plugin-notification` on Windows/macOS).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use alolite_common::logger;
use alolite_core::{AppSettings, CoreEvent};
use alolite_protocol::messaging::Thread;
use tauri::{AppHandle, Emitter, Manager};
#[cfg(not(target_os = "linux"))]
use tauri_plugin_notification::NotificationExt;
use tokio::sync::mpsc;

use crate::deep_link::{DeepLinkAction, PendingDeepLinkState};
use crate::state::notifications::{
    DesktopNotification, DesktopNotificationTracker, NotificationActionTarget, WindowFocusState,
};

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
    crate::window_shell::focus_main_window(app);

    if let Some(target) = target {
        if !target.thread_id.is_empty() {
            let action = DeepLinkAction::OpenThread {
                thread_id: target.thread_id,
                is_group: target.is_group,
            };
            if let Some(state) = app.try_state::<PendingDeepLinkState>() {
                state.record_or_emit(app, "deep-link", "deep-link", action);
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
    tracker: Arc<Mutex<DesktopNotificationTracker>>,
    // In-memory notification ID -> thread target map; acquired independently of `tracker` and never held across OS IPC.
    targets: Arc<Mutex<ActiveTargets>>,
    #[cfg(target_os = "linux")]
    linux_handles: Arc<Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>>,
    event_tx: mpsc::UnboundedSender<CoreEvent>,
    seeded: AtomicBool,
}

impl NotificationController {
    pub fn new(app: &AppHandle) -> Arc<Self> {
        let tracker = Arc::new(Mutex::new(DesktopNotificationTracker::new()));
        let targets = Arc::new(Mutex::new(ActiveTargets::default()));
        #[cfg(target_os = "linux")]
        let linux_handles: Arc<Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>> = {
            // Initialize notify-rust's SPEC_VERSION lazy_static off any Tokio/zbus runtime
            // so notif.show() never calls get_server_information() re-entrantly inside block_on.
            let _ = std::thread::spawn(|| {
                let _ = *notify_rust::SPEC_VERSION;
            })
            .join();
            Arc::new(Mutex::new(HashMap::new()))
        };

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

        // Single FIFO worker preserves strict arrival ordering across all stateful `CoreEvent`s
        // (preventing logout/account-switch/call-end from overtaking queued `WsMessagesReceived`
        // or `IncomingRinging`) while offloading OS window focus queries off `CoreEngine` threads.
        let (event_tx, mut event_rx) = mpsc::unbounded_channel::<CoreEvent>();
        let app_for_worker = app.clone();
        let tracker_for_worker = Arc::clone(&tracker);
        let targets_for_worker = Arc::clone(&targets);
        #[cfg(target_os = "linux")]
        let linux_handles_for_worker = Arc::clone(&linux_handles);
        tauri::async_runtime::spawn(async move {
            let mut next_id: i32 = 1;
            while let Some(event) = event_rx.recv().await {
                if matches!(
                    event,
                    CoreEvent::LoggedOut
                        | CoreEvent::AccountSwitched { .. }
                        | CoreEvent::LocalDataWiped
                        | CoreEvent::SessionExpired(_)
                ) {
                    clear_all_notifications_with(
                        &app_for_worker,
                        &targets_for_worker,
                        #[cfg(target_os = "linux")]
                        &linux_handles_for_worker,
                    );
                } else if let CoreEvent::ThreadReadStateChanged {
                    ref thread_id,
                    marked_unread: false,
                    ..
                } = event
                {
                    dismiss_thread_notifications_with(
                        &app_for_worker,
                        &targets_for_worker,
                        #[cfg(target_os = "linux")]
                        &linux_handles_for_worker,
                        thread_id,
                    );
                }

                let focus = if event.needs_window_focus() {
                    let app_for_focus = app_for_worker.clone();
                    tokio::task::spawn_blocking(move || query_window_focus(&app_for_focus))
                        .await
                        .unwrap_or_default()
                } else {
                    WindowFocusState::default()
                };

                let to_send = {
                    let mut guard = tracker_for_worker
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.handle_event(&event, focus)
                };
                for note in to_send {
                    let id = allocate_notification_id(&mut next_id);
                    dispatch_os_notification(
                        &app_for_worker,
                        &targets_for_worker,
                        #[cfg(target_os = "linux")]
                        &linux_handles_for_worker,
                        id,
                        note,
                    );
                }
            }
        });

        Arc::new(Self {
            app: app.clone(),
            tracker,
            targets,
            #[cfg(target_os = "linux")]
            linux_handles,
            event_tx,
            seeded: AtomicBool::new(false),
        })
    }

    pub fn apply_initial_settings(&self, settings: &AppSettings) {
        let mut guard = self
            .tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.apply_settings(settings);
    }

    pub fn seed_from_snapshot_once(&self, threads: &[Thread], settings: &AppSettings) {
        if self.seeded.swap(true, Ordering::AcqRel) {
            return;
        }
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

        if let Some(id) = thread_id.as_deref() {
            self.dismiss_thread_notifications(id);
        }
    }

    pub fn is_window_hidden(&self) -> bool {
        self.tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_window_hidden()
    }

    pub fn on_window_hidden(&self) {
        let mut tracker = self
            .tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tracker.on_window_hidden();
    }

    pub fn on_window_shown(&self) {
        let mut tracker = self
            .tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tracker.on_window_shown();
    }

    pub fn handle_core_event(&self, event: &CoreEvent) {
        // Skip irrelevant CoreEvents before cloning into the notification worker queue.
        if !DesktopNotificationTracker::is_relevant_event(event) {
            return;
        }

        if let Err(err) = self.event_tx.send(event.clone()) {
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("notification worker channel closed: {err}"),
            );
        }
    }

    fn dismiss_thread_notifications(&self, thread_id: &str) {
        dismiss_thread_notifications_with(
            &self.app,
            &self.targets,
            #[cfg(target_os = "linux")]
            &self.linux_handles,
            thread_id,
        );
    }
}

fn query_window_focus(app: &AppHandle) -> WindowFocusState {
    let Some(win) = app.get_webview_window("main") else {
        return WindowFocusState::default();
    };
    WindowFocusState {
        visible: win.is_visible().unwrap_or(false),
        minimized: win.is_minimized().unwrap_or(false),
        focused: win.is_focused().unwrap_or(false),
    }
}

fn clear_all_notifications_with(
    #[cfg_attr(
        target_os = "linux",
        allow(unused_variables, reason = "used on non-Linux targets")
    )]
    app: &AppHandle,
    targets: &Arc<Mutex<ActiveTargets>>,
    #[cfg(target_os = "linux")] linux_handles: &Arc<
        Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>,
    >,
) {
    targets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    #[cfg(target_os = "linux")]
    {
        let handles_to_close: Vec<_> = {
            let mut guard = linux_handles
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
                    let _ =
                        tokio::time::timeout(LINUX_DBUS_CLOSE_TIMEOUT, handle.close_async()).await;
                }
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let app = app.clone();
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

fn dismiss_thread_notifications_with(
    #[cfg_attr(
        target_os = "linux",
        allow(unused_variables, reason = "used on non-Linux targets")
    )]
    app: &AppHandle,
    targets: &Arc<Mutex<ActiveTargets>>,
    #[cfg(target_os = "linux")] linux_handles: &Arc<
        Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>,
    >,
    thread_id: &str,
) {
    let trimmed = thread_id.trim();
    if trimmed.is_empty() {
        return;
    }
    let dismissed_ids = targets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take_thread_ids(trimmed);

    if !dismissed_ids.is_empty() {
        #[cfg(target_os = "linux")]
        {
            let handles_to_close: Vec<_> = {
                let mut guard = linux_handles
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
                        let _ =
                            tokio::time::timeout(LINUX_DBUS_CLOSE_TIMEOUT, handle.close_async())
                                .await;
                    }
                });
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(err) = app.notification().remove_active(dismissed_ids) {
                    logger::log_tag(
                        "notifications",
                        logger::LogLevel::Debug,
                        &format!("remove_active on thread read: {err}"),
                    );
                }
            });
        }
    }
}

fn allocate_notification_id(next_id: &mut i32) -> i32 {
    let id = *next_id;
    *next_id = id.checked_add(1).filter(|&v| v > 0).unwrap_or(1);
    id
}

fn dispatch_os_notification(
    app: &AppHandle,
    targets: &Arc<Mutex<ActiveTargets>>,
    #[cfg(target_os = "linux")] linux_handles: &Arc<
        Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>,
    >,
    id: i32,
    note: DesktopNotification,
) {
    targets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(id, note.target.clone());

    let show_avatar = note.show_avatar;
    let app = app.clone();
    let targets = Arc::clone(targets);
    #[cfg(target_os = "linux")]
    let linux_handles = Arc::clone(linux_handles);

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
            let app_icon = cached_linux_app_icon_path(&icon_cache_dir).await;

            let avatar_path = crate::state::notifications::prepare_notification_avatar_file(
                &icon_cache_dir,
                rendered_media_cache_dir.as_deref(),
                &note.target.thread_id,
                note.avatar_url.as_deref(),
                show_avatar,
            )
            .await;

            let escaped_body =
                crate::state::notifications::escape_freedesktop_notification_markup(&note.body);
            let desktop_entry = linux_desktop_entry_name();
            ensure_linux_themed_app_icon_once(&desktop_entry).await;

            let is_incoming_call =
                note.kind == crate::state::notifications::NotificationKind::IncomingCall;
            let mut notif = notify_rust::Notification::new();
            notif
                .appname("AloLite")
                .summary(&note.title)
                .body(&escaped_body)
                .icon(&desktop_entry)
                .action("default", "Mở")
                .hint(notify_rust::Hint::DesktopEntry(desktop_entry));
            if is_incoming_call {
                notif.action("accept", "Nghe máy").action("deny", "Từ chối");
            }
            if let Some(path) = avatar_path.as_deref().or(app_icon.as_deref()) {
                notif.hint(notify_rust::Hint::ImagePath(path_to_file_uri(path)));
                if let Some(img) = load_dbus_image_data_async(path).await {
                    notif.hint(notify_rust::Hint::ImageData(img));
                }
            }

            let (show_tx, show_rx) = tokio::sync::oneshot::channel();
            std::thread::spawn(move || {
                let _ = show_tx.send(notif.show());
            });
            let show_res = tokio::time::timeout(LINUX_DBUS_SHOW_TIMEOUT, show_rx).await;
            match show_res {
                Ok(Ok(Ok(handle))) => {
                    let still_active_after_show = targets
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .contains_id(id);
                    if !still_active_after_show {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "best-effort close of notification dismissed mid-flight"
                        )]
                        let _ =
                            tokio::time::timeout(LINUX_DBUS_CLOSE_TIMEOUT, handle.close_async())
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
                                if let Some(old) = guard.remove(&oldest_id) {
                                    tokio::task::spawn_blocking(move || drop(old));
                                }
                            }
                        }
                        guard.insert(id, Arc::clone(&handle));
                    }

                    let app_for_click = app.clone();
                    let targets_for_click = Arc::clone(&targets);
                    let handles_for_click = Arc::clone(&linux_handles);
                    tauri::async_runtime::spawn(async move {
                        let mut clicked = false;
                        let mut action_id: Option<String> = None;
                        handle
                            .wait_for_action_async(|response| match response {
                                notify_rust::NotificationResponse::Default => {
                                    clicked = true;
                                }
                                notify_rust::NotificationResponse::Action(action) => {
                                    clicked = true;
                                    action_id = Some(action.to_string());
                                }
                                _ => {}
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
                            match action_id.as_deref() {
                                Some("accept") => {
                                    open_notification_target(&app_for_click, target);
                                    if let Some(state) =
                                        app_for_click.try_state::<crate::commands::AppCoreState>()
                                    {
                                        let _ = state.engine.answer_call(true).await;
                                    }
                                }
                                Some("deny") => {
                                    if let Some(state) =
                                        app_for_click.try_state::<crate::commands::AppCoreState>()
                                    {
                                        let _ = state.engine.end_call().await;
                                    }
                                }
                                _ => {
                                    open_notification_target(&app_for_click, target);
                                }
                            }
                        }
                    });

                    if note.play_sound {
                        let app_for_sound = app.clone();
                        tauri::async_runtime::spawn(async move {
                            play_linux_notification_sound(&app_for_sound).await;
                        });
                    }
                }
                Ok(Ok(Err(err))) => {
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
                Ok(Err(join_err)) => {
                    targets
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove_id(id);
                    logger::log_tag(
                        "notifications",
                        logger::LogLevel::Warn,
                        &format!("failed to join OS notification task: {join_err}"),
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
            let icon_path = crate::state::notifications::prepare_notification_icon_file(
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

            let thread_id = note.target.thread_id.clone();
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
                        &format!(
                            "failed to show OS notification (id={id}, thread_id={thread_id}): {err}"
                        ),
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
                        &format!(
                            "notification show task panicked (id={id}, thread_id={thread_id}): {err}"
                        ),
                    );
                }
            }
        }
    });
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
fn linux_xdg_data_home() -> Option<std::path::PathBuf> {
    let xdg = std::env::var("XDG_DATA_HOME").ok();
    let home = std::env::var_os("HOME");
    crate::state::notifications::resolve_linux_xdg_data_home(xdg.as_deref(), home.as_deref())
}

#[cfg(target_os = "linux")]
async fn ensure_linux_themed_app_icon_once(desktop_entry: &str) {
    use tokio::sync::OnceCell;

    static THEME_ICON_READY: OnceCell<()> = OnceCell::const_new();
    if let Err(err) = THEME_ICON_READY
        .get_or_try_init(|| async {
            let xdg_data_home = linux_xdg_data_home()
                .ok_or_else(|| "XDG_DATA_HOME and HOME are unset".to_string())?;
            for icon_name in crate::state::notifications::linux_hicolor_icon_names(desktop_entry) {
                crate::state::notifications::ensure_linux_hicolor_app_icon(
                    &xdg_data_home,
                    icon_name,
                )
                .await
                .map_err(|io_err| format!("install hicolor icon '{icon_name}' failed: {io_err}"))?;
            }
            Ok::<(), String>(())
        })
        .await
    {
        logger::log_tag(
            "notifications",
            logger::LogLevel::Warn,
            &format!("prepare linux hicolor app icon failed: {err}"),
        );
    }
}

#[cfg(target_os = "linux")]
async fn load_dbus_image_data_async(path: &std::path::Path) -> Option<notify_rust::Image> {
    let path = path.to_path_buf();
    match tokio::task::spawn_blocking(move || {
        crate::state::notifications::load_dbus_image_data_blocking(&path)
    })
    .await
    {
        Ok(Ok(img)) => Some(img),
        Ok(Err(err)) => {
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("load D-Bus notification image data failed: {err}"),
            );
            None
        }
        Err(err) => {
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("join D-Bus notification image decode task failed: {err}"),
            );
            None
        }
    }
}

#[cfg(target_os = "linux")]
async fn cached_linux_app_icon_path(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    use tokio::sync::OnceCell;

    static APP_ICON_PATH: OnceCell<Option<PathBuf>> = OnceCell::const_new();
    APP_ICON_PATH
        .get_or_init(|| async {
            match crate::state::notifications::ensure_notification_app_icon_file(dir).await {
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
        .await
        .clone()
}

#[cfg(target_os = "linux")]
async fn play_linux_notification_sound(app: &AppHandle) {
    use std::path::PathBuf;
    use std::process::Stdio;
    use std::sync::atomic::AtomicU64;
    use tokio::process::Command;
    use tokio::sync::OnceCell;

    static LAST_PLAYED_MS: AtomicU64 = AtomicU64::new(0);
    static CHIME_PATH: OnceCell<Option<PathBuf>> = OnceCell::const_new();

    let now_ms = alolite_common::clock::now_ms();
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

    let wav_path = CHIME_PATH
        .get_or_init(|| async {
            let dir = app
                .path()
                .app_cache_dir()
                .unwrap_or_else(|_| std::env::temp_dir());
            match crate::state::notifications::ensure_notification_chime_wav_file(&dir).await {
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
        })
        .await;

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
                .await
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
        .await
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
