//! Cross-platform launch-on-startup helpers (`--start-hidden`).
//!
//! - Linux: XDG autostart `.desktop` file under `$XDG_CONFIG_HOME/autostart/`.
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

#[cfg(target_os = "linux")]
const AUTOSTART_FILE_NAME: &str = "alolite.desktop";

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) const WINDOWS_RUN_VALUE_NAME: &str = "AloLite";

/// Returns the XDG autostart `.desktop` path on Linux.
///
/// Per the XDG Base Directory Specification, a relative `XDG_CONFIG_HOME` is ignored.
#[cfg(target_os = "linux")]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn autostart_desktop_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("autostart").join(AUTOSTART_FILE_NAME))
}

/// Escapes `exec_path` for use inside double quotes in an XDG `Exec=` value.
fn escape_xdg_exec_arg(exec_path: &Path) -> Result<String> {
    let raw = exec_path.to_string_lossy();
    if raw.is_empty() {
        bail!("autostart executable path cannot be empty");
    }
    if raw.chars().any(|c| matches!(c, '\n' | '\r' | '\0')) {
        bail!("autostart executable path contains forbidden control characters");
    }
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' | '"' | '`' | '$' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    Ok(out)
}

/// Renders an XDG autostart `.desktop` entry launching `exec_path`, optionally with `--start-hidden`.
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn render_desktop_entry(exec_path: &Path, start_hidden: bool) -> Result<String> {
    let escaped = escape_xdg_exec_arg(exec_path)?;
    let flag = if start_hidden { " --start-hidden" } else { "" };
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=AloLite\n\
         Exec=\"{escaped}\"{flag}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    ))
}

/// Renders the Windows `Run` registry value launching `exec_path`, optionally with `--start-hidden`.
#[cfg(any(target_os = "windows", test))]
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) fn render_windows_run_command(exec_path: &Path, start_hidden: bool) -> Result<String> {
    let raw = exec_path.to_string_lossy();
    if raw.is_empty() {
        bail!("autostart executable path cannot be empty");
    }
    if raw.chars().any(|c| matches!(c, '"' | '\n' | '\r' | '\0')) || raw.ends_with('\\') {
        bail!("Windows autostart executable path contains forbidden characters");
    }
    let flag = if start_hidden { " --start-hidden" } else { "" };
    Ok(format!("\"{raw}\"{flag}"))
}

/// Checks asynchronously whether an autostart entry file exists (`INV-3`).
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) async fn is_enabled_at(path: &Path) -> bool {
    tokio::fs::metadata(path)
        .await
        .is_ok_and(|meta| meta.is_file())
}

/// Updates an autostart `.desktop` file asynchronously (`INV-3`).
#[allow(dead_code, reason = "wired to settings UI in follow-up")]
pub(crate) async fn set_enabled_at(
    path: PathBuf,
    enabled: bool,
    exec_path: PathBuf,
    start_hidden: bool,
) -> Result<()> {
    if enabled {
        let entry = render_desktop_entry(&exec_path, start_hidden)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&path, entry).await?;
    } else if let Err(err) = tokio::fs::remove_file(&path).await {
        if err.kind() != ErrorKind::NotFound {
            return Err(err.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_respects_start_hidden_and_escapes_special_chars() {
        let hidden = render_desktop_entry(Path::new("/usr/bin/alolite-desktop"), true).unwrap();
        assert!(hidden.contains("Type=Application"));
        assert!(hidden.contains("Name=AloLite"));
        assert!(hidden.contains("Exec=\"/usr/bin/alolite-desktop\" --start-hidden\n"));
        assert!(hidden.contains("X-GNOME-Autostart-enabled=true"));

        let visible = render_desktop_entry(Path::new("/usr/bin/alolite-desktop"), false).unwrap();
        assert!(visible.contains("Exec=\"/usr/bin/alolite-desktop\"\n"));
        assert!(!visible.contains("--start-hidden"));

        let escaped =
            render_desktop_entry(Path::new(r#"/opt/$app`1"2\3%u/alolite"#), true).unwrap();
        assert!(escaped.contains(r#"Exec="/opt/\$app\`1\"2\\3%%u/alolite" --start-hidden"#));

        assert!(render_desktop_entry(Path::new(""), true).is_err());
        assert!(render_desktop_entry(Path::new("/opt/alolite\nExec=evil"), true).is_err());
    }

    #[test]
    fn windows_run_command_quotes_exec_path_and_validates_chars() {
        let hidden = render_windows_run_command(
            Path::new(r"C:\Program Files\AloLite\alolite-desktop.exe"),
            true,
        )
        .unwrap();
        assert_eq!(
            hidden,
            r#""C:\Program Files\AloLite\alolite-desktop.exe" --start-hidden"#
        );

        let visible = render_windows_run_command(
            Path::new(r"C:\Program Files\AloLite\alolite-desktop.exe"),
            false,
        )
        .unwrap();
        assert_eq!(visible, r#""C:\Program Files\AloLite\alolite-desktop.exe""#);

        assert!(render_windows_run_command(Path::new(""), true).is_err());
        assert!(render_windows_run_command(Path::new(r#"C:\bad"path\app.exe"#), true).is_err());
        assert!(render_windows_run_command(Path::new(r"C:\trailing\"), true).is_err());
        assert_eq!(WINDOWS_RUN_VALUE_NAME, "AloLite");
        assert!(WINDOWS_RUN_KEY.ends_with(r"\Run"));
    }

    #[tokio::test]
    async fn set_enabled_creates_and_removes_autostart_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autostart").join("alolite.desktop");
        let exec = PathBuf::from("/opt/alolite/alolite-desktop");

        assert!(!is_enabled_at(&path).await);
        set_enabled_at(path.clone(), true, exec.clone(), true)
            .await
            .unwrap();
        assert!(is_enabled_at(&path).await);
        let content = tokio::fs::read_to_string(&path).await.unwrap();
        assert!(content.contains("/opt/alolite/alolite-desktop"));
        assert!(content.contains("--start-hidden"));

        set_enabled_at(path.clone(), false, exec.clone(), true)
            .await
            .unwrap();
        assert!(!is_enabled_at(&path).await);
        // Disabling again is a safe no-op.
        set_enabled_at(path, false, exec, false).await.unwrap();
    }
}
