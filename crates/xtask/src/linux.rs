use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::builder::{
    command_exists, copy_file, ensure_release_binaries, run_checked, set_executable, BuildContext,
    CpuProfile, TempDir,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageFormat {
    All,
    Deb,
    Rpm,
    AppImage,
    Tarball,
}

impl PackageFormat {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "all" => Ok(Self::All),
            "deb" => Ok(Self::Deb),
            "rpm" => Ok(Self::Rpm),
            "appimage" => Ok(Self::AppImage),
            "tarball" | "tar.gz" => Ok(Self::Tarball),
            other => Err(format!(
                "unknown format `{other}` (expected one of: all, deb, rpm, appimage, tarball)"
            )),
        }
    }
}

pub fn run_package(
    ctx: &BuildContext,
    format: PackageFormat,
    skip_build: bool,
) -> Result<(), String> {
    if !skip_build {
        let force_build = format == PackageFormat::All;
        ensure_release_binaries(ctx, force_build)?;
    }

    fs::create_dir_all(&ctx.dist_dir)
        .map_err(|err| format!("failed to create {}: {err}", ctx.dist_dir.display()))?;

    match format {
        PackageFormat::All => {
            println!("=== [1/4] Packaging .deb ===");
            package_deb(ctx)?;

            println!("=== [2/4] Packaging .rpm ===");
            if command_exists("rpmbuild") {
                package_rpm(ctx)?;
            } else {
                println!("rpmbuild not found, skipping .rpm");
            }

            println!("=== [3/4] Packaging .AppImage ===");
            package_appimage(ctx)?;

            println!("=== [4/4] Packaging .tar.gz ===");
            package_tarball(ctx)?;
        }
        PackageFormat::Deb => {
            package_deb(ctx)?;
        }
        PackageFormat::Rpm => {
            package_rpm(ctx)?;
        }
        PackageFormat::AppImage => {
            package_appimage(ctx)?;
        }
        PackageFormat::Tarball => {
            package_tarball(ctx)?;
        }
    }

    Ok(())
}

pub fn tarball_dir_name(version: &str, profile: CpuProfile) -> String {
    let suffix = profile.artifact_suffix();
    format!("alolite-{version}-linux-x86_64{suffix}")
}

pub fn tarball_filename(version: &str, profile: CpuProfile) -> String {
    format!("{}.tar.gz", tarball_dir_name(version, profile))
}

pub fn deb_filename(version: &str, profile: CpuProfile) -> String {
    let suffix = profile.artifact_suffix();
    format!("alolite_{version}_amd64{suffix}.deb")
}

pub fn rpm_filename(version: &str, profile: CpuProfile) -> String {
    let suffix = profile.artifact_suffix();
    format!("alolite-{version}-1.x86_64{suffix}.rpm")
}

pub fn appimage_filename(version: &str, profile: CpuProfile) -> String {
    let suffix = profile.artifact_suffix();
    format!("alolite-{version}-x86_64{suffix}.AppImage")
}

pub fn render_deb_control(version: &str) -> String {
    format!(
        "Package: alolite\n\
Version: {version}\n\
Section: net\n\
Priority: optional\n\
Architecture: amd64\n\
Depends: libc6 (>= 2.38), libgtk-3-0, libwebkit2gtk-4.1-0, libsoup-3.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-libav\n\
Recommends: zenity, xclip, wl-clipboard, fonts-noto-core, gstreamer1.0-plugins-bad\n\
Maintainer: ngxc <ngxc.dev@gmail.com>\n\
Description: Lightweight native desktop messaging client written in Rust + Tauri\n"
    )
}

