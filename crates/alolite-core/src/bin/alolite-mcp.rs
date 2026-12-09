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
        write_cli_stdout(&format!("alolite-mcp v{}", env!("CARGO_PKG_VERSION")));
        return Ok(());
    }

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
    let _log_guard = logger::init_cli_logging(&args, &paths)?;

    mcp::run_mcp_stdio_with_election(&paths, || {
        let mut s = Session::new(paths.clone(), dump, dump_raw)?;
        s.load_or_init_device_identity(paths.device_file());
        if let Err(e) = s.load_from_file(paths.session_file()) {
            if paths.session_file().exists() {
                logger::log_tag(
                    "core",
                    logger::LogLevel::Warn,
                    &format!("nạp session.json thất bại: {e}"),
                );
            }
        }
        Ok(core::CoreEngine::builder(s)
            .call_audio_mode(core::CallAudioMode::Null)
            .build())
    })
    .await
}

#[allow(
    clippy::print_stdout,
    reason = "explicit CLI stdout for --help, --version, --print-data-dir"
)]
fn write_cli_stdout(text: &str) {
    println!("{text}");
}

fn print_help() {
    let version = env!("CARGO_PKG_VERSION");
    let help = format!(
        "alolite-mcp v{version}\n\
MCP JSON-RPC stdio server cho AI agent kết nối AloLite.\n\n\
CÁCH DÙNG:\n\
    alolite-mcp [TÙY CHỌN]\n\n\
CÁC CỜ LỆNH:\n\
    -h, --help                Hiển thị thông tin trợ giúp này và thoát\n\
    -V, --version             Hiển thị phiên bản ứng dụng\n\
        --data-dir <PATH>     Chỉ định thư mục lưu trữ dữ liệu phiên\n\
        --profile <NAME>      Chọn hồ sơ tài khoản riêng biệt\n\
        --print-data-dir      In đường dẫn thư mục lưu trữ và thoát\n\
        --dev                 Bật chế độ DevTools (log mặc định *:info)\n\
    -v, --verbose             Bật log debug chi tiết (*:debug)\n\
        --log <SPEC>          Lọc log theo tag/level (ưu tiên hơn ALOLITE_LOG)\n\
        --log-file <PATH|auto> Ghi log theo phiên vào <data_dir>/logs/app/ (xoay vòng 5 MiB)\n\
        --clear-logs          Xóa log cũ theo bộ lọc và thoát (mặc định: app,call,crash)\n\
        --older-than <DUR>    Chỉ xóa log cũ hơn thời lượng (vd: 30m, 6h, 1d, 7d; dùng với --clear-logs)\n\
        --before <DATE|ISO>   Chỉ xóa log trước mốc thời gian (vd: 2026-12-01; dùng với --clear-logs)\n\
        --log-types <LIST>    Chọn loại log cần xóa: app,call,crash,diagnostics,dump hoặc all\n\
        --all                 Xóa tất cả 5 loại log (tương đương --log-types all)\n\
        --dump-http           Lưu gói HTTP đã giải mã vào <data_dir>/logs/dump/ (legacy alias: -d, --dump)\n\
        --dump-http-raw       Lưu gói HTTP nguyên bản vào <data_dir>/logs/dump/ (legacy alias: --dump-raw)\n\n\
BIẾN MÔI TRƯỜNG:\n\
    ALOLITE_LOG=<SPEC>               Ví dụ: http:debug,ws:trace,*:warn\n\
    ALOLITE_LOG_FILE=<PATH|auto|1|0> Ghi log ra tệp ('auto'/'1' -> <data_dir>/logs/app/; '0' tắt)"
    );
    write_cli_stdout(&help);
}
