pub mod discovery;
pub mod download;
pub mod install;
pub mod platform;

#[cfg(test)]
#[path = "tests.rs"]
mod github_api_tests;

pub use discovery::{
    detect_linux_install_method, detect_linux_install_method_from, fetch_github_latest_release,
    is_newer_semver, parse_github_release_value, parse_github_release_value_with_method,
    parse_sha256sums_for_asset, select_platform_asset_score,
    select_platform_asset_score_with_method, GitHubReleaseMetadata, LinuxInstallMethod,
    UpdateCheckResult,
};
pub use download::{download_release, validate_asset_name, DownloadLimits, DownloadRequest};
pub use install::{
    install_release, stage_portable_release, DeferredPortableInstall, InstallTarget,
};
pub use platform::{
    apply_github_release_update, build_restart_args, notify_os_new_update, parse_wait_for_pid_arg,
    resolve_portable_target_path, wait_for_parent_exit, windows_installer_launch_plan,
    UPDATE_WAIT_PID_ARG,
};
