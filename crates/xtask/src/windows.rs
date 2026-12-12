use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::builder::{copy_file, run_checked, BuildContext};

const LIBCRYPTO_DLL_NAME: &str = "libcrypto-3-x64.dll";

struct CleanupDir {
    path: PathBuf,
}

impl Drop for CleanupDir {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                eprintln!(
                    "warning: failed to clean up staged dir {}: {err}",
                    self.path.display()
                );
            }
        }
    }
}

pub fn windows_installer_filename(version: &str) -> String {
    format!("alolite-{version}-setup-windows-x86_64.exe")
}

pub fn render_tauri_windows_override() -> &'static str {
    "{\n  \"build\": {\n    \"beforeBuildCommand\": \"\"\n  },\n  \"bundle\": {\n    \"resources\": {\n      \"../../packaging/windows/staged-dlls/libcrypto-3-x64.dll\": \"./\"\n    }\n  }\n}\n"
}

pub fn run_package_windows(ctx: &BuildContext, skip_build: bool) -> Result<PathBuf, String> {
    if !skip_build {
        println!(
            "=== [1/3] Building frontend for AloLite v{} ===",
            ctx.version
        );
        run_checked(
            Command::new("bun")
                .args(["install", "--frozen-lockfile", "--ignore-scripts"])
                .current_dir(&ctx.root),
            "bun install --frozen-lockfile --ignore-scripts",
        )?;
        run_checked(
            Command::new("bun")
                .args(["run", "build"])
                .current_dir(ctx.root.join("apps/desktop")),
            "bun run build (apps/desktop)",
        )?;
    }

    println!("=== [2/3] Building Windows NSIS installer ===");
    let crypto_dll = locate_libcrypto_dll()?;
    let staged_dir = ctx.root.join("packaging/windows/staged-dlls");
    fs::create_dir_all(&staged_dir)
        .map_err(|err| format!("failed to create {}: {err}", staged_dir.display()))?;
    let _cleanup = CleanupDir {
        path: staged_dir.clone(),
    };

    copy_file(&crypto_dll, &staged_dir.join(LIBCRYPTO_DLL_NAME))?;
    let tauri_override = staged_dir.join("tauri.windows.conf.json");
    fs::write(&tauri_override, render_tauri_windows_override())
        .map_err(|err| format!("failed to write {}: {err}", tauri_override.display()))?;

    run_checked(
        Command::new("bunx")
            .args([
                "@tauri-apps/cli@2.10.0",
                "build",
                "--bundles",
                "nsis",
                "--ci",
                "--config",
            ])
            .arg(&tauri_override)
            .current_dir(ctx.root.join("crates/alolite-desktop")),
        "bunx @tauri-apps/cli@2 build --bundles nsis",
    )?;

    println!("=== [3/3] Staging Windows installer in dist/ ===");
    fs::create_dir_all(&ctx.dist_dir)
        .map_err(|err| format!("failed to create {}: {err}", ctx.dist_dir.display()))?;

    let nsis_dir = ctx.target_release_dir.join("bundle/nsis");
    let installer = find_setup_exe(&nsis_dir)?.ok_or_else(|| {
        format!(
            "NSIS installer (*-setup.exe) not found under {}",
            nsis_dir.display()
        )
    })?;

    let out_path = ctx.dist_dir.join(windows_installer_filename(&ctx.version));
    copy_file(&installer, &out_path)?;

    let size_bytes = fs::metadata(&out_path)
        .map_err(|err| format!("failed to stat {}: {err}", out_path.display()))?
        .len();
    #[allow(
        clippy::cast_precision_loss,
        reason = "displaying installer file size in MiB does not need exact 53-bit precision"
    )]
    let size_mib = size_bytes as f64 / (1024.0 * 1024.0);
    println!("Created: {} ({size_mib:.2} MiB)", out_path.display());

    Ok(out_path)
}

pub fn verify_windows(ctx: &BuildContext) -> Result<(), String> {
    let path = ctx.dist_dir.join(windows_installer_filename(&ctx.version));
    verify_windows_installer(&path)?;
    println!("=== Windows package verification passed ===");
    Ok(())
}

pub fn verify_windows_installer(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|err| {
        format!(
            "expected Windows installer missing at {}: {err}",
            path.display()
        )
    })?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(format!(
            "Windows installer {} is empty or not a regular file",
            path.display()
        ));
    }

    let bytes =
        fs::read(path).map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    if bytes.get(0..2) != Some(b"MZ") {
        return Err(format!(
            "Windows installer {} does not start with PE/MZ header",
            path.display()
        ));
    }

    println!("Verified Windows installer: {}", path.display());
    Ok(())
}

fn locate_libcrypto_dll() -> Result<PathBuf, String> {
    let bin_dir = env::var("OPENSSL_BIN_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var("OPENSSL_DIR")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|dir| PathBuf::from(dir).join("bin"))
        });

    if let Some(dir) = bin_dir {
        let candidate = dir.join(LIBCRYPTO_DLL_NAME);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(format!(
        "{LIBCRYPTO_DLL_NAME} not found under OPENSSL_BIN_DIR/OPENSSL_DIR; required at runtime by bundled-sqlcipher"
    ))
}

fn find_setup_exe(nsis_dir: &Path) -> Result<Option<PathBuf>, String> {
    let entries = fs::read_dir(nsis_dir)
        .map_err(|err| format!("failed to read {}: {err}", nsis_dir.display()))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| format!("failed to read entry: {err}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with("-setup.exe") {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::TempDir;

    #[test]
    fn formats_windows_installer_filename() {
        assert_eq!(
            windows_installer_filename("0.6.0"),
            "alolite-0.6.0-setup-windows-x86_64.exe"
        );
    }

    #[test]
    fn renders_tauri_windows_override_with_libcrypto_resource() {
        let json = render_tauri_windows_override();
        assert!(json.contains("\"beforeBuildCommand\": \"\""));
        assert!(json.contains("../../packaging/windows/staged-dlls/libcrypto-3-x64.dll"));
    }

    #[test]
    fn finds_setup_exe_and_validates_pe_header() -> Result<(), String> {
        let temp = TempDir::new("alolite-win-test")?;
        let exe = temp.path().join("AloLite_0.6.0_x64-setup.exe");
        fs::write(&exe, b"MZ\x90\x00stub-nsis-installer")
            .map_err(|err| format!("failed to write stub exe: {err}"))?;

        let found = find_setup_exe(temp.path())?;
        assert_eq!(found.as_deref(), Some(exe.as_path()));
        verify_windows_installer(&exe)?;

        let bad = temp.path().join("bad-setup.exe");
        fs::write(&bad, b"NOTPE").map_err(|err| format!("failed to write bad exe: {err}"))?;
        assert!(verify_windows_installer(&bad).is_err());

        Ok(())
    }
}
