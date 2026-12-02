#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod events;

use std::sync::Arc;

use alolite_core::session::Session;
use alolite_core::{data_dir, logger, storage, CoreEngine};
use commands::AppCoreState;
use events::TauriEventSink;
use tauri::Manager;
use tokio::sync::Mutex;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paths = data_dir::initialize(&args)?;
    let call_log_path = paths.call_debug_log_file();
    if logger::enable_call_log_from_env(&call_log_path) {
        eprintln!("[alolite] call debug log: {}", call_log_path.display());
    }

    let dev_mode = args
        .iter()
        .any(|a| a == "--dev" || a == "-v" || a == "--verbose");
    let dump = args.iter().any(|a| a == "-d" || a == "--dump");
    let dump_raw = args.iter().any(|a| a == "--dump-raw");
    logger::init(dev_mode);

    let api_port = args
        .iter()
        .position(|a| a == "--api-port")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<u16>().ok())
        .or_else(|| {
            std::env::var("ALOLITE_API_PORT")
                .ok()
                .and_then(|v| v.parse::<u16>().ok())
        });

    let mut session = Session::new(paths.clone(), dev_mode, dump, dump_raw)?;
    session.load_or_init_device_identity(paths.device_file());
    if let Err(e) = session.load_from_file(paths.session_file()) {
        if paths.session_file().exists() {
            eprintln!("! nạp session.json thất bại: {e}");
        }
    }

    let uin = session
        .login
        .as_ref()
        .map(|l| l.uin.as_str())
        .unwrap_or_default();
    let mut initial_threads = storage::load_threads_cache(&paths, uin);
    let db_path = storage::db_path_for_account(&paths, uin);
    storage::load_history_into_threads(
        &db_path,
        &mut initial_threads,
        storage::MessageStore::PRELOAD_MSGS,
    );

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let sink = Arc::new(TauriEventSink {
                app: app.handle().clone(),
            });
            let engine = CoreEngine::new(session, sink);
            engine.start_background_loops(api_port);
            app.manage(AppCoreState {
                engine,
                preloaded_threads: Mutex::new(initial_threads),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::dispatch_command,
            commands::bootstrap_state,
            commands::get_saved_accounts,
            commands::save_settings,
            commands::import_local_history,
            commands::auto_detect_import_history,
            commands::export_custom_stickers_tpl,
            commands::get_autoreply_rules,
            commands::get_dev_diagnostics,
            commands::list_audio_devices,
            commands::open_path_in_os,
            commands::spawn_multi_profile,
        ])
        .run(tauri::generate_context!())
        .map_err(|e| anyhow::anyhow!("Không thể khởi chạy AloLite Tauri: {e}"))?;

    Ok(())
}
