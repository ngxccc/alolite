use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::fs_ops::{prepare, write_private_atomic, NEXT_FILE};
use super::resolve::{resolve, StorageEnv, TargetPlatform};
#[cfg(unix)]
use super::sanitize::{resolve_core_ipc_socket_file, MAX_UNIX_SOCKET_PATH_BYTES};
use super::AppPaths;

fn fixture() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "alolite-storage-test-{}-{}",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&path).unwrap();
    path
}

fn env_for<'a>(
    platform: TargetPlatform,
    cwd: &'a Path,
    executable: &'a Path,
    home: Option<&'a Path>,
) -> StorageEnv<'a> {
    StorageEnv {
        platform,
        cwd,
        executable,
        home,
        xdg_data_home: None,
        local_app_data: None,
        app_data: None,
    }
}

#[test]
fn resolves_bundle_cli_and_explicit_paths() {
    let cwd = Path::new("/work");
    let exe = Path::new("/Applications/Zalo.app/Contents/MacOS/alolite");
    assert_eq!(
        resolve(
            &[],
            &env_for(
                TargetPlatform::MacOs,
                cwd,
                exe,
                Some(Path::new("/Users/fixture"))
            ),
        )
        .unwrap(),
        (
            PathBuf::from("/Users/fixture/Library/Application Support/alolite"),
            true
        )
    );
    assert_eq!(
        resolve(
            &[],
            &env_for(TargetPlatform::MacOs, cwd, Path::new("/bin/alolite"), None),
        )
        .unwrap(),
        (cwd.to_path_buf(), false)
    );
    assert_eq!(
        resolve(&[], &env_for(TargetPlatform::Linux, cwd, exe, None)).unwrap(),
        (cwd.to_path_buf(), false)
    );
    assert_eq!(
        resolve(
            &[],
            &env_for(
                TargetPlatform::Linux,
                cwd,
                exe,
                Some(Path::new("/home/fixture"))
            ),
        )
        .unwrap(),
        (PathBuf::from("/home/fixture/.local/share/alolite"), true)
    );
    assert_eq!(
        resolve(
            &["--data-dir".into(), "fixture".into()],
            &env_for(TargetPlatform::MacOs, cwd, exe, None),
        )
        .unwrap(),
        (cwd.join("fixture"), true)
    );
    assert!(resolve(&[], &env_for(TargetPlatform::MacOs, cwd, exe, None)).is_err());
    assert!(resolve(
        &["--data-dir".into()],
        &env_for(TargetPlatform::MacOs, cwd, exe, None),
    )
    .is_err());
    assert!(resolve(
        &["--data-dir=".into()],
        &env_for(TargetPlatform::MacOs, cwd, exe, None),
    )
    .is_err());
    assert!(resolve(
        &["--data-dir=a".into(), "--data-dir=b".into()],
        &env_for(TargetPlatform::MacOs, cwd, exe, None),
    )
    .is_err());
    assert_eq!(
        resolve(
            &["--profile".into(), "acc_2".into()],
            &env_for(TargetPlatform::MacOs, cwd, Path::new("/bin/alolite"), None),
        )
        .unwrap(),
        (cwd.join("profiles").join("acc_2"), true)
    );
}

#[test]
fn windows_storage_prefers_local_appdata_then_appdata_then_cwd() {
    let cwd = Path::new(r"C:\Program Files\AloLite");
    let exe = Path::new(r"C:\Program Files\AloLite\alolite-desktop.exe");
    let local = Path::new(r"C:\Users\dev\AppData\Local");
    let roaming = Path::new(r"C:\Users\dev\AppData\Roaming");

    let mut env = env_for(TargetPlatform::Windows, cwd, exe, None);
    env.local_app_data = Some(local);
    env.app_data = Some(roaming);
    assert_eq!(resolve(&[], &env).unwrap(), (local.join("alolite"), true));
    assert_eq!(
        resolve(&["--profile".into(), "acc2".into()], &env).unwrap(),
        (local.join("alolite").join("profiles").join("acc2"), true)
    );
    let explicit = PathBuf::from(r"D:\AloLiteData");
    assert_eq!(
        resolve(
            &["--data-dir".into(), explicit.to_string_lossy().into_owned()],
            &env,
        )
        .unwrap(),
        (explicit, true)
    );

    env.local_app_data = None;
    assert_eq!(resolve(&[], &env).unwrap(), (roaming.join("alolite"), true));

    env.app_data = None;
    assert_eq!(resolve(&[], &env).unwrap(), (cwd.to_path_buf(), false));
}

