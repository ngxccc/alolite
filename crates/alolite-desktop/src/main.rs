#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod call_pip;
mod clipboard;
mod commands;
mod deep_link;
mod events;
mod idle;
mod launcher_badge;
mod linux_dbus;
mod memory;
#[cfg(feature = "memprof")]
mod memprof;
mod notifications;
mod screenshot;
mod state;
mod system_theme;
#[cfg(feature = "tracy")]
mod tracy_prof;
mod tray;
mod window_shell;
#[cfg(any(windows, test))]
mod windows_aumid;

use std::sync::Arc;
use std::time::Duration;

use alolite_common::{data_dir, logger};
use alolite_core::CoreEngine;
use alolite_protocol::session::Session;
use commands::AppCoreState;
use deep_link::PendingDeepLinkState;
use events::TauriEventSink;
use screenshot::ocr::OcrState;
use screenshot::ScreenshotState;
use state::tray::{parse_profile_arg, parse_start_hidden_flag};
use tauri::{Manager, RunEvent, WindowEvent};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};
use tray::TrayController;

#[cfg(not(feature = "memprof"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(feature = "memprof")]
#[global_allocator]
static GLOBAL: memprof::Prof = memprof::Prof;

pub(crate) const WINDOW_STATE_FLAGS: StateFlags = StateFlags::SIZE
    .union(StateFlags::POSITION)
    .union(StateFlags::MAXIMIZED);

