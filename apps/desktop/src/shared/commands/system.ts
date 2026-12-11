import {
  getIpcClient,
  type CapturedScreenshot,
  type OcrLineDto,
  type OcrProgressDto,
  type OcrResult,
  type ScreenshotShortcutInfo,
} from "@/shared/api/ipc";
import type {
  ImportSummaryDto,
  LogCleanupRequest,
  LogCleanupSummary,
} from "@/shared/types/ipc.generated";

export type { CapturedScreenshot, OcrLineDto, OcrProgressDto, OcrResult, ScreenshotShortcutInfo };

export function extractTextFromImage(bytesBase64: string): Promise<OcrResult> {
  return getIpcClient().extractTextFromImage(bytesBase64);
}

export function cancelOcrExtraction(): Promise<void> {
  return getIpcClient().cancelOcrExtraction();
}

export function listenOcrProgress(cb: (progress: OcrProgressDto) => void): Promise<() => void> {
  return getIpcClient().listenOcrProgress(cb);
}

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

export function openLogsDir(): Promise<void> {
  return getIpcClient().openLogsDir();
}

export function previewLogCleanup(request: LogCleanupRequest): Promise<LogCleanupSummary> {
  return getIpcClient().previewLogCleanup(request);
}

export function clearLogs(request: LogCleanupRequest): Promise<LogCleanupSummary> {
  return getIpcClient().clearLogs(request);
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

export function getSystemTheme(): Promise<"dark" | "light" | null> {
  return getIpcClient().getSystemTheme();
}
