//! Linux XDG autostart (`.desktop` file under `$XDG_CONFIG_HOME/autostart/`).

use std::path::{Path, PathBuf};

use anyhow::Result;

const AUTOSTART_FILE_NAME: &str = "alolite.desktop";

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

#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn is_enabled_at(path: &Path) -> bool {
    path.is_file()
}

#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn set_enabled_at(path: &Path, enabled: bool, exec_path: &Path) -> Result<()> {
    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, render_desktop_entry(exec_path))?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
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
    fn set_enabled_creates_and_removes_autostart_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autostart").join(AUTOSTART_FILE_NAME);
        let exec = Path::new("/opt/alolite/alolite-desktop");

        assert!(!is_enabled_at(&path));
        set_enabled_at(&path, true, exec).unwrap();
        assert!(is_enabled_at(&path));
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("/opt/alolite/alolite-desktop"));

        set_enabled_at(&path, false, exec).unwrap();
        assert!(!is_enabled_at(&path));
        // Disabling again is a safe no-op.
        set_enabled_at(&path, false, exec).unwrap();
    }
}
