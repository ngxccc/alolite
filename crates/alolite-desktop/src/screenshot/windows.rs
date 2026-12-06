use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::process::Command;
use tokio::time::timeout;

use super::CAPTURE_TIMEOUT;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CANCEL_EXIT_CODE: i32 = 2;

const WINDOWS_SNIP_OUT_ENV: &str = "ALOLITE_SNIP_OUT_PATH";

const WINDOWS_SNIP_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$OutPath = $env:ALOLITE_SNIP_OUT_PATH
if ([string]::IsNullOrWhiteSpace($OutPath)) {
    throw "Missing ALOLITE_SNIP_OUT_PATH"
}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AloLiteClipSeq {
    [DllImport("user32.dll")]
    public static extern uint GetClipboardSequenceNumber();
}
"@

$initialSeq = [AloLiteClipSeq]::GetClipboardSequenceNumber()
Start-Process "ms-screenclip:"

$deadline = [DateTime]::UtcNow.AddSeconds(55)
$overlaySeen = $false
$overlayClosedAt = $null

while ([DateTime]::UtcNow -lt $deadline) {
    $currentSeq = [AloLiteClipSeq]::GetClipboardSequenceNumber()
    if ($currentSeq -ne $initialSeq) {
        if ([System.Windows.Forms.Clipboard]::ContainsImage()) {
            $img = [System.Windows.Forms.Clipboard]::GetImage()
            if ($null -ne $img) {
                try {
                    $img.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
                    exit 0
                } finally {
                    $img.Dispose()
                }
            }
        }
    }

    $running = @(Get-Process -Name "ScreenClippingHost","SnippingTool" -ErrorAction SilentlyContinue).Count -gt 0
    if ($running) {
        $overlaySeen = $true
        $overlayClosedAt = $null
    } elseif ($overlaySeen) {
        if ($null -eq $overlayClosedAt) {
            $overlayClosedAt = [DateTime]::UtcNow
        } elseif (([DateTime]::UtcNow - $overlayClosedAt).TotalMilliseconds -ge 400) {
            exit 2
        }
    }

    Start-Sleep -Milliseconds 60
}

exit 2
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
enum WindowsCaptureOutcome {
    Captured,
    Cancelled,
    Failed(String),
}

fn classify_windows_exit(exit_code: Option<i32>, stderr: &str) -> WindowsCaptureOutcome {
    match exit_code {
        Some(0) => WindowsCaptureOutcome::Captured,
        Some(CANCEL_EXIT_CODE) => WindowsCaptureOutcome::Cancelled,
        other => {
            let trimmed = stderr.trim();
            if trimmed.is_empty() {
                WindowsCaptureOutcome::Failed(format!(
                    "Không thể chụp màn hình bằng Snipping Tool (mã lỗi: {other:?})."
                ))
            } else {
                WindowsCaptureOutcome::Failed(format!(
                    "Không thể chụp màn hình bằng Snipping Tool: {trimmed}"
                ))
            }
        }
    }
}

fn build_temp_png_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("alolite_snip_{pid}_{nanos}.png"))
}

fn build_powershell_command(out_path: &Path) -> Command {
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-Command",
        WINDOWS_SNIP_SCRIPT,
    ])
    .env(WINDOWS_SNIP_OUT_ENV, out_path)
    .creation_flags(CREATE_NO_WINDOW)
    .kill_on_drop(true);
    cmd
}

pub async fn capture_region_png() -> Result<Option<Vec<u8>>, String> {
    let tmp_path = build_temp_png_path();
    let mut cmd = build_powershell_command(&tmp_path);

    let output = match timeout(CAPTURE_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => {
            cleanup_temp_file(&tmp_path).await;
            return Err(format!("Không thể khởi chạy Snipping Tool: {err}"));
        }
        Err(_elapsed) => {
            cleanup_temp_file(&tmp_path).await;
            return Err("Quá thời gian chờ chụp màn hình (60 giây).".to_string());
        }
    };

    let stderr = String::from_utf8_lossy(&output.stderr);
    let outcome = classify_windows_exit(output.status.code(), &stderr);

    match outcome {
        WindowsCaptureOutcome::Cancelled => {
            cleanup_temp_file(&tmp_path).await;
            Ok(None)
        }
        WindowsCaptureOutcome::Failed(msg) => {
            cleanup_temp_file(&tmp_path).await;
            Err(msg)
        }
        WindowsCaptureOutcome::Captured => {
            let bytes = tokio::fs::read(&tmp_path)
                .await
                .map_err(|err| format!("Không thể đọc tệp ảnh chụp tạm thời: {err}"));
            cleanup_temp_file(&tmp_path).await;
            let data = bytes?;
            if data.is_empty() {
                Ok(None)
            } else {
                Ok(Some(data))
            }
        }
    }
}

async fn cleanup_temp_file(path: &Path) {
    #[allow(
        clippy::let_underscore_must_use,
        reason = "best-effort cleanup of AloLite-owned temporary screenshot file"
    )]
    // Ignore missing-file errors when capture cancelled before creating the temp PNG.
    let _ = tokio::fs::remove_file(path).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_windows_exit_maps_success_cancel_and_error() {
        assert_eq!(
            classify_windows_exit(Some(0), ""),
            WindowsCaptureOutcome::Captured
        );
        assert_eq!(
            classify_windows_exit(Some(CANCEL_EXIT_CODE), ""),
            WindowsCaptureOutcome::Cancelled
        );
        assert!(matches!(
            classify_windows_exit(Some(1), "boom"),
            WindowsCaptureOutcome::Failed(msg) if msg.contains("boom")
        ));
    }

    #[test]
    fn build_powershell_command_sets_sta_and_hidden_flags() {
        let cmd = build_powershell_command(Path::new("C:\\temp\\test.png"));
        let std_cmd = cmd.as_std();
        let args: Vec<String> = std_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"-NoProfile".to_string()));
        assert!(args.contains(&"-NonInteractive".to_string()));
        assert!(args.contains(&"-STA".to_string()));
        assert!(!args.contains(&"-OutPath".to_string()));
        let has_out_env = std_cmd.get_envs().any(|(k, v)| {
            k == WINDOWS_SNIP_OUT_ENV && v == Some(Path::new("C:\temp\test.png").as_os_str())
        });
        assert!(has_out_env);
        assert!(WINDOWS_SNIP_SCRIPT.contains("GetClipboardSequenceNumber"));
        assert!(WINDOWS_SNIP_SCRIPT.contains("ALOLITE_SNIP_OUT_PATH"));
    }
}