fn main() -> anyhow::Result<()> {
    let startup_instant = std::time::Instant::now();
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
    {
        // Work around WebKitGTK DMA-BUF black-screen rendering bugs on Wayland (e.g. Hyprland).
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    let argv0 = std::env::args().next().unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(mcp_args) = alolite_mcp::extract_mcp_invocation_args(&argv0, &args) {
        return alolite_mcp::run_mcp_cli_blocking(&mcp_args);
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        write_cli_stdout(&format!("alolite-desktop v{}", env!("CARGO_PKG_VERSION")));
        return Ok(());
    }
    if let Some(parent_pid) = alolite_services::updater::parse_wait_for_pid_arg(&args) {
        alolite_services::updater::wait_for_parent_exit(parent_pid, Duration::from_secs(5));
    }

    memory::tune_allocator();
    let start_hidden = parse_start_hidden_flag(&args);
    let profile_name = parse_profile_arg(&args);

    let paths = data_dir::initialize(&args)?;
    if args.iter().any(|a| a == "--print-data-dir") {
        write_cli_stdout(&paths.data_dir().display().to_string());
        return Ok(());
    }
    if let Some(clear_req) = logger::parse_clear_logs_cli_args(&args)? {
        let summary = logger::execute_log_cleanup(&paths, &clear_req);
        write_cli_stdout(&logger::format_clear_logs_cli_summary(&summary));
        return Ok(());
    }
    logger::install_session_panic_hook(&paths);

    let (dump, dump_raw) = logger::parse_http_dump_flags(&args);
    let _log_guard = logger::init_desktop_logging(&args, &paths)?;
    #[cfg(feature = "memprof")]
    memprof::spawn_periodic_logger();
    #[cfg(feature = "tracy")]
    tracy_prof::init();
    #[cfg(windows)]
    windows_aumid::bind_process_aumid(windows_aumid::DEFAULT_WINDOWS_AUMID);

    if let Some(call_log_path) = logger::enable_call_log_from_env_in_dir(&paths) {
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

    let has_custom_profile = args.iter().any(|a| {
        a == "--profile"
            || a.starts_with("--profile=")
            || a == "--data-dir"
            || a.starts_with("--data-dir=")
    });
    let window_state_filename = if has_custom_profile {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        paths.session_file().hash(&mut hasher);
        format!(".window-state-{:016x}.json", hasher.finish())
    } else {
        ".window-state.json".to_string()
    };

    let session = Session::new(paths, dump, dump_raw)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let rt_handle = rt.handle().clone();
    tauri::async_runtime::set(rt_handle.clone());
    let rt_handle_for_setup = rt_handle.clone();

    let mut builder = tauri::Builder::default();
    if !has_custom_profile {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if screenshot::has_screenshot_save_flag(&argv) {
                screenshot::spawn_global_capture_with_options(app, true);
            } else if screenshot::has_screenshot_flag(&argv) {
                screenshot::spawn_global_capture(app);
            } else {
                window_shell::focus_main_window(app);
            }
        }));
    }

    let app = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_filename(window_state_filename)
                .with_state_flags(WINDOW_STATE_FLAGS)
                .with_denylist(&[call_pip::CALL_PIP_WINDOW_LABEL])
                .build(),
        )
        .manage(PendingDeepLinkState::default())
        .manage(screenshot::PendingScreenshotState::default())
        .manage(ScreenshotState::default())
        .manage(OcrState::default())
        .setup(move |app| {
            #[cfg(feature = "tracy")]
            let _first_ui_span = tracing::info_span!("desktop.first_ui").entered();
            if std::env::var_os("ALOLITE_BENCH").is_some_and(|v| v == "1" || v == "true") {
                logger::log_tag(
                    "bench",
                    logger::LogLevel::Info,
                    &format!("bench:first_ui_ms={}", startup_instant.elapsed().as_millis()),
                );
            }
            let tray = match TrayController::new(app.handle(), profile_name, !start_hidden) {
                Ok(ctrl) => Some(ctrl),
                Err(err) => {
                    logger::log_tag(
                        "tray",
                        logger::LogLevel::Warn,
                        &format!("failed to initialize system tray: {err}"),
                    );
                    None
                }
            };

            let should_stay_hidden =
                start_hidden && tray.as_ref().is_some_and(|t| t.is_tray_available());

            let notifications = notifications::NotificationController::new(app.handle());
            let sink = Arc::new(TauriEventSink {
                app: app.handle().clone(),
                tray: tray.clone(),
                notifications: Arc::clone(&notifications),
            });
            let (engine, ipc_server) = {
                let _rt_guard = rt_handle_for_setup.enter();
                let engine = CoreEngine::builder(session)
                    .sink(sink)
                    .local_http_server(Arc::new(|engine, port| {
                        Box::pin(alolite_mcp::run_local_http_server(engine, port))
                    }))
                    .build();
                let ipc_server = match alolite_mcp::LocalIpcServer::try_bind(
                    engine.paths(),
                    Arc::clone(&engine),
                ) {
                    Ok(Some(server)) => Some(server),
                    Ok(None) => {
                        logger::log_tag(
                            "ipc",
                            logger::LogLevel::Warn,
                            "another CoreEngine owner already holds the lock for this data_dir; continuing without local IPC bridge",
                        );
                        None
                    }
                    Err(err) => {
                        logger::log_tag(
                            "ipc",
                            logger::LogLevel::Warn,
                            &format!("failed to bind local IPC server: {err}"),
                        );
                        None
                    }
                };
                (engine, ipc_server)
            };
            // Scope the Tauri asset protocol strictly (non-recursively) to the active profile's
            // rendered PNG directory; `media-src` CSP intentionally omits `asset:` because Linux
            // GStreamer can bypass asset protocol scope checks.
            match engine.paths().ensure_rendered_media_cache_dir() {
                Ok(media_cache_dir) => {
                    if let Err(err) = app
                        .asset_protocol_scope()
                        .allow_directory(&media_cache_dir, false)
                    {
                        logger::log_tag(
                            "desktop",
                            logger::LogLevel::Warn,
                            &format!(
                                "failed to allow asset protocol scope for {}: {err}",
                                media_cache_dir.display()
                            ),
                        );
                    }
                }
                Err(err) => {
                    logger::log_tag(
                        "desktop",
                        logger::LogLevel::Warn,
                        &format!("failed to prepare rendered media cache dir: {err}"),
                    );
                }
            }
            let initial_settings = engine.settings();
            if let Some(ctrl) = &tray {
                ctrl.apply_initial_settings(&initial_settings);
            }
            notifications.apply_initial_settings(&initial_settings);
            {
                let engine_for_seed = Arc::clone(&engine);
                let tray_for_seed = tray.clone();
                let notifications_for_seed = Arc::clone(&notifications);
                #[cfg(windows)]
                let app_for_aumid = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    #[cfg(windows)]
                    {
                        let aumid = app_for_aumid.config().identifier.clone();
                        let display_name = app_for_aumid
                            .config()
                            .product_name
                            .clone()
                            .unwrap_or_else(|| {
                                windows_aumid::DEFAULT_WINDOWS_DISPLAY_NAME.to_string()
                            });
                        let cache_dir = app_for_aumid
                            .path()
                            .app_cache_dir()
                            .unwrap_or_else(|_err| std::env::temp_dir());
                        let icon_path =
                            crate::state::notifications::ensure_notification_app_icon_file(
                                &cache_dir,
                            )
                            .await
                            .ok();
                        if let Err(err) = tokio::task::spawn_blocking(move || {
                            windows_aumid::ensure_aumid_registry(
                                &aumid,
                                &display_name,
                                icon_path.as_deref(),
                            );
                        })
                        .await
                        {
                            logger::log_tag(
                                "notifications",
                                logger::LogLevel::Warn,
                                &format!("Windows AUMID registry setup task failed: {err}"),
                            );
                        }
                    }
                    let (threads, settings) = engine_for_seed.initial_host_seed().await;
                    if let Some(ctrl) = &tray_for_seed {
                        ctrl.seed_from_snapshot_once(&threads, &settings);
                    }
                    notifications_for_seed.seed_from_snapshot_once(&threads, &settings);
                    engine_for_seed.start_background_loops(api_port);
                });
            }
            app.manage(AppCoreState {
                engine,
                ipc_server: std::sync::Mutex::new(ipc_server),
                tray: tray.clone(),
                notifications,
            });

            screenshot::register_global_shortcut(app.handle());
            idle::spawn_idle_watcher(app.handle().clone());
            system_theme::spawn_theme_watcher(app.handle().clone());

            #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
            if !has_custom_profile {
                if let Err(err) = app.deep_link().register_all() {
                    logger::log_error("deep-link", &format!("register_all: {err}"));
                }
            }

            let initial_deep_link = if !has_custom_profile {
                app.deep_link()
                    .get_current()
                    .ok()
                    .flatten()
                    .and_then(|urls| {
                        urls.into_iter()
                            .find(|u| deep_link::is_zalo_uri(u.as_str()))
                    })
                    .map(|u| u.to_string())
                    .or_else(|| {
                        deep_link::extract_first_zalo_url_from_args(args.iter().map(String::as_str))
                            .map(str::to_string)
                    })
            } else {
                None
            };

            if should_stay_hidden && initial_deep_link.is_none() {
                if let Some(ctrl) = &tray {
                    ctrl.hide_main_window();
                }
            } else if let Some(ctrl) = &tray {
                ctrl.show_main_window();
            } else if let Some(win) = app.get_webview_window("main") {
                if let Err(err) = win.show() {
                    logger::log_tag(
                        "desktop",
                        logger::LogLevel::Warn,
                        &format!("show main window: {err}"),
                    );
                }
                if let Err(err) = win.set_focus() {
                    logger::log_tag(
                        "desktop",
                        logger::LogLevel::Warn,
                        &format!("focus main window: {err}"),
                    );
                }
            }

            if !has_custom_profile {
                if let Some(raw_url) = initial_deep_link.as_deref() {
                    if !deep_link::dispatch_deep_link_url(app.handle(), raw_url) {
                        logger::log_tag(
                            "deep-link",
                            logger::LogLevel::Warn,
                            "ignored unrecognized initial deep-link URL",
                        );
                    }
                }

                let app_handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    if let Some(first) = event.urls().first() {
                        if !deep_link::dispatch_deep_link_url(&app_handle, first.as_str()) {
                            logger::log_tag(
                                "deep-link",
                                logger::LogLevel::Warn,
                                "ignored unrecognized runtime deep-link URL",
                            );
                        }
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == call_pip::CALL_PIP_WINDOW_LABEL {
                if matches!(event, WindowEvent::Destroyed) {
                    call_pip::notify_main_closed(window.app_handle(), false);
                }
                return;
            }
            if window.label() != "main" {
                return;
            }
            let state = window.state::<AppCoreState>();
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    let minimize = state.engine.settings().minimize_to_tray;
                    if minimize {
                        if let Some(tray) = &state.tray {
                            if tray.is_tray_available() {
                                api.prevent_close();
                                if let Err(err) =
                                    window.app_handle().save_window_state(WINDOW_STATE_FLAGS)
                                {
                                    logger::log_tag(
                                        "desktop",
                                        logger::LogLevel::Warn,
                                        &format!("save window state on close-to-tray: {err}"),
                                    );
                                }
                                tray.hide_main_window();
                                memory::request_trim();
                                return;
                            }
                        }
                    }
                    launcher_badge::clear_launcher_badge_sync(window.app_handle());
                    logger::flush_log_file();
                }
                WindowEvent::Focused(focused) => {
                    if *focused {
                        state.notifications.on_window_shown();
                    }
                    if let Some(tray) = &state.tray {
                        tray.sync_visibility_label();
                    }
                }
                WindowEvent::Resized(_) => {
                    if let Some(tray) = &state.tray {
                        tray.sync_visibility_label();
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::dispatch_command,
            commands::mark_thread_read_local,
            commands::bootstrap_state,
            commands::get_saved_accounts,
            commands::save_settings,
            commands::import_local_history,
            commands::auto_detect_import_history,
            commands::export_custom_stickers_tpl,
            commands::export_diagnostic_report,
            commands::preview_log_cleanup,
            commands::clear_logs,
            commands::get_autoreply_rules,
            commands::get_dev_diagnostics,
            commands::list_audio_devices,
            commands::list_camera_devices,
            commands::subscribe_call_video_stream,
            commands::open_call_pip_window,
            commands::close_call_pip_window,
            commands::resize_call_pip_window,
            commands::return_from_call_pip,
            commands::get_call_pip_snapshot,
            commands::spawn_multi_profile,
            commands::take_pending_deep_link,
            commands::take_pending_screenshot,
            commands::get_system_theme,
            commands::set_active_thread,
            commands::scan_url_safety,
            commands::fetch_account_settings,
            commands::update_account_privacy_setting,
            commands::update_two_factor_setting,
            commands::fetch_recent_searches,
            commands::update_recent_searches,
            commands::fetch_user_profile,
            commands::fetch_media_image,
            commands::copy_image_to_clipboard,
            commands::capture_region_screenshot,
            commands::set_screenshot_silent_save,
            commands::get_screenshot_shortcut_info,
            commands::extract_text_from_image,
            commands::cancel_ocr_extraction,
            commands::get_autostart_enabled,
            commands::set_autostart_enabled,
        ])
        .build(tauri::generate_context!())
        .map_err(|e| anyhow::anyhow!("Không thể khởi chạy AloLite Tauri: {e}"))?;

    app.run(move |app_handle, event| {
        if let RunEvent::ExitRequested { api, code, .. } = &event {
            if code.is_none() {
                let keep_alive = app_handle
                    .try_state::<AppCoreState>()
                    .and_then(|s| s.tray.as_ref().map(|t| t.is_webview_unloaded()))
                    .unwrap_or(false);
                if keep_alive {
                    api.prevent_exit();
                }
            }
        }
        if let RunEvent::Exit = event {
            // Shutdown runs on `RunEvent::Exit` (after the window has closed) so
            // `WindowEvent::CloseRequested` never blocks the UI thread (INV-3).
            if let Some(state) = app_handle.try_state::<AppCoreState>() {
                let engine = Arc::clone(&state.engine);
                let ipc_server = state
                    .ipc_server
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                let (done_tx, done_rx) = std::sync::mpsc::channel();
                rt_handle.spawn(async move {
                    if let Some(server) = ipc_server {
                        if tokio::time::timeout(Duration::from_millis(200), server.shutdown())
                            .await
                            .is_err()
                        {
                            logger::log_tag(
                                "ipc",
                                logger::LogLevel::Warn,
                                "local IPC server shutdown exceeded 200ms; falling back to Drop cleanup",
                            );
                        }
                    }
                    engine.shutdown(Duration::from_millis(550)).await;
                    #[allow(
                        clippy::let_underscore_must_use,
                        reason = "receiver may have timed out before shutdown finished"
                    )]
                    let _ = done_tx.send(());
                });
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "bounded wait for CoreEngine::shutdown during RunEvent::Exit"
                )]
                let _ = done_rx.recv_timeout(Duration::from_millis(800));
            }
            if !alolite_call_media::teardown::wait_for_media_threads(
                Duration::from_millis(800),
            ) {
                logger::log_tag(
                    "call",
                    logger::LogLevel::Warn,
                    "media worker threads did not finish within 800ms during exit",
                );
            }
            logger::flush_log_file();
        }
    });

    Ok(())
}

