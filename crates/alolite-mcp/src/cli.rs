use std::path::Path;

use anyhow::Result;

use alolite_common::{data_dir, logger};
use alolite_core::{CallAudioMode, CoreEngine};
use alolite_protocol::session::Session;

/// Detects whether a multi-call binary invocation should run in MCP stdio mode.
///
/// Triggers when `argv0`'s filename stem is `alolite-mcp` (case-insensitive, stripping `.exe`),
/// or when the first CLI argument is `--mcp`.
pub fn extract_mcp_invocation_args(argv0: &str, args: &[String]) -> Option<Vec<String>> {
    if is_mcp_argv0(argv0) {
        return Some(args.to_vec());
    }
    if args.first().map(String::as_str) == Some("--mcp") {
        return Some(args.get(1..).unwrap_or_default().to_vec());
    }
    None
}

/// Returns `true` when `ALOLITE_MCP_READ_ONLY` is set to a truthy value (`1`, `true`, `yes`).
#[must_use]
pub fn read_only_from_env() -> bool {
    parse_read_only(&[], std::env::var("ALOLITE_MCP_READ_ONLY").ok().as_deref())
}

/// Returns `true` when `--read-only` is passed on the CLI or `ALOLITE_MCP_READ_ONLY` is truthy.
#[must_use]
pub fn parse_read_only_flag(args: &[String]) -> bool {
    parse_read_only(args, std::env::var("ALOLITE_MCP_READ_ONLY").ok().as_deref())
}

fn parse_read_only(args: &[String], env_val: Option<&str>) -> bool {
    if args.iter().any(|a| a == "--read-only") {
        return true;
    }
    env_val.is_some_and(|v| {
        let trimmed = v.trim();
        trimmed == "1"
            || trimmed.eq_ignore_ascii_case("true")
            || trimmed.eq_ignore_ascii_case("yes")
    })
}

fn is_mcp_argv0(argv0: &str) -> bool {
    let Some(file_name) = Path::new(argv0).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = file_name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    stem == "alolite-mcp"
}

/// Runs the MCP JSON-RPC stdio CLI on a dedicated multi-threaded Tokio runtime.
pub fn run_mcp_cli_blocking(args: &[String]) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(run_mcp_cli(args))
}

/// Runs the MCP JSON-RPC stdio CLI given command-line arguments (excluding `argv[0]`).
pub async fn run_mcp_cli(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        write_cli_stdout(&format!("alolite-mcp v{}", env!("CARGO_PKG_VERSION")));
        return Ok(());
    }

    let paths = data_dir::initialize(args)?;
    if args.iter().any(|a| a == "--print-data-dir") {
        write_cli_stdout(&paths.data_dir().display().to_string());
        return Ok(());
    }
    if let Some(clear_req) = logger::parse_clear_logs_cli_args(args)? {
        let summary = logger::execute_log_cleanup(&paths, &clear_req);
        write_cli_stdout(&logger::format_clear_logs_cli_summary(&summary));
        return Ok(());
    }

    logger::install_session_panic_hook(&paths);

    let (dump, dump_raw) = logger::parse_http_dump_flags(args);
    let read_only = parse_read_only_flag(args);
    let _log_guard = logger::init_cli_logging(args, &paths)?;

    crate::ipc_bridge::run_mcp_stdio_with_election_config(&paths, read_only, || {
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
        Ok(CoreEngine::builder(s)
            .call_audio_mode(CallAudioMode::Null)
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
    alolite-mcp [TÙY CHỌN]\n\
    alolite-desktop --mcp [TÙY CHỌN]\n\n\
CÁC CỜ LỆNH:\n\
    -h, --help                Hiển thị thông tin trợ giúp này và thoát\n\
    -V, --version             Hiển thị phiên bản ứng dụng\n\
        --data-dir <PATH>     Chỉ định thư mục lưu trữ dữ liệu phiên\n\
        --profile <NAME>      Chọn hồ sơ tài khoản riêng biệt\n\
        --print-data-dir      In đường dẫn thư mục lưu trữ và thoát\n\
        --read-only           Chặn các công cụ ghi (gửi tin nhắn, cấu hình tự động trả lời)\n\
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
    ALOLITE_LOG_FILE=<PATH|auto|1|0> Ghi log ra tệp ('auto'/'1' -> <data_dir>/logs/app/; '0' tắt)\n\
    ALOLITE_MCP_READ_ONLY=1          Bật chế độ chỉ đọc (chặn gửi tin và sửa quy tắc tự động)"
    );
    write_cli_stdout(&help);
}

#[cfg(test)]
mod tests {
    use super::extract_mcp_invocation_args;

    #[test]
    fn detects_symlink_invocation_by_argv0() {
        let args = vec!["--profile".to_string(), "work".to_string()];
        assert_eq!(
            extract_mcp_invocation_args("/usr/bin/alolite-mcp", &args),
            Some(args.clone())
        );
        assert_eq!(
            extract_mcp_invocation_args("alolite-mcp.exe", &args),
            Some(args)
        );
    }

    #[test]
    fn detects_explicit_mcp_subcommand_flag() {
        let args = vec!["--mcp".to_string(), "--version".to_string()];
        assert_eq!(
            extract_mcp_invocation_args("/usr/bin/alolite-desktop", &args),
            Some(vec!["--version".to_string()])
        );
    }

    #[test]
    fn ignores_regular_desktop_invocation() {
        let args = vec!["--profile".to_string(), "work".to_string()];
        assert_eq!(
            extract_mcp_invocation_args("/usr/bin/alolite-desktop", &args),
            None
        );
    }

    #[test]
    fn parses_read_only_from_cli_flag_and_env() {
        assert!(!super::parse_read_only(&[], None));
        assert!(!super::parse_read_only(&[], Some("0")));
        assert!(!super::parse_read_only(&[], Some("false")));
        assert!(super::parse_read_only(&["--read-only".into()], None));
        assert!(super::parse_read_only(&[], Some("1")));
        assert!(super::parse_read_only(&[], Some("TRUE")));
        assert!(super::parse_read_only(&[], Some(" yes ")));
    }
}
