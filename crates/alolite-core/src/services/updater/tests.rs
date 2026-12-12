use super::*;

#[test]
fn test_is_newer_semver_comparisons() {
    assert!(is_newer_semver("0.0.4", "0.0.3"));
    assert!(is_newer_semver("v0.0.4", "0.0.3"));
    assert!(is_newer_semver("v0.1.0", "v0.0.9"));
    assert!(!is_newer_semver("0.0.3", "0.0.3"));
    assert!(!is_newer_semver("0.0.2", "0.0.3"));
    assert!(is_newer_semver("0.0.4", "0.0.4-rc.1"));
}

#[test]
fn test_parse_github_release_api_payload_with_native_digest() {
    let api_json = serde_json::json!({
        "tag_name": "v0.0.4",
        "name": "alolite v0.0.4",
        "body": "- Sửa lỗi Windows Defender\n- Tự động thông báo cập nhật qua GitHub API",
        "html_url": "https://github.com/ngxccc/alolite/releases/tag/v0.0.4",
        "published_at": "2026-11-02T03:00:00Z",
        "assets": [
            {
                "name": "SHA256SUMS.txt",
                "size": 512,
                "browser_download_url": "https://github.com/ngxccc/alolite/releases/download/v0.0.4/SHA256SUMS.txt"
            },
            {
                "name": "alolite-0.0.4-setup-windows-x86_64.exe",
                "size": 9500000,
                "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111",
                "browser_download_url": "https://github.com/ngxccc/alolite/releases/download/v0.0.4/alolite-0.0.4-setup-windows-x86_64.exe"
            },
            {
                "name": "alolite-0.0.4-portable-windows-x86_64.exe",
                "size": 8400000,
                "digest": "sha256:abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
                "browser_download_url": "https://github.com/ngxccc/alolite/releases/download/v0.0.4/alolite-0.0.4-portable-windows-x86_64.exe"
            },
            {
                "name": "alolite-0.0.4-macos-arm64.dmg",
                "size": 10200000,
                "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222",
                "browser_download_url": "https://github.com/ngxccc/alolite/releases/download/v0.0.4/alolite-0.0.4-macos-arm64.dmg"
            }
        ]
    });

    let win_meta =
        parse_github_release_value(&api_json, "0.0.3", "ngxccc/alolite", "windows", "x86_64");
    assert!(win_meta.has_update);
    assert_eq!(win_meta.latest_version, "0.0.4");
    assert_eq!(
        win_meta.asset_name.as_deref(),
        Some("alolite-0.0.4-portable-windows-x86_64.exe")
    );
    assert_eq!(
        win_meta.expected_sha256.as_deref(),
        Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
    );
    assert_eq!(win_meta.published_at, "2026-11-02");

    let mac_meta =
        parse_github_release_value(&api_json, "0.0.3", "ngxccc/alolite", "macos", "aarch64");
    assert_eq!(
        mac_meta.asset_name.as_deref(),
        Some("alolite-0.0.4-macos-arm64.dmg")
    );
    assert_eq!(
        mac_meta.expected_sha256.as_deref(),
        Some("2222222222222222222222222222222222222222222222222222222222222222")
    );
}

#[test]
fn test_parse_sha256sums_for_asset() {
    let sums = "\
abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789  alolite-0.0.4-portable-windows-x86_64.exe\n\
2222222222222222222222222222222222222222222222222222222222222222 *./alolite-0.0.4-macos-arm64.dmg\n";
    assert_eq!(
        parse_sha256sums_for_asset(sums, "alolite-0.0.4-macos-arm64.dmg").as_deref(),
        Some("2222222222222222222222222222222222222222222222222222222222222222")
    );
}

#[test]
fn resolve_portable_target_path_prefers_appimage_env_on_linux() {
    use std::ffi::OsStr;
    use std::path::Path;

    let resolved = super::resolve_portable_target_path(
        "linux",
        Some(OsStr::new("/home/user/Applications/AloLite.AppImage")),
        Some(Path::new("/tmp/.mount_alolit123/usr/bin/alolite-desktop")),
    );
    assert_eq!(
        resolved,
        Some(std::path::PathBuf::from(
            "/home/user/Applications/AloLite.AppImage"
        ))
    );

    let fallback = super::resolve_portable_target_path(
        "linux",
        Some(OsStr::new("")),
        Some(Path::new("/usr/bin/alolite-desktop")),
    );
    assert_eq!(
        fallback,
        Some(std::path::PathBuf::from("/usr/bin/alolite-desktop"))
    );

    let win = super::resolve_portable_target_path(
        "windows",
        Some(OsStr::new("/ignored/AppImage")),
        Some(Path::new("C:\\AloLite\\alolite-desktop.exe")),
    );
    assert_eq!(
        win,
        Some(std::path::PathBuf::from("C:\\AloLite\\alolite-desktop.exe"))
    );
}