pub fn render_rpm_spec(version: &str, root: &Path, desktop_bin: &Path) -> String {
    let desktop = root.join("packaging/linux/alolite.desktop");
    let icon = root.join("assets/app_icon.png");
    let metainfo = root.join("packaging/linux/io.github.ngxccc.alolite.metainfo.xml");

    format!(
        "%define _binary_payload w19.zstdio\n\
Name:           alolite\n\
Version:        {version}\n\
Release:        1\n\
Summary:        Lightweight native messaging client in Rust + Tauri\n\
License:        Proprietary (Source-Available)\n\
URL:            https://github.com/ngxccc/alolite\n\
BuildArch:      x86_64\n\
AutoReqProv:    no\n\
Requires:       gtk3, webkit2gtk4.1, libsoup3, gstreamer1-plugins-base, gstreamer1-plugins-good\n\
Recommends:     gstreamer1-plugins-bad-free, gstreamer1-libav\n\
%description\n\
Lightweight native desktop messaging client written in Rust + Tauri.\n\
\n\
%install\n\
mkdir -p %{{buildroot}}/usr/bin\n\
mkdir -p %{{buildroot}}/usr/share/applications\n\
mkdir -p %{{buildroot}}/usr/share/icons/hicolor/256x256/apps\n\
mkdir -p %{{buildroot}}/usr/share/metainfo\n\
install -m 755 \"{}\" %{{buildroot}}/usr/bin/alolite-desktop\n\
ln -sf alolite-desktop %{{buildroot}}/usr/bin/alolite-mcp\n\
install -m 644 \"{}\" %{{buildroot}}/usr/share/applications/alolite.desktop\n\
install -m 644 \"{}\" %{{buildroot}}/usr/share/icons/hicolor/256x256/apps/alolite.png\n\
install -m 644 \"{}\" %{{buildroot}}/usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml\n\
\n\
%files\n\
/usr/bin/alolite-mcp\n\
/usr/bin/alolite-desktop\n\
/usr/share/applications/alolite.desktop\n\
/usr/share/icons/hicolor/256x256/apps/alolite.png\n\
/usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml\n",
        desktop_bin.display(),
        desktop.display(),
        icon.display(),
        metainfo.display(),
    )
}

pub fn render_apprun_script() -> &'static str {
    "#!/bin/sh\n\
HERE=\"$(dirname \"$(readlink -f \"${0}\")\")\"\n\
export APPDIR=\"${HERE}\"\n\
export PATH=\"${HERE}/usr/bin:${PATH}\"\n\
export LD_LIBRARY_PATH=\"${HERE}/usr/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}\"\n\
if [ -d \"${HERE}/apprun-hooks\" ]; then\n\
  for hook in \"${HERE}/apprun-hooks/\"*.sh; do\n\
    if [ -f \"$hook\" ]; then\n\
      . \"$hook\"\n\
    fi\n\
  done\n\
fi\n\
cd \"${HERE}/usr\" || exit 1\n\
case \"$(basename \"${ARGV0:-$0}\")\" in\n\
  alolite-mcp*) exec \"${HERE}/usr/bin/alolite-mcp\" \"$@\" ;;\n\
  *) exec \"${HERE}/usr/bin/alolite-desktop\" \"$@\" ;;\n\
esac\n"
}

/// Rewrite compile-time `/usr/lib` (8 bytes) or `/usr/libexec` (12 bytes) prefixes in bundled
/// `libwebkit2gtk-4.1.so*` in-place so WebKit resolves helper processes relative to `$APPDIR/usr`.
pub fn patch_webkit_library_bytes(bytes: &mut [u8], use_libexec: bool) -> usize {
    let (needle, replacement): (&[u8], &[u8]) = if use_libexec {
        (b"/usr/libexec", b"././/libexec")
    } else {
        (b"/usr/lib", b"././/lib")
    };
    debug_assert_eq!(needle.len(), replacement.len());

    let mut count = 0usize;
    let len = needle.len();
    if bytes.len() < len {
        return 0;
    }

    let mut idx = 0usize;
    while idx + len <= bytes.len() {
        if bytes.get(idx..idx + len) == Some(needle) {
            if let Some(slot) = bytes.get_mut(idx..idx + len) {
                slot.copy_from_slice(replacement);
            }
            count += 1;
            idx += len;
        } else {
            idx += 1;
        }
    }
    count
}

