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
    let call_log_path = paths.call_debug_log_file();
    if logger::enable_call_log_from_env(&call_log_path) {
        logger::log_tag(
            "call",
            logger::LogLevel::Info,
            &format!("call debug log: {}", call_log_path.display()),
        );
    }

    let dev_mode = args.iter().any(|a| a == "--dev");
    let verbose = args.iter().any(|a| a == "-v" || a == "--verbose");
    let dump = args.iter().any(|a| a == "-d" || a == "--dump");
    let dump_raw = args.iter().any(|a| a == "--dump-raw");
    let log_flag = args
        .iter()
        .position(|a| a == "--log")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str);
    logger::init_from_cli(dev_mode, verbose, log_flag);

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
