use std::path::PathBuf;
use std::sync::Arc;

use alolite_core::core::ipc::{CoreCommand, CoreErrorDto};
use alolite_core::messaging::Thread;
use alolite_core::services::account_manager::AccountProfile;
use alolite_core::{
    AppSettings, CoreBootstrapSnapshot, CoreEngine, DevDiagnosticsSnapshot, ImportSummaryDto,
};
use tauri::State;
use tokio::sync::Mutex;

pub struct AppCoreState {
    pub engine: Arc<CoreEngine>,
    pub preloaded_threads: Mutex<Vec<Thread>>,
}

/// Dispatch a consolidated [`CoreCommand`] to [`CoreEngine`].
#[tauri::command]
pub async fn dispatch_command(
    state: State<'_, AppCoreState>,
    cmd: CoreCommand,
) -> Result<(), CoreErrorDto> {
    state.engine.dispatch_command(cmd).await
}

#[tauri::command]
pub async fn bootstrap_state(
    state: State<'_, AppCoreState>,
) -> Result<CoreBootstrapSnapshot, String> {
    let preloaded = {
        let mut guard = state.preloaded_threads.lock().await;
        std::mem::take(&mut *guard)
    };
    Ok(state.engine.bootstrap_snapshot(preloaded).await)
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
    Ok(state.engine.save_settings(settings))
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
pub fn export_custom_stickers_tpl(state: State<'_, AppCoreState>) -> Result<String, String> {
    let dest = state.engine.paths().custom_stickers_file();
    alolite_core::core::stickers::export_custom_stickers_template(&dest)
        .map(|_| dest.display().to_string())
        .map_err(|e| e.to_string())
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
pub fn open_path_in_os(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    let _ = std::fs::create_dir_all(&p);
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(&p);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(&p);
        c
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&p);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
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
