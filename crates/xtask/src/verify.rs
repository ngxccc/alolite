use std::fs;
use std::path::Path;
use std::process::Command;

use crate::builder::{command_exists, run_capture, run_checked, BuildContext, CpuProfile};
use crate::linux::{
    appimage_filename, deb_filename, rpm_filename, tarball_dir_name, tarball_filename,
    PackageFormat,
};

pub fn run_verify(ctx: &BuildContext, format: PackageFormat) -> Result<(), String> {
    verify_desktop_entry(&ctx.root.join("packaging/linux/alolite.desktop"))?;
    verify_metainfo(
        &ctx.root
            .join("packaging/linux/io.github.ngxccc.alolite.metainfo.xml"),
    )?;

    match format {
        PackageFormat::All => {
            verify_deb(
                &ctx.dist_dir.join(deb_filename(&ctx.version, ctx.profile)),
                &ctx.version,
            )?;
            let rpm_path = ctx.dist_dir.join(rpm_filename(&ctx.version, ctx.profile));
            if rpm_path.is_file() {
                verify_rpm(&rpm_path)?;
            } else if !command_exists("rpmbuild") {
                println!("Skipping .rpm verification (rpmbuild not installed)");
            } else {
                return Err(format!(
                    "expected RPM package missing: {}",
                    rpm_path.display()
                ));
            }
            verify_appimage(
                &ctx.dist_dir
                    .join(appimage_filename(&ctx.version, ctx.profile)),
            )?;
            verify_tarball(
                &ctx.dist_dir
                    .join(tarball_filename(&ctx.version, ctx.profile)),
                &ctx.version,
                ctx.profile,
            )?;
        }
        PackageFormat::Deb => {
            verify_deb(
                &ctx.dist_dir.join(deb_filename(&ctx.version, ctx.profile)),
                &ctx.version,
            )?;
        }
        PackageFormat::Rpm => {
            verify_rpm(&ctx.dist_dir.join(rpm_filename(&ctx.version, ctx.profile)))?;
        }
        PackageFormat::AppImage => {
            verify_appimage(
                &ctx.dist_dir
                    .join(appimage_filename(&ctx.version, ctx.profile)),
            )?;
        }
        PackageFormat::Tarball => {
            verify_tarball(
                &ctx.dist_dir
                    .join(tarball_filename(&ctx.version, ctx.profile)),
                &ctx.version,
                ctx.profile,
            )?;
        }
    }

    println!("=== Linux package verification passed ===");
    Ok(())
}

pub fn verify_desktop_entry(path: &Path) -> Result<(), String> {
    let content = fs::read_to_string(path)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    for required in [
        "[Desktop Entry]",
        "Type=Application",
        "Name=AloLite",
        "Exec=alolite-desktop",
        "Icon=alolite",
        "Categories=",
    ] {
        if !content.contains(required) {
            return Err(format!(
                "desktop entry {} missing required line `{required}`",
                path.display()
            ));
        }
    }

    if command_exists("desktop-file-validate") {
        run_checked(
            Command::new("desktop-file-validate").arg(path),
            "desktop-file-validate",
        )?;
    }

    Ok(())
}

pub fn verify_metainfo(path: &Path) -> Result<(), String> {
    let content = fs::read_to_string(path)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    for required in [
        "<id>io.github.ngxccc.alolite</id>",
        "<launchable type=\"desktop-id\">alolite.desktop</launchable>",
        "<binary>alolite-desktop</binary>",
    ] {
        if !content.contains(required) {
            return Err(format!(
                "AppStream metainfo {} missing `{required}`",
                path.display()
            ));
        }
    }

    if command_exists("appstreamcli") {
        run_checked(
            Command::new("appstreamcli")
                .args(["validate", "--no-net"])
                .arg(path),
            "appstreamcli validate --no-net",
        )?;
    }

    Ok(())
}

pub fn verify_tarball(path: &Path, version: &str, profile: CpuProfile) -> Result<(), String> {
    ensure_non_empty_file(path)?;
    let output = run_capture(Command::new("tar").arg("-tzf").arg(path), "tar -tzf")?;
    let listing = String::from_utf8_lossy(&output.stdout);
    let prefix = tarball_dir_name(version, profile);

    for entry in [
        "alolite-mcp",
        "alolite-desktop",
        "install.sh",
        "uninstall.sh",
        "alolite.desktop",
        "io.github.ngxccc.alolite.metainfo.xml",
        "alolite.png",
        "README.md",
        "LICENSE",
    ] {
        let expected = format!("{prefix}/{entry}");
        if !listing.lines().any(|line| line.trim() == expected) {
            return Err(format!(
                "tarball {} missing expected entry `{expected}`",
                path.display()
            ));
        }
    }
    println!("Verified tarball: {}", path.display());
    Ok(())
}

pub fn verify_deb(path: &Path, version: &str) -> Result<(), String> {
    ensure_non_empty_file(path)?;
    if !command_exists("dpkg-deb") {
        return Err("dpkg-deb not found for .deb verification".to_owned());
    }

    let meta_out = run_capture(
        Command::new("dpkg-deb").args(["-f"]).arg(path).args([
            "Package",
            "Version",
            "Architecture",
        ]),
        "dpkg-deb -f",
    )?;
    let meta = String::from_utf8_lossy(&meta_out.stdout);
    for expected in [
        "Package: alolite".to_owned(),
        format!("Version: {version}"),
        "Architecture: amd64".to_owned(),
    ] {
        if !meta.lines().any(|line| line.trim() == expected) {
            return Err(format!(
                ".deb {} control metadata missing `{expected}`",
                path.display()
            ));
        }
    }

    let list_out = run_capture(Command::new("dpkg-deb").arg("-c").arg(path), "dpkg-deb -c")?;
    let listing = String::from_utf8_lossy(&list_out.stdout);
    for expected_path in [
        "./usr/bin/alolite-mcp",
        "./usr/bin/alolite-desktop",
        "./usr/share/applications/alolite.desktop",
        "./usr/share/icons/hicolor/256x256/apps/alolite.png",
        "./usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml",
    ] {
        if !listing.contains(expected_path) {
            return Err(format!(
                ".deb {} missing payload file `{expected_path}`",
                path.display()
            ));
        }
    }
    println!("Verified .deb: {}", path.display());
    Ok(())
}

