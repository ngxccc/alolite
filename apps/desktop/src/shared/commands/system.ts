import {
  getIpcClient,
  type CapturedScreenshot,
  type ScreenshotShortcutInfo,
} from "@/shared/api/ipc";
import type { ImportSummaryDto } from "@/shared/types/ipc.generated";

export type { CapturedScreenshot, ScreenshotShortcutInfo };

export function captureRegionScreenshot(): Promise<CapturedScreenshot | null> {
  return getIpcClient().captureRegionScreenshot();
}

export function setScreenshotSilentSave(enabled: boolean): Promise<void> {
  return getIpcClient().setScreenshotSilentSave(enabled);
}

export function getScreenshotShortcutInfo(): Promise<ScreenshotShortcutInfo> {
  return getIpcClient().getScreenshotShortcutInfo();
}

export function exportCustomStickersTemplate(): Promise<string> {
  return getIpcClient().exportCustomStickersTemplate();
}

export function exportDiagnosticReport(): Promise<string> {
  return getIpcClient().exportDiagnosticReport();
}

export function openDiagnosticsDir(): Promise<void> {
  return getIpcClient().openDiagnosticsDir();
}

export function spawnMultiProfile(profileName: string): Promise<void> {
  return getIpcClient().spawnMultiProfile(profileName);
}

export function pickDirectory(title: string): Promise<string | null> {
  return getIpcClient().pickFile({ directory: true, title });
}

export function pickFilePath(title: string): Promise<string | null> {
  return getIpcClient().pickFile({ title });
}

export function openPathInOs(path: string): Promise<void> {
  return getIpcClient().openPathInOs(path);
}

export function importLocalHistory(path: string): Promise<ImportSummaryDto> {
  return getIpcClient().importLocalHistory(path);
}

export function autoDetectImportHistory(): Promise<ImportSummaryDto> {
  return getIpcClient().autoDetectImportHistory();
}

export function checkForUpdates(silent: boolean): Promise<void> {
  return getIpcClient().checkForUpdates(silent);
}

export function downloadAndApplyUpdate(
  downloadUrl: string,
  assetName: string,
  targetVersion: string,
  expectedSha256: string | null,
): Promise<void> {
  return getIpcClient().downloadAndApplyUpdate(
    downloadUrl,
    assetName,
    targetVersion,
    expectedSha256,
  );
}