pub fn package_tarball(ctx: &BuildContext) -> Result<PathBuf, String> {
    let stage_name = tarball_dir_name(&ctx.version, ctx.profile);
    let temp = TempDir::new("alolite-tarball")?;
    let stage_dir = temp.path().join(&stage_name);
    fs::create_dir_all(&stage_dir)
        .map_err(|err| format!("failed to create {}: {err}", stage_dir.display()))?;

    let mcp_dst = stage_dir.join("alolite-mcp");
    let desktop_dst = stage_dir.join("alolite-desktop");
    let install_dst = stage_dir.join("install.sh");
    let uninstall_dst = stage_dir.join("uninstall.sh");

    copy_file(&ctx.desktop_binary(), &desktop_dst)?;
    create_relative_symlink("alolite-desktop", &mcp_dst)?;
    copy_file(&ctx.root.join("packaging/linux/install.sh"), &install_dst)?;
    copy_file(
        &ctx.root.join("packaging/linux/uninstall.sh"),
        &uninstall_dst,
    )?;
    copy_file(
        &ctx.root.join("packaging/linux/alolite.desktop"),
        &stage_dir.join("alolite.desktop"),
    )?;
    copy_file(
        &ctx.root
            .join("packaging/linux/io.github.ngxccc.alolite.metainfo.xml"),
        &stage_dir.join("io.github.ngxccc.alolite.metainfo.xml"),
    )?;
    copy_file(
        &ctx.root.join("assets/app_icon.png"),
        &stage_dir.join("alolite.png"),
    )?;
    copy_file(&ctx.root.join("README.md"), &stage_dir.join("README.md"))?;
    copy_file(&ctx.root.join("LICENSE"), &stage_dir.join("LICENSE"))?;

    set_executable(&desktop_dst)?;
    set_executable(&install_dst)?;
    set_executable(&uninstall_dst)?;

    fs::create_dir_all(&ctx.dist_dir)
        .map_err(|err| format!("failed to create {}: {err}", ctx.dist_dir.display()))?;
    let out_path = ctx
        .dist_dir
        .join(tarball_filename(&ctx.version, ctx.profile));

    run_checked(
        Command::new("tar")
            .arg("-C")
            .arg(temp.path())
            .arg("-czf")
            .arg(&out_path)
            .arg(&stage_name),
        "tar -czf",
    )?;

    println!("Created: {}", out_path.display());
    Ok(out_path)
}

pub fn package_deb(ctx: &BuildContext) -> Result<PathBuf, String> {
    if !command_exists("dpkg-deb") {
        return Err("dpkg-deb not found on this system".to_owned());
    }

    let temp = TempDir::new("alolite-deb")?;
    let pkg_root = temp.path().join("pkg_deb");
    let debian_dir = pkg_root.join("DEBIAN");
    fs::create_dir_all(&debian_dir)
        .map_err(|err| format!("failed to create {}: {err}", debian_dir.display()))?;

    let mcp_dst = pkg_root.join("usr/bin/alolite-mcp");
    let desktop_dst = pkg_root.join("usr/bin/alolite-desktop");
    copy_file(&ctx.desktop_binary(), &desktop_dst)?;
    set_executable(&desktop_dst)?;
    create_relative_symlink("alolite-desktop", &mcp_dst)?;

    copy_file(
        &ctx.root.join("packaging/linux/alolite.desktop"),
        &pkg_root.join("usr/share/applications/alolite.desktop"),
    )?;
    copy_file(
        &ctx.root.join("assets/app_icon.png"),
        &pkg_root.join("usr/share/icons/hicolor/256x256/apps/alolite.png"),
    )?;
    copy_file(
        &ctx.root
            .join("packaging/linux/io.github.ngxccc.alolite.metainfo.xml"),
        &pkg_root.join("usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml"),
    )?;

    fs::write(debian_dir.join("control"), render_deb_control(&ctx.version))
        .map_err(|err| format!("failed to write DEBIAN/control: {err}"))?;

    fs::create_dir_all(&ctx.dist_dir)
        .map_err(|err| format!("failed to create {}: {err}", ctx.dist_dir.display()))?;
    let out_path = ctx.dist_dir.join(deb_filename(&ctx.version, ctx.profile));

    run_checked(
        Command::new("dpkg-deb")
            .args(["--build", "--root-owner-group", "-Zzstd", "-z19"])
            .arg(&pkg_root)
            .arg(&out_path),
        "dpkg-deb --build",
    )?;

    println!("Created: {}", out_path.display());
    Ok(out_path)
}

