import { Download, ExternalLink, RefreshCw } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Progress } from "@/shared/ui/progress";
import { useAuthStore, useUIStore } from "@/stores";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../primitives";
import type { SettingsTabProps } from "../types";

function formatMiB(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

export function UpdateTab({ settings, updateSettings }: SettingsTabProps) {
  const appVersion = useAuthStore((s) => s.appVersion);
  const updateChecking = useUIStore((s) => s.updateChecking);
  const updateInfo = useUIStore((s) => s.updateInfo);
  const updateError = useUIStore((s) => s.updateError);
  const updateDownloading = useUIStore((s) => s.updateDownloading);
  const updateDownloadMessage = useUIStore((s) => s.updateDownloadMessage);
  const updateProgress = useUIStore((s) => s.updateProgress);
  const setUpdateChecking = useUIStore((s) => s.setUpdateChecking);

  const progressPercent =
    updateProgress && updateProgress.total > 0
      ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
      : null;

  return (
    <>
      <SectionHeading>Cập nhật ứng dụng</SectionHeading>
      <SettingCard>
        <div className="flex items-center justify-between px-4 py-3">
          <div>
            <div className="text-sm font-medium text-foreground">AloLite v{appVersion}</div>
            <div className="text-xs text-muted-foreground">
              {updateChecking
                ? "Đang kiểm tra bản phát hành mới…"
                : updateInfo?.has_update
                  ? `Có bản mới v${updateInfo.latest_version}`
                  : "Kiểm tra cập nhật trực tiếp từ GitHub Releases"}
            </div>
          </div>
          <Button
            variant="default"
            size="sm"
            disabled={updateChecking || updateDownloading}
            onClick={() => {
              setUpdateChecking(true);
              void getIpcClient().checkForUpdates(false);
            }}
          >
            <RefreshCw className="h-3.5 w-3.5" /> Kiểm tra ngay
          </Button>
        </div>

        {updateError ? (
          <>
            <RowDivider />
            <div className="px-4 py-2 text-xs text-destructive">{updateError}</div>
          </>
        ) : null}

        {updateInfo?.has_update ? (
          <>
            {updateInfo.release_notes ? (
              <>
                <RowDivider />
                <div className="max-h-36 overflow-y-auto px-4 py-2.5 text-xs whitespace-pre-wrap text-muted-foreground">
                  {updateInfo.release_notes}
                </div>
              </>
            ) : null}
            <RowDivider />
            <div className="flex flex-wrap items-center gap-2 px-4 py-3">
              {updateInfo.download_url ? (
                <Button
                  variant="default"
                  size="sm"
                  disabled={updateDownloading}
                  onClick={() =>
                    void getIpcClient().downloadAndApplyUpdate(
                      updateInfo.download_url!,
                      updateInfo.asset_name ?? "alolite",
                      updateInfo.latest_version,
                      updateInfo.expected_sha256 ?? null,
                    )
                  }
                >
                  <Download className="h-3.5 w-3.5" /> Tải và cài đặt v{updateInfo.latest_version}
                </Button>
              ) : null}
              {updateInfo.html_url ? (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => void getIpcClient().openExternalUrl(updateInfo.html_url)}
                >
                  <ExternalLink className="h-3.5 w-3.5" /> Ghi chú phát hành
                </Button>
              ) : null}
            </div>
          </>
        ) : null}

        {updateDownloading && updateProgress ? (
          <>
            <RowDivider />
            <div className="flex flex-col gap-1.5 px-4 py-2.5">
              <div className="flex items-center justify-between text-xs text-muted-foreground tabular-nums">
                <span>
                  {updateProgress.total > 0
                    ? `${formatMiB(updateProgress.downloaded)} / ${formatMiB(updateProgress.total)}`
                    : formatMiB(updateProgress.downloaded)}
                </span>
                {progressPercent !== null ? <span>{progressPercent}%</span> : null}
              </div>
              <Progress value={progressPercent} />
            </div>
          </>
        ) : null}

        {updateDownloadMessage ? (
          <>
            <RowDivider />
            <div className="px-4 py-2 text-xs text-muted-foreground">{updateDownloadMessage}</div>
          </>
        ) : null}
      </SettingCard>

      <SectionHeading>Tự động cập nhật</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Tự động kiểm tra cập nhật"
          checked={settings.auto_check_updates}
          onChange={(v) => updateSettings({ auto_check_updates: v })}
        />
        <RowDivider />
        <SwitchRow
          label="Tự động tải và cài đặt bản cập nhật"
          desc="Khi phát hiện bản phát hành mới ở nền, tự động tải về và áp dụng bản cập nhật."
          checked={settings.auto_install_updates}
          onChange={(v) => updateSettings({ auto_install_updates: v })}
        />
      </SettingCard>
    </>
  );
}
