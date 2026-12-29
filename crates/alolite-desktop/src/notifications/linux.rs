use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use alolite_common::logger;
use tauri::{AppHandle, Manager};

use super::{
    mark_notification_target_read, open_notification_target, remove_active_target,
    resolve_notification_action, ActiveTargets, NotificationActionRoute, ACTION_MARK_READ,
    ACTION_MARK_READ_LABEL, LINUX_DBUS_CLOSE_TIMEOUT, LINUX_DBUS_SHOW_TIMEOUT, MAX_TRACKED_TARGETS,
};
use crate::state::notifications::DesktopNotification;

const SOUND_COOLDOWN_MS: u64 = 1_500;

pub(super) async fn dispatch_linux_notification(
    app: AppHandle,
    targets: Arc<Mutex<ActiveTargets>>,
    linux_handles: Arc<Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>>,
    id: i32,
    note: DesktopNotification,
    icon_cache_dir: std::path::PathBuf,
    rendered_media_cache_dir: Option<std::path::PathBuf>,
) {
    let app_icon = cached_linux_app_icon_path(&icon_cache_dir).await;
    let avatar_path = crate::state::notifications::prepare_notification_avatar_file(
        &icon_cache_dir,
        rendered_media_cache_dir.as_deref(),
        &note.target.thread_id,
        note.avatar_url.as_deref(),
        note.show_avatar,
    )
    .await;

    let escaped_body =
        crate::state::notifications::escape_freedesktop_notification_markup(&note.body);
    let desktop_entry = linux_desktop_entry_name();
    ensure_linux_themed_app_icon_once(&desktop_entry).await;

    let is_incoming_call = note.kind == crate::state::notifications::NotificationKind::IncomingCall;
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
    } else {
        notif.action(ACTION_MARK_READ, ACTION_MARK_READ_LABEL);
    }
    if let Some(path) = avatar_path.as_deref().or(app_icon.as_deref()) {
        notif.hint(notify_rust::Hint::ImagePath(path_to_file_uri(path)));
        if let Some(img) = load_dbus_image_data_async(path).await {
            notif.hint(notify_rust::Hint::ImageData(img));
        }
    }

    let (show_tx, show_rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "receiver may have timed out before notify-rust show returned"
        )]
        let _ = show_tx.send(notif.show());
    });
    match tokio::time::timeout(LINUX_DBUS_SHOW_TIMEOUT, show_rx).await {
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
                let _ = tokio::time::timeout(LINUX_DBUS_CLOSE_TIMEOUT, handle.close_async()).await;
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

            spawn_linux_notification_action_listener(
                app.clone(),
                Arc::clone(&targets),
                Arc::clone(&linux_handles),
                id,
                handle,
            );

            if note.play_sound {
                tauri::async_runtime::spawn(async move {
                    play_linux_notification_sound(&app).await;
                });
            }
        }
        Ok(Ok(Err(err))) => {
            remove_active_target(&targets, id);
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("failed to show OS notification: {err}"),
            );
        }
        Ok(Err(join_err)) => {
            remove_active_target(&targets, id);
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                &format!("failed to join OS notification task: {join_err}"),
            );
        }
        Err(_elapsed) => {
            remove_active_target(&targets, id);
            logger::log_tag(
                "notifications",
                logger::LogLevel::Warn,
                "timed out waiting for Linux D-Bus notification daemon",
            );
        }
    }
}

fn spawn_linux_notification_action_listener(
    app: AppHandle,
    targets: Arc<Mutex<ActiveTargets>>,
    linux_handles: Arc<Mutex<HashMap<i32, Arc<notify_rust::NotificationHandle>>>>,
    id: i32,
    handle: Arc<notify_rust::NotificationHandle>,
) {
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
        linux_handles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        let target = remove_active_target(&targets, id);
        if clicked {
            match resolve_notification_action(action_id.as_deref()) {
                NotificationActionRoute::AcceptCall => {
                    open_notification_target(&app, target);
                    if let Some(state) = app.try_state::<crate::commands::AppCoreState>() {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "best-effort call answer from OS notification action"
                        )]
                        let _ = state.engine.answer_call(true).await;
                    }
                }
                NotificationActionRoute::DenyCall => {
                    if let Some(state) = app.try_state::<crate::commands::AppCoreState>() {
                        #[allow(
                            clippy::let_underscore_must_use,
                            reason = "best-effort call reject from OS notification action"
                        )]
                        let _ = state.engine.end_call().await;
                    }
                }
                NotificationActionRoute::MarkRead => {
                    mark_notification_target_read(&app, target).await;
                }
                NotificationActionRoute::OpenTarget => {
                    open_notification_target(&app, target);
                }
            }
        }
    });
}

fn linux_desktop_entry_name() -> String {
    if let Ok(flatpak_id) = std::env::var("FLATPAK_ID") {
        let trimmed = flatpak_id.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "alolite".to_string()
}

fn path_to_file_uri(path: &std::path::Path) -> String {
    url::Url::from_file_path(path)
        .map(String::from)
        .unwrap_or_else(|()| path.to_string_lossy().into_owned())
}

fn linux_xdg_data_home() -> Option<std::path::PathBuf> {
    let xdg = std::env::var("XDG_DATA_HOME").ok();
    let home = std::env::var_os("HOME");
    crate::state::notifications::resolve_linux_xdg_data_home(xdg.as_deref(), home.as_deref())
}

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