pub fn package_rpm(ctx: &BuildContext) -> Result<PathBuf, String> {
    if !command_exists("rpmbuild") {
        return Err("rpmbuild not found on this system".to_owned());
    }

    let temp = TempDir::new("alolite-rpm")?;
    let topdir = temp.path().join("rpmbuild");
    for sub in ["BUILD", "RPMS", "SOURCES", "SPECS", "SRPMS"] {
        fs::create_dir_all(topdir.join(sub))
            .map_err(|err| format!("failed to create rpmbuild/{sub}: {err}"))?;
    }

    let spec_path = topdir.join("SPECS/alolite.spec");
    let spec_contents = render_rpm_spec(&ctx.version, &ctx.root, &ctx.desktop_binary());
    fs::write(&spec_path, spec_contents)
        .map_err(|err| format!("failed to write {}: {err}", spec_path.display()))?;

    run_checked(
        Command::new("rpmbuild")
            .arg("--define")
            .arg(format!("_topdir {}", topdir.display()))
            .arg("-bb")
            .arg(&spec_path),
        "rpmbuild -bb",
    )?;

    let built_rpm = find_first_with_ext(&topdir.join("RPMS/x86_64"), "rpm")?
        .ok_or_else(|| "rpmbuild succeeded but produced no .rpm in RPMS/x86_64".to_owned())?;

    fs::create_dir_all(&ctx.dist_dir)
        .map_err(|err| format!("failed to create {}: {err}", ctx.dist_dir.display()))?;
    let out_path = ctx.dist_dir.join(rpm_filename(&ctx.version, ctx.profile));
    copy_file(&built_rpm, &out_path)?;

    println!("Created: {}", out_path.display());
    Ok(out_path)
}

