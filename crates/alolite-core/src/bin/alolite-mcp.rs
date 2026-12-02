//! Headless MCP stdio server for AloLite (`alolite-mcp`).

use std::path::Path;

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

    let data_path = data_dir::initialize(&args)?;
    if args.iter().any(|a| a == "--print-data-dir") {
        println!("{}", data_path.display());
        return Ok(());
    }

    setup_panic_hook();

    let dev_mode = args
        .iter()
        .any(|a| a == "--dev" || a == "-v" || a == "--verbose");
    let dump = args.iter().any(|a| a == "-d" || a == "--dump");
    let dump_raw = args.iter().any(|a| a == "--dump-raw");
    logger::init(dev_mode);

    let mut s = Session::new(dev_mode, dump, dump_raw)?;
    s.load_or_init_device_identity("device.json");
    if let Err(e) = s.load_from_file("session.json") {
        if Path::new("session.json").exists() {
            eprintln!("! nạp session.json thất bại: {e}");
        }
    }

    if Path::new("zalo_history.db").exists() {
        eprintln!(
            "! Phát hiện tệp lịch sử cũ ./zalo_history.db; chế độ headless hiện dùng accounts/<uin>_history.db."
        );
    }

    let engine = core::CoreEngine::headless_default(s);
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

fn setup_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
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
            .open("crash.log")
        {
            let _ = f.write_all(msg.as_bytes());
        }
    }));
}