#[allow(
    clippy::print_stdout,
    reason = "explicit CLI stdout for --help, --version, --print-data-dir"
)]
fn write_cli_stdout(text: &str) {
    println!("{text}");
}

fn format_help_text() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!(
        "alolite-desktop v{version}\n\
Ứng dụng desktop AloLite (Tauri v2 + Rust Core).\n\n\
CÁCH DÙNG:\n\
    alolite-desktop [TÙY CHỌN]\n\n\
CÁC CỜ LỆNH:\n\
    -h, --help                Hiển thị thông tin trợ giúp này và thoát\n\
    -V, --version             Hiển thị phiên bản ứng dụng\n\
        --data-dir <PATH>     Chỉ định thư mục lưu trữ dữ liệu phiên\n\
        --profile <NAME>      Chọn hồ sơ tài khoản riêng biệt\n\
        --print-data-dir      In đường dẫn thư mục lưu trữ và thoát\n\
        --start-hidden        Khởi động ẩn vào khay hệ thống (alias: --hidden)\n\
        --dev                 Bật chế độ DevTools (log mặc định *:info)\n\
    -v, --verbose             Bật log debug chi tiết (*:debug)\n\
        --log <SPEC>          Lọc log theo tag/level (ưu tiên hơn ALOLITE_LOG)\n\
        --log-file <PATH|auto|0> Ghi log theo phiên vào <data_dir>/logs/app/ (mặc định: auto, kèm logs/latest.log)\n\
        --clear-logs          Xóa log cũ theo bộ lọc và thoát (mặc định: app,call,crash)\n\
        --older-than <DUR>    Chỉ xóa log cũ hơn thời lượng (vd: 30m, 6h, 1d, 7d; dùng với --clear-logs)\n\
        --before <DATE|ISO>   Chỉ xóa log trước mốc thời gian (vd: 2026-12-01; dùng với --clear-logs)\n\
        --log-types <LIST>    Chọn loại log cần xóa: app,call,crash,diagnostics,dump hoặc all\n\
        --all                 Xóa tất cả 5 loại log (tương đương --log-types all)\n\
        --dump-http           Lưu gói HTTP đã giải mã vào <data_dir>/logs/dump/ (alias: -d, --dump)\n\
        --dump-http-raw       Lưu gói HTTP nguyên bản vào <data_dir>/logs/dump/ (alias: --dump-raw)\n\
        --api-port <PORT>     Mở local HTTP API trên cổng chỉ định\n\
        --screenshot          Chụp ảnh màn hình và đính kèm vào khung chat\n\
        --screenshot-save     Chụp ảnh màn hình và lưu tệp\n\
        --mcp [TÙY CHỌN]      Chạy chế độ MCP JSON-RPC stdio server (tương đương alolite-mcp)\n\n\
BIẾN MÔI TRƯỜNG:\n\
    ALOLITE_LOG=<SPEC>               Lọc log theo tag/level (vd: *:trace hoặc call:trace,ws:trace,*:debug)\n\
    ALOLITE_LOG_FILE=<PATH|auto|1|0> Ghi log ra tệp ('auto'/'1' -> <data_dir>/logs/app/; '0' tắt)\n\
    ALOLITE_CALL_DEBUG=<1|0>         Ghi log chi tiết cuộc gọi theo phiên vào <data_dir>/logs/call/\n\
    ALOLITE_CALL_DUMP_WAV=<1|0>      Bật dump âm thanh WAV khi gọi (kèm log cuộc gọi)\n\
    ALOLITE_API_PORT=<PORT>          Cổng local HTTP API (nếu không truyền --api-port)"
    )
}

fn print_help() {
    write_cli_stdout(&format_help_text());
}

#[cfg(test)]
mod cli_tests {
    use super::format_help_text;

    #[test]
    fn help_text_lists_logging_and_call_debug_flags() {
        let help = format_help_text();
        assert!(help.contains("--help"));
        assert!(help.contains("--version"));
        assert!(help.contains("--dump-http"));
        assert!(help.contains("ALOLITE_LOG"));
        assert!(help.contains("ALOLITE_CALL_DEBUG"));
        assert!(help.contains("--clear-logs"));
        assert!(help.contains("--older-than"));
        assert!(help.contains("--log-types"));
    }
}
