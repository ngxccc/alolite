#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "xtask CLI prints build progress and verification results"
)]

mod builder;
mod linux;
mod verify;
mod windows;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use builder::{BuildContext, CpuProfile};
use linux::PackageFormat;

const USAGE: &str = "\
Usage:
  cargo xtask package-linux   [--format all|deb|rpm|appimage|tarball] [--profile default|x86-64-v2|x86-64-v3] [--version <ver>] [--skip-build] [--verify]
  cargo xtask verify-linux    [--format all|deb|rpm|appimage|tarball] [--profile default|x86-64-v2|x86-64-v3] [--version <ver>] [--dist-dir <dir>]
  cargo xtask package-windows [--version <ver>] [--skip-build] [--verify]
  cargo xtask verify-windows  [--version <ver>] [--dist-dir <dir>]
";

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        print!("{USAGE}");
        return Ok(());
    };

    match cmd {
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            Ok(())
        }
        "package-linux" => {
            let opts = parse_options(args.get(1..).unwrap_or_default())?;
            let ctx = BuildContext::discover(opts.version, opts.dist_dir, opts.profile)?;
            linux::run_package(&ctx, opts.format, opts.skip_build)?;
            if opts.verify {
                verify::run_verify(&ctx, opts.format)?;
            }
            Ok(())
        }
        "verify-linux" => {
            let opts = parse_options(args.get(1..).unwrap_or_default())?;
            let ctx = BuildContext::discover(opts.version, opts.dist_dir, opts.profile)?;
            verify::run_verify(&ctx, opts.format)
        }
        "package-windows" => {
            let opts = parse_options(args.get(1..).unwrap_or_default())?;
            let ctx = BuildContext::discover(opts.version, opts.dist_dir, CpuProfile::Default)?;
            windows::run_package_windows(&ctx, opts.skip_build)?;
            if opts.verify {
                windows::verify_windows(&ctx)?;
            }
            Ok(())
        }
        "verify-windows" => {
            let opts = parse_options(args.get(1..).unwrap_or_default())?;
            let ctx = BuildContext::discover(opts.version, opts.dist_dir, CpuProfile::Default)?;
            windows::verify_windows(&ctx)
        }
        other => Err(format!("unknown subcommand `{other}`\n\n{USAGE}")),
    }
}

struct CliOptions {
    format: PackageFormat,
    profile: CpuProfile,
    version: Option<String>,
    dist_dir: Option<PathBuf>,
    skip_build: bool,
    verify: bool,
}

fn parse_options(args: &[String]) -> Result<CliOptions, String> {
    let mut format = PackageFormat::All;
    let mut profile = CpuProfile::Default;
    let mut version = None;
    let mut dist_dir = None;
    let mut skip_build = false;
    let mut verify = false;

    let mut idx = 0usize;
    while let Some(arg) = args.get(idx).map(String::as_str) {
        match arg {
            "--format" => {
                idx += 1;
                let value = args
                    .get(idx)
                    .ok_or_else(|| "--format requires a value".to_owned())?;
                format = PackageFormat::parse(value)?;
            }
            "--profile" => {
                idx += 1;
                let value = args
                    .get(idx)
                    .ok_or_else(|| "--profile requires a value".to_owned())?;
                profile = CpuProfile::parse(value)?;
            }
            "--version" => {
                idx += 1;
                let value = args
                    .get(idx)
                    .ok_or_else(|| "--version requires a value".to_owned())?;
                version = Some(value.clone());
            }
            "--dist-dir" => {
                idx += 1;
                let value = args
                    .get(idx)
                    .ok_or_else(|| "--dist-dir requires a value".to_owned())?;
                dist_dir = Some(PathBuf::from(value));
            }
            "--skip-build" => skip_build = true,
            "--verify" => verify = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            other => return Err(format!("unknown option `{other}`\n\n{USAGE}")),
        }
        idx += 1;
    }

    Ok(CliOptions {
        format,
        profile,
        version,
        dist_dir,
        skip_build,
        verify,
    })
}