pub fn package_appimage(ctx: &BuildContext) -> Result<PathBuf, String> {
    let temp = TempDir::new("alolite-appimage")?;
    let appdir = temp.path().join("AppDir");

    let mcp_dst = appdir.join("usr/bin/alolite-mcp");
    let desktop_dst = appdir.join("usr/bin/alolite-desktop");
    copy_file(&ctx.desktop_binary(), &desktop_dst)?;
    set_executable(&desktop_dst)?;
    create_relative_symlink("alolite-desktop", &mcp_dst)?;

    copy_file(
        &ctx.root.join("packaging/linux/alolite.desktop"),
        &appdir.join("usr/share/applications/alolite.desktop"),
    )?;
    copy_file(
        &ctx.root
            .join("packaging/linux/io.github.ngxccc.alolite.metainfo.xml"),
        &appdir.join("usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml"),
    )?;
    copy_file(
        &ctx.root.join("assets/app_icon.png"),
        &appdir.join("usr/share/icons/hicolor/256x256/apps/alolite.png"),
    )?;
    copy_file(
        &ctx.root.join("assets/app_icon.png"),
        &appdir.join("usr/share/icons/hicolor/256x256/apps/io.github.ngxccc.alolite.png"),
    )?;

    let tools_dir = resolve_private_tools_dir()?;
    let linuxdeploy_sha = env::var("ALOLITE_LINUXDEPLOY_SHA256").ok();
    let appimagetool_sha = env::var("ALOLITE_APPIMAGETOOL_SHA256").ok();
    let gtk_plugin_sha = env::var("ALOLITE_GTK_PLUGIN_SHA256").ok();

    let linuxdeploy = ensure_appimage_tool(
        &tools_dir,
        "linuxdeploy",
        "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage",
        linuxdeploy_sha.as_deref(),
    )?;
    let _gtk_plugin = ensure_appimage_tool(
        &tools_dir,
        "linuxdeploy-plugin-gtk.sh",
        "https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/7a3fbc31a9e5075073ff8790f26effbac5f84453/linuxdeploy-plugin-gtk.sh",
        gtk_plugin_sha.as_deref(),
    )?;
    let appimagetool = ensure_appimage_tool(
        &tools_dir,
        "appimagetool",
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage",
        appimagetool_sha.as_deref(),
    )?;

    let webkit_helper_dir = locate_webkit_helper_dir().ok_or_else(|| {
        "could not locate webkit2gtk-4.1 helper processes (WebKitWebProcess)".to_owned()
    })?;
    let relative_helper = webkit_helper_dir
        .strip_prefix("/")
        .unwrap_or(&webkit_helper_dir);
    let staged_helper_dir = appdir.join(relative_helper);
    copy_dir_recursive(&webkit_helper_dir, &staged_helper_dir)?;

    let current_path = env::var("PATH").unwrap_or_default();
    let augmented_path = format!("{}:{current_path}", tools_dir.display());
    let no_strip = env::var("NO_STRIP").unwrap_or_else(|_| "1".to_owned());

    let mut deploy_cmd = Command::new(&linuxdeploy);
    deploy_cmd
        .current_dir(&ctx.root)
        .env("PATH", &augmented_path)
        .env("APPIMAGE_EXTRACT_AND_RUN", "1")
        .env("DEPLOY_GTK_VERSION", "3")
        .env("NO_STRIP", &no_strip)
        .arg("--appdir")
        .arg(&appdir)
        .arg("--executable")
        .arg(&desktop_dst)
        .arg("--desktop-file")
        .arg(appdir.join("usr/share/applications/alolite.desktop"))
        .arg("--icon-file")
        .arg(ctx.root.join("assets/app_icon.png"))
        .arg("--icon-filename")
        .arg("alolite")
        .arg("--plugin")
        .arg("gtk");

    for helper in [
        "WebKitWebProcess",
        "WebKitNetworkProcess",
        "WebKitGPUProcess",
    ] {
        let helper_path = staged_helper_dir.join(helper);
        if helper_path.is_file() {
            deploy_cmd.arg("--deploy-deps-only").arg(helper_path);
        }
    }

    let injected_bundle = staged_helper_dir.join("injected-bundle/libwebkit2gtkinjectedbundle.so");
    if injected_bundle.is_file() {
        deploy_cmd.arg("--deploy-deps-only").arg(injected_bundle);
    }

    run_checked(&mut deploy_cmd, "linuxdeploy")?;

    let use_libexec = webkit_helper_dir.starts_with("/usr/libexec");
    let patched_libs = patch_bundled_webkit_libs(&appdir.join("usr/lib"), use_libexec)?;
    if patched_libs == 0 {
        return Err("libwebkit2gtk-4.1 was not bundled into AppDir/usr/lib".to_owned());
    }

    for required_helper in ["WebKitWebProcess", "WebKitNetworkProcess"] {
        if !staged_helper_dir.join(required_helper).is_file() {
            return Err(format!("{required_helper} missing from AppDir"));
        }
    }

    for stale in ["AppRun", "AppRun.wrapped"] {
        let path = appdir.join(stale);
        if path.exists() {
            fs::remove_file(&path)
                .map_err(|err| format!("failed to remove {}: {err}", path.display()))?;
        }
    }
    let apprun_path = appdir.join("AppRun");
    fs::write(&apprun_path, render_apprun_script())
        .map_err(|err| format!("failed to write AppRun: {err}"))?;
    set_executable(&apprun_path)?;

    fs::create_dir_all(&ctx.dist_dir)
        .map_err(|err| format!("failed to create {}: {err}", ctx.dist_dir.display()))?;
    let out_path = ctx
        .dist_dir
        .join(appimage_filename(&ctx.version, ctx.profile));

    let pruned_dirs = prune_appdir_bloat(&appdir)?;
    let (deduped_files, saved_bytes) = deduplicate_shared_libs(&appdir.join("usr/lib"))?;
    println!(
        "AppDir cleanup: pruned {pruned_dirs} doc dirs, deduplicated {deduped_files} shared libs ({:.1} MB saved uncompressed)",
        saved_bytes as f64 / 1_048_576.0
    );

    run_checked(
        Command::new(&appimagetool)
            .env("ARCH", "x86_64")
            .env("APPIMAGE_EXTRACT_AND_RUN", "1")
            .args([
                "--appimage-extract-and-run",
                "--comp",
                "zstd",
                "--mksquashfs-opt",
                "-Xcompression-level",
                "--mksquashfs-opt",
                "19",
            ])
            .arg(&appdir)
            .arg(&out_path),
        "appimagetool",
    )?;
    set_executable(&out_path)?;

    println!("Created: {}", out_path.display());
    Ok(out_path)
}

fn resolve_private_tools_dir() -> Result<PathBuf, String> {
    let base = env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(env::temp_dir);
    let dir = base.join("alolite-xtask").join("appimage-tools");
    fs::create_dir_all(&dir).map_err(|err| format!("failed to create {}: {err}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
            .map_err(|err| format!("failed to set 0700 on {}: {err}", dir.display()))?;
    }
    Ok(dir)
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid expected SHA-256 for {}", path.display()));
    }
    let output = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|err| format!("failed running sha256sum on {}: {err}", path.display()))?;
    if !output.status.success() {
        return Err(format!("sha256sum failed on {}", path.display()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let actual = stdout.split_whitespace().next().unwrap_or("");
    if !actual.eq_ignore_ascii_case(&expected) {
        #[allow(
            clippy::let_underscore_must_use,
            reason = "best-effort cleanup of mismatched downloaded tool"
        )]
        let _ = fs::remove_file(path);
        return Err(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ));
    }
    Ok(())
}

