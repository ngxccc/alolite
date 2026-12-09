use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

pub struct BuildContext {
    pub root: PathBuf,
    pub dist_dir: PathBuf,
    pub version: String,
    pub target_release_dir: PathBuf,
}

impl BuildContext {
    pub fn discover(
        version_override: Option<String>,
        dist_override: Option<PathBuf>,
    ) -> Result<Self, String> {
        let root = workspace_root()?;
        let version = match version_override {
            Some(v) if !v.trim().is_empty() => v.trim().to_owned(),
            _ => read_workspace_version(&root.join("Cargo.toml"))?,
        };
        let dist_dir = dist_override.unwrap_or_else(|| root.join("dist"));
        let target_release_dir = resolve_target_dir(&root).join("release");

        Ok(Self {
            root,
            dist_dir,
            version,
            target_release_dir,
        })
    }

    pub fn mcp_binary(&self) -> PathBuf {
        self.target_release_dir.join("alolite-mcp")
    }

    pub fn desktop_binary(&self) -> PathBuf {
        self.target_release_dir.join("alolite-desktop")
    }
}

pub fn workspace_root() -> Result<PathBuf, String> {
    if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") {
        let path = PathBuf::from(manifest_dir);
        if let Some(root) = path.parent().and_then(Path::parent) {
            if root.join("Cargo.toml").is_file() {
                return Ok(root.to_path_buf());
            }
        }
    }

    let mut cur = env::current_dir().map_err(|err| format!("failed to get current dir: {err}"))?;
    loop {
        let manifest = cur.join("Cargo.toml");
        if manifest.is_file() {
            if let Ok(contents) = fs::read_to_string(&manifest) {
                if contents.contains("[workspace]") {
                    return Ok(cur);
                }
            }
        }
        if !cur.pop() {
            return Err("could not locate workspace root Cargo.toml".to_owned());
        }
    }
}

pub fn resolve_target_dir(root: &Path) -> PathBuf {
    if let Ok(dir) = env::var("CARGO_TARGET_DIR") {
        if !dir.trim().is_empty() {
            let path = PathBuf::from(dir);
            return if path.is_absolute() {
                path
            } else {
                root.join(path)
            };
        }
    }
    root.join("target")
}

pub fn read_workspace_version(cargo_toml: &Path) -> Result<String, String> {
    let contents = fs::read_to_string(cargo_toml)
        .map_err(|err| format!("failed to read {}: {err}", cargo_toml.display()))?;
    parse_workspace_version(&contents).ok_or_else(|| {
        format!(
            "could not find [workspace.package] version in {}",
            cargo_toml.display()
        )
    })
}

pub fn parse_workspace_version(toml_text: &str) -> Option<String> {
    let mut in_workspace_package = false;
    for raw_line in toml_text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_workspace_package = line == "[workspace.package]";
            continue;
        }
        if !in_workspace_package || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "version" {
            continue;
        }
        let trimmed = value.trim();
        let unquoted = trimmed
            .strip_prefix('"')
            .and_then(|rest| rest.split_once('"'))
            .map(|(v, _)| v)?;
        if !unquoted.is_empty() {
            return Some(unquoted.to_owned());
        }
    }
    None
}

pub fn ensure_release_binaries(ctx: &BuildContext, force_build: bool) -> Result<(), String> {
    let mcp = ctx.mcp_binary();
    let desktop = ctx.desktop_binary();
    if !force_build && mcp.is_file() && desktop.is_file() {
        return Ok(());
    }

    println!(
        "=== Building frontend and release binaries for AloLite v{} ===",
        ctx.version
    );

    run_checked(
        Command::new("bun")
            .args(["install", "--frozen-lockfile"])
            .current_dir(&ctx.root),
        "bun install --frozen-lockfile",
    )?;

    run_checked(
        Command::new("bun")
            .args(["run", "build"])
            .current_dir(ctx.root.join("apps/desktop")),
        "bun run build (apps/desktop)",
    )?;

    run_checked(
        Command::new("cargo")
            .args([
                "build",
                "--release",
                "--locked",
                "--bin",
                "alolite-mcp",
                "--bin",
                "alolite-desktop",
            ])
            .current_dir(&ctx.root),
        "cargo build --release --locked",
    )?;

    if command_exists("strip") {
        if let Err(err) = Command::new("strip").arg(&mcp).arg(&desktop).status() {
            eprintln!("warning: strip failed: {err}");
        }
    }

    Ok(())
}

pub fn run_checked(cmd: &mut Command, label: &str) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|err| format!("failed to spawn `{label}`: {err}"))?;
    if !status.success() {
        return Err(format!("`{label}` failed with status {status}"));
    }
    Ok(())
}

pub fn run_capture(cmd: &mut Command, label: &str) -> Result<Output, String> {
    let output = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to spawn `{label}`: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`{label}` failed with status {}: {}",
            output.status,
            stderr.trim()
        ));
    }
    Ok(output)
}

pub fn command_exists(name: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(name);
        candidate.is_file()
    })
}

pub fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create dir {}: {err}", parent.display()))?;
    }
    fs::copy(src, dst).map_err(|err| {
        format!(
            "failed to copy {} -> {}: {err}",
            src.display(),
            dst.display()
        )
    })?;
    Ok(())
}

#[cfg(unix)]
pub fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let meta =
        fs::metadata(path).map_err(|err| format!("failed to stat {}: {err}", path.display()))?;
    let mut perms = meta.permissions();
    let mode = perms.mode() | 0o111;
    perms.set_mode(mode);
    fs::set_permissions(path, perms)
        .map_err(|err| format!("failed to chmod +x {}: {err}", path.display()))
}

#[cfg(not(unix))]
pub fn set_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// RAII temporary directory that removes itself on drop.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<Self, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let base = env::temp_dir();
        let pid = std::process::id();
        for _ in 0_u32..1000 {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let candidate = base.join(format!("{prefix}-{pid}-{seq}"));
            match fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    return Err(format!(
                        "failed to create temp dir {}: {err}",
                        candidate.display()
                    ));
                }
            }
        }
        Err(format!("exhausted temp dir attempts for prefix {prefix}"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                eprintln!(
                    "warning: failed to remove temp dir {}: {err}",
                    self.path.display()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_workspace_version_from_toml() {
        let sample = r#"
[workspace]
members = ["crates/alolite-core"]

[workspace.package]
version = "0.6.0"
edition = "2021"
"#;
        assert_eq!(parse_workspace_version(sample).as_deref(), Some("0.6.0"));
    }

    #[test]
    fn reads_real_workspace_version() -> Result<(), String> {
        let root = workspace_root()?;
        let version = read_workspace_version(&root.join("Cargo.toml"))?;
        assert!(!version.is_empty());
        assert!(version.split('.').count() >= 3);
        Ok(())
    }
}