pub fn verify_rpm(path: &Path) -> Result<(), String> {
    ensure_non_empty_file(path)?;
    if command_exists("rpm") {
        let list_out = run_capture(Command::new("rpm").args(["-qpl"]).arg(path), "rpm -qpl")?;
        let listing = String::from_utf8_lossy(&list_out.stdout);
        for expected_path in [
            "/usr/bin/alolite-mcp",
            "/usr/bin/alolite-desktop",
            "/usr/share/applications/alolite.desktop",
            "/usr/share/icons/hicolor/256x256/apps/alolite.png",
            "/usr/share/metainfo/io.github.ngxccc.alolite.metainfo.xml",
        ] {
            if !listing.lines().any(|line| line.trim() == expected_path) {
                return Err(format!(
                    ".rpm {} missing payload file `{expected_path}`",
                    path.display()
                ));
            }
        }
    }
    println!("Verified .rpm: {}", path.display());
    Ok(())
}

pub fn verify_appimage(path: &Path) -> Result<(), String> {
    ensure_non_empty_file(path)?;
    let bytes =
        fs::read(path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    if bytes.get(0..4) != Some(b"\x7fELF") {
        return Err(format!(
            "AppImage {} does not start with ELF magic header",
            path.display()
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path)
            .map_err(|err| format!("failed to stat {}: {err}", path.display()))?
            .permissions()
            .mode();
        if mode & 0o111 == 0 {
            return Err(format!("AppImage {} is not executable", path.display()));
        }
    }

    println!("Verified AppImage: {}", path.display());
    Ok(())
}

fn ensure_non_empty_file(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path)
        .map_err(|err| format!("expected package missing at {}: {err}", path.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(format!(
            "package {} is empty or not a regular file",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::{workspace_root, TempDir};
    use crate::linux::{package_deb, package_tarball};

    #[test]
    fn validates_repo_desktop_and_metainfo_files() -> Result<(), String> {
        let root = workspace_root()?;
        verify_desktop_entry(&root.join("packaging/linux/alolite.desktop"))?;
        verify_metainfo(&root.join("packaging/linux/io.github.ngxccc.alolite.metainfo.xml"))?;
        Ok(())
    }

    #[test]
    fn packages_and_verifies_tarball_and_deb_with_stub_binaries() -> Result<(), String> {
        let root = workspace_root()?;
        let temp = TempDir::new("alolite-xtask-test")?;
        let target_release = temp.path().join("release");
        let dist_dir = temp.path().join("dist");
        fs::create_dir_all(&target_release)
            .map_err(|err| format!("failed to create stub release dir: {err}"))?;
        fs::write(
            target_release.join("alolite-desktop"),
            b"\x7fELFstub-desktop",
        )
        .map_err(|err| format!("failed to write stub desktop: {err}"))?;

        for profile in [
            CpuProfile::Default,
            CpuProfile::LegacyV2,
            CpuProfile::ModernV3,
        ] {
            let ctx = BuildContext {
                root: root.clone(),
                dist_dir: dist_dir.clone(),
                version: "0.0.0-test".to_owned(),
                profile,
                target_release_dir: target_release.clone(),
            };

            let tarball = package_tarball(&ctx)?;
            verify_tarball(&tarball, &ctx.version, profile)?;

            if command_exists("dpkg-deb") {
                let deb = package_deb(&ctx)?;
                verify_deb(&deb, &ctx.version)?;
            }
        }

        Ok(())
    }

    #[test]
    fn cpu_profile_parsing_and_rustflags_merge() -> Result<(), String> {
        use crate::builder::merge_rustflags;

        assert_eq!(CpuProfile::parse("default")?, CpuProfile::Default);
        assert_eq!(CpuProfile::parse("x86-64-v2")?, CpuProfile::LegacyV2);
        assert_eq!(CpuProfile::parse("release-legacy")?, CpuProfile::LegacyV2);
        assert_eq!(CpuProfile::parse("x86-64-v3")?, CpuProfile::ModernV3);
        assert_eq!(CpuProfile::parse("release-v3")?, CpuProfile::ModernV3);
        assert!(CpuProfile::parse("invalid").is_err());

        assert_eq!(
            merge_rustflags(Some("-D warnings"), CpuProfile::ModernV3.rustflags_cpu()).as_deref(),
            Some("-D warnings -C target-cpu=x86-64-v3")
        );
        assert_eq!(
            merge_rustflags(None, CpuProfile::LegacyV2.rustflags_cpu()).as_deref(),
            Some("-C target-cpu=x86-64-v2")
        );
        assert_eq!(
            tarball_filename("1.2.3", CpuProfile::LegacyV2),
            "alolite-1.2.3-linux-x86_64-v2.tar.gz"
        );
        assert_eq!(
            deb_filename("1.2.3", CpuProfile::ModernV3),
            "alolite_1.2.3_amd64-v3.deb"
        );
        assert_eq!(
            appimage_filename("1.2.3", CpuProfile::ModernV3),
            "alolite-1.2.3-x86_64-v3.AppImage"
        );
        Ok(())
    }
}
