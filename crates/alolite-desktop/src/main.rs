#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod events;

use std::sync::Arc;

use alolite_core::session::Session;
use alolite_core::{data_dir, logger, CoreEngine};
use commands::AppCoreState;
use events::TauriEventSink;
use tauri::Manager;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paths = data_dir::initialize(&args)?;
    logger::install_panic_hook(paths.crash_log_file());

    let (dump, dump_raw) = logger::parse_http_dump_flags(&args);
    let _log_guard = logger::init_desktop_logging(&args, &paths)?;

    let call_log_path = paths.call_debug_log_file();
    if logger::enable_call_log_from_env(&call_log_path) {
        logger::log_tag(
            "call",
            logger::LogLevel::Info,
            &format!("call debug log: {}", call_log_path.display()),
        );
    }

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

    let session = Session::new(paths, dump, dump_raw)?;

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let sink = Arc::new(TauriEventSink {
                app: app.handle().clone(),
            });
            let engine = CoreEngine::builder(session).sink(sink).build();
            engine.start_background_loops(api_port);
            app.manage(AppCoreState { engine });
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
            commands::export_diagnostic_report,
            commands::open_diagnostics_dir,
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