fn ensure_appimage_tool(
    tools_dir: &Path,
    name: &str,
    url: &str,
    expected_sha256: Option<&str>,
) -> Result<PathBuf, String> {
    if command_exists(name) {
        return Ok(PathBuf::from(name));
    }
    let dest = tools_dir.join(name);
    if !dest.is_file() {
        let Some(expected) = expected_sha256 else {
            return Err(format!(
                "{name} is not preinstalled and no SHA-256 pin was provided (set ALOLITE_*_SHA256 or install {name} in PATH)"
            ));
        };
        run_checked(
            Command::new("curl")
                .args(["--proto", "=https", "--tlsv1.2", "-fsSL", "-o"])
                .arg(&dest)
                .arg(url),
            &format!("curl {name}"),
        )?;
        verify_file_sha256(&dest, expected)?;
        set_executable(&dest)?;
    } else if let Some(expected) = expected_sha256 {
        verify_file_sha256(&dest, expected)?;
    }
    Ok(dest)
}

fn locate_webkit_helper_dir() -> Option<PathBuf> {
    for candidate in [
        "/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1",
        "/usr/lib/webkit2gtk-4.1",
        "/usr/libexec/webkit2gtk-4.1",
    ] {
        let dir = Path::new(candidate);
        if dir.is_dir() && dir.join("WebKitWebProcess").is_file() {
            return Some(dir.to_path_buf());
        }
    }
    None
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|err| format!("failed to create {}: {err}", dst.display()))?;
    let entries =
        fs::read_dir(src).map_err(|err| format!("failed to read dir {}: {err}", src.display()))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| format!("failed to read dir entry: {err}"))?;
        let file_type = entry
            .file_type()
            .map_err(|err| format!("failed to inspect {}: {err}", entry.path().display()))?;
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if file_type.is_symlink() {
            copy_symlink(&entry.path(), &target)?;
        } else {
            copy_file(&entry.path(), &target)?;
            let perms = entry
                .metadata()
                .map_err(|err| format!("failed to stat {}: {err}", entry.path().display()))?
                .permissions();
            fs::set_permissions(&target, perms).map_err(|err| {
                format!("failed to preserve perms on {}: {err}", target.display())
            })?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn copy_symlink(src: &Path, dst: &Path) -> Result<(), String> {
    let link_target = fs::read_link(src)
        .map_err(|err| format!("failed to read symlink {}: {err}", src.display()))?;
    if dst.symlink_metadata().is_ok() {
        fs::remove_file(dst)
            .map_err(|err| format!("failed to replace {}: {err}", dst.display()))?;
    }
    std::os::unix::fs::symlink(&link_target, dst)
        .map_err(|err| format!("failed to create symlink {}: {err}", dst.display()))
}

#[cfg(not(unix))]
fn copy_symlink(src: &Path, dst: &Path) -> Result<(), String> {
    copy_file(src, dst)
}

fn patch_bundled_webkit_libs(usr_lib_dir: &Path, use_libexec: bool) -> Result<usize, String> {
    if !usr_lib_dir.is_dir() {
        return Ok(0);
    }
    let mut patched_files = 0usize;
    let entries = fs::read_dir(usr_lib_dir)
        .map_err(|err| format!("failed to read {}: {err}", usr_lib_dir.display()))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| format!("failed to read entry: {err}"))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("libwebkit2gtk-4.1.so") {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|err| format!("failed to lstat {}: {err}", path.display()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }

        let mut bytes =
            fs::read(&path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        let orig_len = bytes.len();
        let _replacements = patch_webkit_library_bytes(&mut bytes, use_libexec);
        if bytes.len() != orig_len {
            return Err(format!(
                "binary patch changed size of {} ({orig_len} -> {})",
                path.display(),
                bytes.len()
            ));
        }
        fs::write(&path, &bytes)
            .map_err(|err| format!("failed to write patched {}: {err}", path.display()))?;
        patched_files += 1;
    }
    Ok(patched_files)
}

fn find_first_with_ext(dir: &Path, ext: &str) -> Result<Option<PathBuf>, String> {
    let entries =
        fs::read_dir(dir).map_err(|err| format!("failed to read {}: {err}", dir.display()))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| format!("failed to read entry: {err}"))?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some(ext) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[cfg(unix)]
fn create_relative_symlink(target_name: &str, link_path: &Path) -> Result<(), String> {
    if let Some(parent) = link_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create {}: {err}", parent.display()))?;
    }
    if link_path.symlink_metadata().is_ok() {
        fs::remove_file(link_path)
            .map_err(|err| format!("failed to replace {}: {err}", link_path.display()))?;
    }
    std::os::unix::fs::symlink(target_name, link_path)
        .map_err(|err| format!("failed to create symlink {}: {err}", link_path.display()))
}

