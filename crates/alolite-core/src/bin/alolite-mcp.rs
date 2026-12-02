//! Headless MCP stdio server for AloLite (`alolite-mcp`).

use std::path::PathBuf;

use alolite_core::session::Session;
use alolite_core::{core, data_dir, logger, mcp};
use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("alolite-mcp v{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let paths = data_dir::initialize(&args)?;
    if args.iter().any(|a| a == "--print-data-dir") {
        println!("{}", paths.data_dir().display());
        return Ok(());
    }

    setup_panic_hook(paths.crash_log_file());

    let dev_mode = args
        .iter()
        .any(|a| a == "--dev" || a == "-v" || a == "--verbose");
    let dump = args.iter().any(|a| a == "-d" || a == "--dump");
    let dump_raw = args.iter().any(|a| a == "--dump-raw");
    logger::init(dev_mode);

    let mut s = Session::new(paths.clone(), dev_mode, dump, dump_raw)?;
    s.load_or_init_device_identity(paths.device_file());
    if let Err(e) = s.load_from_file(paths.session_file()) {
        if paths.session_file().exists() {
            eprintln!("! nạp session.json thất bại: {e}");
        }
    }

    if paths.legacy_history_db().exists() {
        eprintln!(
            "! Phát hiện tệp lịch sử cũ {}; chế độ headless hiện dùng accounts/<uin>_history.db.",
            paths.legacy_history_db().display()
        );
    }

    let engine = core::CoreEngine::builder(s)
        .call_audio_mode(core::CallAudioMode::Null)
        .build();
    mcp::run_mcp_stdio_server(engine).await
}

fn print_help() {
    println!("alolite-mcp v{}", env!("CARGO_PKG_VERSION"));
    println!("MCP JSON-RPC stdio server cho AI agent kết nối AloLite.\n");
    println!("CÁCH DÙNG:");
    println!("    alolite-mcp [TÙY CHỌN]\n");
    println!("CÁC CỜ LỆNH:");
    println!("    -h, --help             Hiển thị thông tin trợ giúp này và thoát");
    println!("    -V, --version          Hiển thị phiên bản ứng dụng");
    println!("        --data-dir <PATH>  Chỉ định thư mục lưu trữ dữ liệu phiên");
    println!("        --profile <NAME>   Chọn hồ sơ tài khoản riêng biệt");
    println!("        --print-data-dir   In đường dẫn thư mục lưu trữ và thoát");
    println!("        --dev, -v          Bật log chẩn đoán giao thức chi tiết");
}

fn setup_panic_hook(crash_log: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let msg = format!("[{ts}] PANIC: {info}\n");
        eprint!("{msg}");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&crash_log)
        {
            let _ = f.write_all(msg.as_bytes());
        }
    }));
}
