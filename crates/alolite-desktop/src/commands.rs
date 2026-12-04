use std::path::PathBuf;
use std::sync::Arc;

use alolite_core::core::ipc::{CoreCommand, CoreErrorDto};
use alolite_core::services::account_manager::AccountProfile;
use alolite_core::{
    AppSettings, CoreBootstrapSnapshot, CoreEngine, CoreEvent, DevDiagnosticsSnapshot,
    ImportSummaryDto,
};
use tauri::State;

use crate::notifications::NotificationController;
use crate::tray::TrayController;

pub struct AppCoreState {
    pub engine: Arc<CoreEngine>,
    pub tray: Option<Arc<TrayController>>,
    pub notifications: Arc<NotificationController>,
}

#[tauri::command]
pub async fn dispatch_command(
    state: State<'_, AppCoreState>,
    cmd: CoreCommand,
) -> Result<(), CoreErrorDto> {
    let post_tray_update = match &cmd {
        CoreCommand::SendSeen {
            thread_id,
            last_msg_id,
            ..
        } => Some((thread_id.clone(), Some(last_msg_id.clone()), None)),
        CoreCommand::MarkThreadUnread {
            thread_id, unread, ..
        } => Some((thread_id.clone(), None, Some(*unread))),
        _ => None,
    };

    state.engine.dispatch_command(cmd).await?;

    if let (Some(tray), Some((thread_id, seen_id, mark_unread))) = (&state.tray, post_tray_update) {
        if let Some(unread) = mark_unread {
            tray.mark_thread_unread(&thread_id, unread);
        } else {
            tray.mark_thread_read(&thread_id, seen_id.as_deref());
        }
    }
    Ok(())
}

#[tauri::command]
pub fn mark_thread_read_local(state: State<'_, AppCoreState>, thread_id: String) {
    if let Some(tray) = &state.tray {
        tray.mark_thread_read(&thread_id, None);
    }
}

#[tauri::command]
pub async fn bootstrap_state(
    state: State<'_, AppCoreState>,
) -> Result<CoreBootstrapSnapshot, String> {
    let snapshot = state.engine.bootstrap_snapshot().await;
    if let Some(tray) = &state.tray {
        tray.seed_from_snapshot(&snapshot.threads, &snapshot.settings);
    }
    state
        .notifications
        .seed_from_snapshot(&snapshot.threads, &snapshot.settings);
    Ok(snapshot)
}

#[tauri::command]
pub async fn get_saved_accounts(
    state: State<'_, AppCoreState>,
) -> Result<Vec<AccountProfile>, String> {
    Ok(state.engine.list_saved_accounts().await)
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppCoreState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let saved = state.engine.save_settings(settings);
    if let Some(tray) = &state.tray {
        tray.handle_core_event(&CoreEvent::SettingsUpdated(saved.clone()));
    }
    state
        .notifications
        .handle_core_event(&CoreEvent::SettingsUpdated(saved.clone()));
    Ok(saved)
}

#[tauri::command]
pub async fn import_local_history(
    state: State<'_, AppCoreState>,
    path: String,
) -> Result<ImportSummaryDto, String> {
    state
        .engine
        .import_history_from_path(PathBuf::from(path))
        .await
}

#[tauri::command]
pub async fn auto_detect_import_history(
    state: State<'_, AppCoreState>,
) -> Result<ImportSummaryDto, String> {
    state.engine.auto_detect_and_import_history().await
}

#[tauri::command]
pub async fn export_custom_stickers_tpl(state: State<'_, AppCoreState>) -> Result<String, String> {
    state.engine.export_custom_stickers_template().await
}

#[tauri::command]
pub async fn export_diagnostic_report(state: State<'_, AppCoreState>) -> Result<String, String> {
    state.engine.export_diagnostic_report().await
}

#[tauri::command]
pub async fn open_diagnostics_dir(state: State<'_, AppCoreState>) -> Result<(), String> {
    state.engine.open_diagnostics_dir().await
}

#[tauri::command]
pub fn get_autoreply_rules(
    state: State<'_, AppCoreState>,
) -> Result<Vec<alolite_core::core::AutoReplyRule>, String> {
    Ok(state.engine.autoreply_rules())
}

#[tauri::command]
pub fn get_dev_diagnostics(
    state: State<'_, AppCoreState>,
) -> Result<DevDiagnosticsSnapshot, String> {
    Ok(state.engine.dev_diagnostics())
}

#[tauri::command]
pub async fn list_audio_devices(
) -> Result<alolite_core::services::call_media::AudioDeviceList, String> {
    tokio::task::spawn_blocking(alolite_core::services::call_media::list_audio_devices)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_path_in_os(state: State<'_, AppCoreState>, path: String) -> Result<(), String> {
    state.engine.open_path_in_os(PathBuf::from(path)).await
}

#[tauri::command]
pub fn spawn_multi_profile(profile: String) -> Result<(), String> {
    let clean = profile.trim();
    if clean.is_empty() {
        return Err("Tên profile không được để trống".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--profile").arg(clean);
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn take_pending_deep_link(
    state: State<'_, crate::deep_link::PendingDeepLinkState>,
) -> Option<crate::deep_link::DeepLinkAction> {
    state.take_pending()
}

#[tauri::command]
pub fn set_active_thread(state: State<'_, AppCoreState>, thread_id: Option<String>) {
    state.notifications.set_active_thread(thread_id);
}
