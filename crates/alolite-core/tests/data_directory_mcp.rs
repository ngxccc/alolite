//! Process-level storage checks for `alolite-mcp` without touching a real session or HOME.
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static FIXTURE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = FIXTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "alolite-mcp-test-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        let canon = path.canonicalize().unwrap();
        #[cfg(windows)]
        let canon = PathBuf::from(
            canon
                .to_str()
                .unwrap_or_default()
                .strip_prefix(r"\\?\")
                .unwrap_or(canon.to_str().unwrap_or_default()),
        );
        Self(canon)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn explicit_storage_is_stable_and_invalid_directory_fails_before_network() {
    let fixture = Fixture::new();
    let data = fixture.0.join("explicit-data");
    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--data-dir", data.to_str().unwrap(), "--print-data-dir"])
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        data.to_str().unwrap()
    );
    std::fs::write(data.join("keep.fixture"), b"retained fixture").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--data-dir", data.to_str().unwrap(), "--print-data-dir"])
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        std::fs::read(data.join("keep.fixture")).unwrap(),
        b"retained fixture"
    );
    let bad = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args([
            "--data-dir",
            data.join("keep.fixture").to_str().unwrap(),
            "--print-data-dir",
        ])
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(bad.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("thư mục dữ liệu"));
    assert_eq!(
        std::fs::read(data.join("keep.fixture")).unwrap(),
        b"retained fixture"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn finder_bundle_with_root_cwd_selects_private_application_support() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let bundle = fixture.0.join("Fixture.app/Contents/MacOS");
    std::fs::create_dir_all(&bundle).unwrap();
    let executable = bundle.join("alolite-mcp");
    std::fs::copy(env!("CARGO_BIN_EXE_alolite-mcp"), &executable).unwrap();
    let home = fixture.0.join("home");
    std::fs::create_dir(&home).unwrap();
    let expected = home.join("Library/Application Support/alolite");
    for _ in 0..2 {
        let result = Command::new(&executable)
            .args(["--print-data-dir"])
            .env("HOME", &home)
            .current_dir("/")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            expected.to_str().unwrap()
        );
        assert_eq!(
            std::fs::metadata(&expected).unwrap().permissions().mode() & 0o777,
            0o700
        );
        std::fs::write(expected.join("session.fixture"), b"retained fixture").unwrap();
    }
    assert_eq!(
        std::fs::read(expected.join("session.fixture")).unwrap(),
        b"retained fixture"
    );
    assert!(!std::fs::read_dir(&expected).unwrap().any(|entry| entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .contains("storage-probe")));
}

#[test]
fn fallback_keeps_cwd_when_env_unset_and_version_does_not_prepare_storage() {
    let fixture = Fixture::new();
    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--print-data-dir"])
        .env_remove("HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("LOCALAPPDATA")
        .env_remove("APPDATA")
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        fixture.0.to_str().unwrap()
    );
    let data = fixture.0.join("not-created");
    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--version", "--data-dir", data.to_str().unwrap()])
        .env_remove("HOME")
        .env_remove("LOCALAPPDATA")
        .env_remove("APPDATA")
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        format!("alolite-mcp v{}", env!("CARGO_PKG_VERSION"))
    );
    assert!(!data.exists());
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0);
}

#[test]
#[cfg(target_os = "linux")]
fn linux_xdg_selects_local_share_alolite() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let home = fixture.0.join("home");
    std::fs::create_dir(&home).unwrap();
    let expected = home.join(".local/share/alolite");

    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--print-data-dir"])
        .env("HOME", &home)
        .env_remove("XDG_DATA_HOME")
        .current_dir("/")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        expected.to_str().unwrap()
    );
    assert_eq!(
        std::fs::metadata(&expected).unwrap().permissions().mode() & 0o777,
        0o700
    );

    let custom_xdg = fixture.0.join("custom_xdg");
    let expected_custom = custom_xdg.join("alolite");
    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--print-data-dir"])
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &custom_xdg)
        .current_dir("/")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        expected_custom.to_str().unwrap()
    );
    assert_eq!(
        std::fs::metadata(&expected_custom)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[test]
#[cfg(target_os = "windows")]
fn windows_appdata_selects_local_then_roaming_alolite() {
    let fixture = Fixture::new();
    let local = fixture.0.join("local_appdata");
    let roaming = fixture.0.join("roaming_appdata");
    std::fs::create_dir(&local).unwrap();
    std::fs::create_dir(&roaming).unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--print-data-dir"])
        .env("LOCALAPPDATA", &local)
        .env("APPDATA", &roaming)
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        local.join("alolite").to_str().unwrap()
    );

    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--print-data-dir"])
        .env_remove("LOCALAPPDATA")
        .env("APPDATA", &roaming)
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        roaming.join("alolite").to_str().unwrap()
    );
}

#[test]
fn malformed_storage_options_fail_before_startup() {
    let fixture = Fixture::new();
    for args in [
        vec!["--data-dir"],
        vec!["--data-dir="],
        vec!["--data-dir=a", "--data-dir=b"],
        vec!["--data-dir", "--mcp"],
        vec!["--data-dir", "-d"],
        vec!["--data-dir", "-v"],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
            .args(&args)
            .arg("--print-data-dir")
            .env_remove("HOME")
            .env_remove("LOCALAPPDATA")
            .env_remove("APPDATA")
            .current_dir(&fixture.0)
            .output()
            .unwrap();
        assert!(!result.status.success(), "accepted {args:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("--data-dir"));
    }
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0);
}

#[test]
#[cfg(target_os = "macos")]
fn bundled_version_does_not_create_application_support_or_require_home() {
    let fixture = Fixture::new();
    let bundle = fixture.0.join("Fixture.app/Contents/MacOS");
    std::fs::create_dir_all(&bundle).unwrap();
    let executable = bundle.join("alolite-mcp");
    std::fs::copy(env!("CARGO_BIN_EXE_alolite-mcp"), &executable).unwrap();
    let home = fixture.0.join("home-not-created");
    let result = Command::new(&executable)
        .arg("--version")
        .env("HOME", &home)
        .current_dir("/")
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(!home.exists(), "--version created Application Support");
    let result = Command::new(&executable)
        .arg("--version")
        .env_remove("HOME")
        .current_dir("/")
        .output()
        .unwrap();
    assert!(result.status.success());
}

#[test]
fn relative_storage_is_private_and_unrelated_cwd_state_is_untouched() {
    let fixture = Fixture::new();
    std::fs::write(fixture.0.join("session.json"), b"existing fixture").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--data-dir=relative-data", "--print-data-dir"])
        .env_remove("HOME")
        .env_remove("LOCALAPPDATA")
        .env_remove("APPDATA")
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        fixture.0.join("relative-data").to_str().unwrap()
    );
    assert_eq!(
        std::fs::read(fixture.0.join("session.json")).unwrap(),
        b"existing fixture"
    );
    assert_eq!(
        std::fs::read_dir(fixture.0.join("relative-data"))
            .unwrap()
            .count(),
        0
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(fixture.0.join("relative-data"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
}

#[test]
fn mcp_stdio_exits_cleanly_on_empty_stdin() {
    let fixture = Fixture::new();
    let data = fixture.0.join("data");
    let result = Command::new(env!("CARGO_BIN_EXE_alolite-mcp"))
        .args(["--data-dir", data.to_str().unwrap()])
        .env_remove("HOME")
        .env_remove("LOCALAPPDATA")
        .env_remove("APPDATA")
        .current_dir(&fixture.0)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
