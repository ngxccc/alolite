//! Cross-platform launch-on-startup helpers (`--start-hidden`).
//!
//! - Linux: XDG autostart `.desktop` file under `$XDG_CONFIG_HOME/autostart/`.
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value.

use std::path::{Path, PathBuf};

use anyhow::Result;

#[cfg(target_os = "linux")]
const AUTOSTART_FILE_NAME: &str = "alolite.desktop";

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) const WINDOWS_RUN_VALUE_NAME: &str = "AloLite";

/// Returns the XDG autostart `.desktop` path on Linux.
#[cfg(target_os = "linux")]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn autostart_desktop_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart").join(AUTOSTART_FILE_NAME))
}

/// Renders an XDG autostart `.desktop` entry launching `exec_path` with `--start-hidden`.
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn render_desktop_entry(exec_path: &Path) -> String {
    let escaped = exec_path.to_string_lossy().replace('"', "\\\"");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=AloLite\n\
         Exec=\"{escaped}\" --start-hidden\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

/// Renders the Windows `Run` registry value launching `exec_path` with `--start-hidden`.
#[cfg(any(target_os = "windows", test))]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn render_windows_run_command(exec_path: &Path) -> String {
    let escaped = exec_path.to_string_lossy().replace('"', "\\\"");
    format!("\"{escaped}\" --start-hidden")
}

#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn is_enabled_at(path: &Path) -> bool {
    path.is_file()
}

/// Updates an autostart `.desktop` file asynchronously (`INV-3`).
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) async fn set_enabled_at(path: PathBuf, enabled: bool, exec_path: PathBuf) -> Result<()> {
    if enabled {
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&path, render_desktop_entry(&exec_path)).await?;
    } else if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        tokio::fs::remove_file(&path).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_includes_start_hidden_flag() {
        let entry = render_desktop_entry(Path::new("/usr/bin/alolite-desktop"));
        assert!(entry.contains("Type=Application"));
        assert!(entry.contains("Name=AloLite"));
        assert!(entry.contains("Exec=\"/usr/bin/alolite-desktop\" --start-hidden"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn windows_run_command_quotes_exec_path_and_passes_start_hidden() {
        let cmd =
            render_windows_run_command(Path::new(r"C:\Program Files\AloLite\alolite-desktop.exe"));
        assert_eq!(
            cmd,
            r#""C:\Program Files\AloLite\alolite-desktop.exe" --start-hidden"#
        );
        assert_eq!(WINDOWS_RUN_VALUE_NAME, "AloLite");
        assert!(WINDOWS_RUN_KEY.ends_with(r"\Run"));
    }

    #[tokio::test]
    async fn set_enabled_creates_and_removes_autostart_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autostart").join("alolite.desktop");
        let exec = PathBuf::from("/opt/alolite/alolite-desktop");

        assert!(!is_enabled_at(&path));
        set_enabled_at(path.clone(), true, exec.clone())
            .await
            .unwrap();
        assert!(is_enabled_at(&path));
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("/opt/alolite/alolite-desktop"));

        set_enabled_at(path.clone(), false, exec.clone())
            .await
            .unwrap();
        assert!(!is_enabled_at(&path));
        // Disabling again is a safe no-op.
        set_enabled_at(path, false, exec).await.unwrap();
    }
}