#[test]
fn preparation_retains_existing_data_and_secures_directory() {
    let root = fixture();
    let path = root.join("storage");
    prepare(&path, true).unwrap();
    std::fs::write(path.join("session.json"), b"existing fixture").unwrap();
    prepare(&path, true).unwrap();
    assert_eq!(
        std::fs::read(path.join("session.json")).unwrap(),
        b"existing fixture"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 1);
    assert!(prepare(&path.join("session.json"), true).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn explicit_path_overrides_bundle_and_relative_home_is_rejected() {
    let cwd = Path::new("/work");
    let exe = Path::new("/Applications/Fixture.app/Contents/MacOS/alolite");
    assert_eq!(
        resolve(
            &["--data-dir=/fixture-data".into()],
            &env_for(TargetPlatform::MacOs, cwd, exe, None),
        )
        .unwrap(),
        (PathBuf::from("/fixture-data"), true)
    );
    assert!(resolve(
        &[],
        &env_for(
            TargetPlatform::MacOs,
            cwd,
            exe,
            Some(Path::new("relative-home"))
        ),
    )
    .is_err());
    assert_eq!(
        resolve(
            &[],
            &env_for(
                TargetPlatform::MacOs,
                cwd,
                Path::new("/Fixture.app/Contents/MacOS-extra/alolite"),
                None,
            ),
        )
        .unwrap(),
        (cwd.to_path_buf(), false)
    );
}

#[test]
fn legacy_preparation_keeps_existing_permissions_and_probe_files() {
    let root = fixture();
    let sentinel = root.join(format!(
        ".storage-probe-{}-{}",
        std::process::id(),
        NEXT_FILE.load(Ordering::Relaxed)
    ));
    std::fs::write(&sentinel, b"retained fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    prepare(&root, false).unwrap();
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"retained fixture");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn spaced_storage_option_rejects_flags_but_explicit_dash_paths_are_valid() {
    let cwd = Path::new("/work");
    let exe = Path::new("/bin/alolite");
    for flag in ["-d", "-v", "-V", "--logout"] {
        assert!(
            resolve(
                &["--data-dir".into(), flag.into()],
                &env_for(TargetPlatform::MacOs, cwd, exe, None),
            )
            .is_err(),
            "accepted {flag}"
        );
    }
    for args in [
        vec!["--data-dir=-d".into()],
        vec!["--data-dir".into(), "./-d".into()],
    ] {
        let (path, private) =
            resolve(&args, &env_for(TargetPlatform::MacOs, cwd, exe, None)).unwrap();
        assert_eq!(path, cwd.join("-d"));
        assert!(private);
    }
}

#[test]
fn atomic_write_is_private_and_failed_replace_retains_destination() {
    let root = fixture();
    let path = root.join("session.json");
    write_private_atomic(&path, b"first fixture").unwrap();
    write_private_atomic(&path, b"second fixture").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"second fixture");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let occupied = root.join("occupied");
    std::fs::create_dir(&occupied).unwrap();
    std::fs::write(occupied.join("keep"), b"retained").unwrap();
    assert!(write_private_atomic(&occupied, b"replacement").is_err());
    assert_eq!(std::fs::read(occupied.join("keep")).unwrap(), b"retained");
    assert!(write_private_atomic(&root.join("missing/session.json"), b"fixture").is_err());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn rendered_media_cache_file_sanitizes_untrusted_keys() {
    let paths = AppPaths::new("/tmp/alolite-test");
    let root = paths.rendered_media_cache_dir();
    assert_eq!(
        paths.rendered_media_cache_file("ava_12345"),
        root.join("ava_12345.png")
    );
    assert_eq!(
        paths.rendered_media_cache_file("stk-99_01"),
        root.join("stk-99_01.png")
    );
    for dangerous in [
        "",
        ".hidden",
        "..",
        "../evil",
        "a/b",
        r"a\b",
        "/etc/passwd",
        "CON",
        "nul",
        "COM1",
        &"a".repeat(97),
    ] {
        let resolved = paths.rendered_media_cache_file(dangerous);
        assert_eq!(
            resolved.parent(),
            Some(root.as_path()),
            "key {dangerous:?} escaped rendered_media_cache_dir"
        );
        let name = resolved.file_name().unwrap().to_str().unwrap();
        assert!(
            name.starts_with("h_") && name.ends_with(".png"),
            "expected hashed stem for {dangerous:?}, got {name}"
        );
    }
}

#[test]
fn ensure_rendered_media_cache_dir_creates_private_dir() {
    let dir = fixture();
    let media_dir = AppPaths::new(&dir)
        .ensure_rendered_media_cache_dir()
        .unwrap();
    assert!(media_dir.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&media_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn core_ipc_socket_prefers_xdg_runtime_or_private_dirs_and_never_uses_tmp() {
    let short_data = Path::new("/home/alice/.local/share/alolite");
    let long_data = PathBuf::from(format!("/home/alice/{}", "a".repeat(120)));

    // Prefers $XDG_RUNTIME_DIR/alolite/<hash>/s.sock when set.
    let sock_xdg = resolve_core_ipc_socket_file(
        short_data,
        Some(Path::new("/run/user/1000")),
        None,
        Some(Path::new("/home/alice")),
    );
    assert!(sock_xdg.starts_with("/run/user/1000/alolite"));
    assert!(sock_xdg.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES);

    // Falls back to private data_dir/run/core-ipc.sock when XDG_RUNTIME_DIR is unset.
    let sock_data =
        resolve_core_ipc_socket_file(short_data, None, None, Some(Path::new("/home/alice")));
    assert_eq!(sock_data, short_data.join("run").join("core-ipc.sock"));

    // Falls back to user cache/home (never /tmp) when data_dir exceeds sun_path.
    let sock_cache = resolve_core_ipc_socket_file(
        &long_data,
        None,
        Some(Path::new("/home/alice/.cache")),
        Some(Path::new("/home/alice")),
    );
    assert!(sock_cache.starts_with("/home/alice/.cache/alolite"));
    assert!(sock_cache.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES);
    assert!(!sock_cache.starts_with(std::env::temp_dir()));

    let sock_home =
        resolve_core_ipc_socket_file(&long_data, None, None, Some(Path::new("/home/alice")));
    assert!(sock_home.starts_with("/home/alice/.cache/alolite"));
    assert!(sock_home.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES);
    assert!(!sock_home.starts_with(std::env::temp_dir()));
}
