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
use tauri_plugin_notification::{Action, ActionType, NotificationExt};
use tokio::sync::mpsc;

use crate::deep_link::{DeepLinkAction, PendingDeepLinkState};
use crate::state::notifications::{
    DesktopNotification, DesktopNotificationTracker, NotificationActionTarget, WindowFocusState,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::dispatch_linux_notification;
const MAX_TRACKED_TARGETS: usize = 256;
const ACTION_MARK_READ: &str = "mark_read";
const ACTION_MARK_READ_LABEL: &str = "Đánh dấu đã đọc";
#[cfg(not(target_os = "linux"))]
const MESSAGE_ACTION_TYPE_ID: &str = "alolite.message";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotificationActionRoute {
    OpenTarget,
    MarkRead,
    AcceptCall,
    DenyCall,
}

fn resolve_notification_action(action_id: Option<&str>) -> NotificationActionRoute {
    match action_id {
        Some("accept") => NotificationActionRoute::AcceptCall,
        Some("deny") => NotificationActionRoute::DenyCall,
        Some(ACTION_MARK_READ) => NotificationActionRoute::MarkRead,
        _ => NotificationActionRoute::OpenTarget,
    }
}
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

async fn mark_notification_target_read(app: &AppHandle, target: Option<NotificationActionTarget>) {
    let Some(target) = target else {
        return;
    };
    if target.thread_id.is_empty() {
        return;
    }
    if let Some(state) = app.try_state::<crate::commands::AppCoreState>() {
        state
            .engine
            .mark_thread_unread(&target.thread_id, target.is_group, false)
            .await;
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
            #[allow(
                clippy::let_underscore_must_use,
                reason = "best-effort pre-initialization of notify-rust SPEC_VERSION"
            )]
            let _ = std::thread::spawn(|| {
                let _ = *notify_rust::SPEC_VERSION;
            })
            .join();
            Arc::new(Mutex::new(HashMap::new()))
        };

        #[cfg(not(target_os = "linux"))]
        {
            let mark_read_action =
                Action::builder(ACTION_MARK_READ, ACTION_MARK_READ_LABEL).build();
            let message_action_type = ActionType::builder(MESSAGE_ACTION_TYPE_ID)
                .actions(vec![mark_read_action])
                .build();
            if let Err(err) = app
                .notification()
                .register_action_types(vec![message_action_type])
            {
                logger::log_tag(
                    "notifications",
                    logger::LogLevel::Warn,
                    &format!("failed to register notification action types: {err}"),
                );
            }

            let targets_for_action = Arc::clone(&targets);
            let app_for_action = app.clone();

            if let Err(err) = app.notification().on_action(move |performed| {
                let route = resolve_notification_action(Some(performed.action_id()));
                let target = performed.notification().and_then(|notif| {
                    let from_map = targets_for_action
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove_id(notif.id());
                    match route {
                        NotificationActionRoute::MarkRead => from_map,
                        _ => from_map.or_else(|| target_from_extra(notif.extra())),
                    }
                });

                match route {
                    NotificationActionRoute::MarkRead => {
                        let app_for_task = app_for_action.clone();
                        tauri::async_runtime::spawn(async move {
                            mark_notification_target_read(&app_for_task, target).await;
                        });
                    }
                    _ => {
                        open_notification_target(&app_for_action, target);
                    }
                }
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
        dispatch_linux_notification(
            app,
            targets,
            linux_handles,
            id,
            note,
            icon_cache_dir,
            rendered_media_cache_dir,
        )
        .await;

        #[cfg(not(target_os = "linux"))]
        dispatch_non_linux_notification(
            app,
            targets,
            id,
            note,
            icon_cache_dir,
            rendered_media_cache_dir,
        )
        .await;
    });
}

fn remove_active_target(
    targets: &Arc<Mutex<ActiveTargets>>,
    id: i32,
) -> Option<crate::state::notifications::NotificationActionTarget> {
    targets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove_id(id)
}

#[cfg(not(target_os = "linux"))]
async fn dispatch_non_linux_notification(
    app: AppHandle,
    targets: Arc<Mutex<ActiveTargets>>,
    id: i32,
    note: DesktopNotification,
    icon_cache_dir: std::path::PathBuf,
    rendered_media_cache_dir: Option<std::path::PathBuf>,
) {
    let icon_path = crate::state::notifications::prepare_notification_icon_file(
        &icon_cache_dir,
        rendered_media_cache_dir.as_deref(),
        &note.target.thread_id,
        note.avatar_url.as_deref(),
        note.show_avatar,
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

        let builder = if note.kind == crate::state::notifications::NotificationKind::Message {
            builder.action_type_id(MESSAGE_ACTION_TYPE_ID)
        } else {
            builder
        };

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
            remove_active_target(&targets, id);
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("failed to show OS notification (id={id}, thread_id={thread_id}): {err}"),
            );
        }
        Err(err) => {
            remove_active_target(&targets, id);
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("notification show task panicked (id={id}, thread_id={thread_id}): {err}"),
            );
        }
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

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn resolve_notification_action_routes_message_and_call_actions() {
        assert_eq!(
            resolve_notification_action(Some(ACTION_MARK_READ)),
            NotificationActionRoute::MarkRead
        );
        assert_eq!(
            resolve_notification_action(Some("accept")),
            NotificationActionRoute::AcceptCall
        );
        assert_eq!(
            resolve_notification_action(Some("deny")),
            NotificationActionRoute::DenyCall
        );
        assert_eq!(
            resolve_notification_action(Some("default")),
            NotificationActionRoute::OpenTarget
        );
        assert_eq!(
            resolve_notification_action(None),
            NotificationActionRoute::OpenTarget
        );
        assert_eq!(
            resolve_notification_action(Some("unknown_action")),
            NotificationActionRoute::OpenTarget
        );
    }

    #[test]
    fn active_targets_dismissal_and_logout_make_actions_noop() {
        let mut targets = ActiveTargets::default();
        let target = NotificationActionTarget {
            thread_id: "t_1".to_string(),
            is_group: false,
        };
        targets.insert(1, target.clone());
        targets.insert(2, target.clone());
        targets.insert(
            3,
            NotificationActionTarget {
                thread_id: "g_2".to_string(),
                is_group: true,
            },
        );

        let removed = targets.take_thread_ids("t_1");
        assert_eq!(removed, vec![1, 2]);
        assert_eq!(targets.remove_id(1), None);
        assert_eq!(targets.remove_id(2), None);
        assert!(targets.contains_id(3));

        targets.clear();
        assert_eq!(targets.remove_id(3), None);
    }
}