#[cfg(not(unix))]
fn create_relative_symlink(target_name: &str, link_path: &Path) -> Result<(), String> {
    let target = link_path
        .parent()
        .map(|p| p.join(target_name))
        .unwrap_or_else(|| PathBuf::from(target_name));
    copy_file(&target, link_path)
}

/// Removes non-runtime documentation directories from an AppDir before SquashFS packing.
pub fn prune_appdir_bloat(appdir: &Path) -> Result<usize, String> {
    let mut removed = 0usize;
    for rel in [
        "usr/share/doc",
        "usr/share/man",
        "usr/share/gtk-doc",
        "usr/share/info",
    ] {
        let dir = appdir.join(rel);
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .map_err(|err| format!("failed to remove {}: {err}", dir.display()))?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Replaces identical regular `.so*` files in `usr_lib_dir` with relative symlinks pointing
/// to the longest versioned filename in each identical-content group (e.g. `libfoo.so` and
/// `libfoo.so.1` -> `libfoo.so.1.2.3`).
pub fn deduplicate_shared_libs(usr_lib_dir: &Path) -> Result<(usize, u64), String> {
    if !usr_lib_dir.is_dir() {
        return Ok((0, 0));
    }

    let mut by_size: BTreeMap<u64, Vec<PathBuf>> = BTreeMap::new();
    let entries = fs::read_dir(usr_lib_dir)
        .map_err(|err| format!("failed to read {}: {err}", usr_lib_dir.display()))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| format!("failed to read entry: {err}"))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.contains(".so") {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|err| format!("failed to lstat {}: {err}", path.display()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        by_size.entry(meta.len()).or_default().push(path);
    }

    let mut deduped = 0usize;
    let mut saved_bytes = 0u64;

    for (size, mut paths) in by_size {
        if paths.len() < 2 {
            continue;
        }
        // Sort longest filename first (tie-break lexicographically) so the most specific
        // versioned SONAME (e.g. librsvg-2.so.2.50.0) is chosen as the canonical file.
        paths.sort_by(|a, b| {
            let len_a = a.file_name().map(|n| n.len()).unwrap_or(0);
            let len_b = b.file_name().map(|n| n.len()).unwrap_or(0);
            len_b.cmp(&len_a).then_with(|| a.cmp(b))
        });

        let mut canonicals: Vec<(String, Vec<u8>)> = Vec::new();
        for path in paths {
            let bytes = fs::read(&path)
                .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
            if let Some((canon_name, _)) = canonicals.iter().find(|(_, c_bytes)| *c_bytes == bytes)
            {
                create_relative_symlink(canon_name, &path)?;
                deduped += 1;
                saved_bytes += size;
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                canonicals.push((name.to_owned(), bytes));
            }
        }
    }

    Ok((deduped, saved_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_deb_control_with_version_and_required_fields() {
        let control = render_deb_control("0.6.0");
        assert!(control.contains("Package: alolite\n"));
        assert!(control.contains("Version: 0.6.0\n"));
        assert!(control.contains("Architecture: amd64\n"));
        assert!(control.contains("libwebkit2gtk-4.1-0"));
    }

    #[test]
    fn renders_rpm_spec_with_expected_installed_files() {
        let spec = render_rpm_spec(
            "0.6.0",
            Path::new("/repo"),
            Path::new("/repo/target/release/alolite-desktop"),
        );
        assert!(spec.contains("Version:        0.6.0\n"));
        assert!(spec.contains("ln -sf alolite-desktop %{buildroot}/usr/bin/alolite-mcp\n"));
        assert!(spec.contains("/usr/bin/alolite-mcp\n"));
        assert!(spec.contains("/usr/bin/alolite-desktop\n"));
        assert!(spec.contains("/usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml\n"));
    }

    #[test]
    fn prunes_appdir_doc_directories() -> Result<(), String> {
        let temp = TempDir::new("alolite-prune-test")?;
        let appdir = temp.path();
        fs::create_dir_all(appdir.join("usr/share/doc/pkg"))
            .map_err(|err| format!("mkdir failed: {err}"))?;
        fs::create_dir_all(appdir.join("usr/share/man/man1"))
            .map_err(|err| format!("mkdir failed: {err}"))?;
        fs::create_dir_all(appdir.join("usr/share/icons"))
            .map_err(|err| format!("mkdir failed: {err}"))?;
        fs::write(appdir.join("usr/share/doc/pkg/README"), b"doc")
            .map_err(|err| format!("write failed: {err}"))?;

        let removed = prune_appdir_bloat(appdir)?;
        assert_eq!(removed, 2);
        assert!(!appdir.join("usr/share/doc").exists());
        assert!(!appdir.join("usr/share/man").exists());
        assert!(appdir.join("usr/share/icons").is_dir());
        Ok(())
    }

    #[test]
    fn deduplicates_identical_shared_libs_into_relative_symlinks() -> Result<(), String> {
        let temp = TempDir::new("alolite-dedup-test")?;
        let lib_dir = temp.path();
        let payload = b"ELF-SHARED-LIB-PAYLOAD";
        fs::write(lib_dir.join("librsvg-2.so.2.50.0"), payload)
            .map_err(|err| format!("write failed: {err}"))?;
        fs::write(lib_dir.join("librsvg-2.so.2"), payload)
            .map_err(|err| format!("write failed: {err}"))?;
        fs::write(lib_dir.join("librsvg-2.so"), payload)
            .map_err(|err| format!("write failed: {err}"))?;
        fs::write(lib_dir.join("libother.so.1"), b"DIFFERENT-LIB-PAYLOAD!")
            .map_err(|err| format!("write failed: {err}"))?;

        let (deduped, saved) = deduplicate_shared_libs(lib_dir)?;
        assert_eq!(deduped, 2);
        assert_eq!(saved, (payload.len() as u64) * 2);

        let canonical_meta = fs::symlink_metadata(lib_dir.join("librsvg-2.so.2.50.0"))
            .map_err(|err| format!("lstat failed: {err}"))?;
        assert!(canonical_meta.is_file());

        #[cfg(unix)]
        {
            assert_eq!(
                fs::read_link(lib_dir.join("librsvg-2.so.2"))
                    .map_err(|err| format!("read_link failed: {err}"))?,
                Path::new("librsvg-2.so.2.50.0")
            );
            assert_eq!(
                fs::read_link(lib_dir.join("librsvg-2.so"))
                    .map_err(|err| format!("read_link failed: {err}"))?,
                Path::new("librsvg-2.so.2.50.0")
            );
        }

        let other_meta = fs::symlink_metadata(lib_dir.join("libother.so.1"))
            .map_err(|err| format!("lstat failed: {err}"))?;
        assert!(other_meta.is_file());
        Ok(())
    }

    #[test]
    fn patches_webkit_usr_lib_paths_preserving_length() {
        let mut buf =
            b"\x00prefix/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1\x00/usr/lib/foo\x00".to_vec();
        let orig_len = buf.len();
        let count = patch_webkit_library_bytes(&mut buf, false);
        assert_eq!(count, 2);
        assert_eq!(buf.len(), orig_len);
        assert_eq!(
            buf.as_slice(),
            b"\x00prefix././/lib/x86_64-linux-gnu/webkit2gtk-4.1\x00././/lib/foo\x00"
        );
    }

    #[test]
    fn patches_webkit_usr_libexec_paths_preserving_length() {
        let mut buf = b"\x00/usr/libexec/webkit2gtk-4.1/WebKitWebProcess\x00".to_vec();
        let orig_len = buf.len();
        let count = patch_webkit_library_bytes(&mut buf, true);
        assert_eq!(count, 1);
        assert_eq!(buf.len(), orig_len);
        assert_eq!(
            buf.as_slice(),
            b"\x00././/libexec/webkit2gtk-4.1/WebKitWebProcess\x00"
        );
    }
}