#[test]
fn windows_installer_launch_plan_uses_passive_mode_and_exits_for_nsis_setup() {
    assert_eq!(
        super::windows_installer_launch_plan("alolite-0.7.0-setup-windows-x86_64.exe"),
        (&["/P"][..], true)
    );
    assert_eq!(
        super::windows_installer_launch_plan("AloLite_0.7.0_x64-setup.EXE"),
        (&["/P"][..], true)
    );
    assert_eq!(
        super::windows_installer_launch_plan("alolite-0.7.0-x64.msi"),
        (&[][..], false)
    );
    assert_eq!(
        super::windows_installer_launch_plan("alolite-0.7.0-portable-windows-x86_64.exe"),
        (&[][..], false)
    );
}

#[test]
fn linux_install_method_detection_and_asset_scoring() {
    use std::ffi::OsStr;
    use std::path::Path;

    assert_eq!(
        super::detect_linux_install_method_from(
            Some(OsStr::new("/opt/AloLite.AppImage")),
            Some(Path::new("/tmp/.mount/usr/bin/alolite-desktop")),
            true,
            false,
        ),
        super::LinuxInstallMethod::AppImage
    );
    assert_eq!(
        super::detect_linux_install_method_from(
            None,
            Some(Path::new("/usr/bin/alolite-desktop")),
            true,
            false,
        ),
        super::LinuxInstallMethod::Deb
    );
    assert_eq!(
        super::detect_linux_install_method_from(
            None,
            Some(Path::new("/usr/bin/alolite-desktop")),
            false,
            true,
        ),
        super::LinuxInstallMethod::Rpm
    );

    let deb_score = super::select_platform_asset_score_with_method(
        "alolite_0.7.0_amd64.deb",
        "linux",
        "x86_64",
        super::LinuxInstallMethod::Deb,
    );
    let appimage_score = super::select_platform_asset_score_with_method(
        "alolite-0.7.0-x86_64.AppImage",
        "linux",
        "x86_64",
        super::LinuxInstallMethod::Deb,
    );
    assert!(deb_score > appimage_score);

    // Mismatched architecture on Linux should be rejected (score 0)
    assert_eq!(
        super::select_platform_asset_score_with_method(
            "alolite-0.7.0-aarch64.AppImage",
            "linux",
            "x86_64",
            super::LinuxInstallMethod::AppImage,
        ),
        0
    );
}

#[test]
fn build_restart_args_strips_stale_wait_pid_and_appends_current() {
    let args = vec![
        "--start-hidden".to_string(),
        "--wait-for-pid=111".to_string(),
        "--profile".to_string(),
        "work".to_string(),
        "--wait-for-pid".to_string(),
        "222".to_string(),
    ];
    let rebuilt = super::build_restart_args(&args, 9876);
    assert_eq!(
        rebuilt,
        vec!["--start-hidden", "--profile", "work", "--wait-for-pid=9876",]
    );
    assert_eq!(super::parse_wait_for_pid_arg(&rebuilt), Some(9876));
}

#[test]
fn parse_wait_for_pid_arg_handles_forms_and_rejects_invalid() {
    assert_eq!(
        super::parse_wait_for_pid_arg(&["--wait-for-pid=42".to_string()]),
        Some(42)
    );
    assert_eq!(
        super::parse_wait_for_pid_arg(&["--wait-for-pid".to_string(), "77".to_string()]),
        Some(77)
    );
    assert_eq!(
        super::parse_wait_for_pid_arg(&["--wait-for-pid=0".to_string()]),
        None
    );
    assert_eq!(
        super::parse_wait_for_pid_arg(&["--wait-for-pid=abc".to_string()]),
        None
    );
    assert_eq!(super::parse_wait_for_pid_arg(&["--help".to_string()]), None);
}
