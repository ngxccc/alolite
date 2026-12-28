import { ArrowDownToLine, X } from "lucide-react";
import { getIpcClient } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { useUIStore } from "@/stores";

export function UpdateBanner() {
  const updateInfo = useUIStore((s) => s.updateInfo);
  const updateDownloading = useUIStore((s) => s.updateDownloading);
  const updateProgress = useUIStore((s) => s.updateProgress);
  const dismissedUpdateVersion = useUIStore((s) => s.dismissedUpdateVersion);
  const dismissUpdateBanner = useUIStore((s) => s.dismissUpdateBanner);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);

  if (!updateInfo?.has_update) {
    return null;
  }
  if (!updateDownloading && dismissedUpdateVersion === updateInfo.latest_version) {
    return null;
  }

  const pct =
    updateProgress && updateProgress.total > 0
      ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
      : null;

  return (
    <div
      role="status"
      aria-live="polite"
      className="flex shrink-0 items-center justify-between gap-3 border-b border-border bg-primary/10 px-4 py-1.5 text-xs text-foreground"
    >
      <div className="flex min-w-0 items-center gap-2">
        <ArrowDownToLine className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
        <span className="truncate font-medium">
          {updateDownloading
            ? pct !== null
              ? `Đang tải bản cập nhật v${updateInfo.latest_version} (${pct}%)…`
              : `Đang tải bản cập nhật v${updateInfo.latest_version}…`
            : `Có phiên bản mới AloLite v${updateInfo.latest_version}`}
        </span>
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        {!updateDownloading && updateInfo.download_url ? (
          <Button
            type="button"
            size="xs"
            variant="default"
            onClick={() =>
              void getIpcClient().downloadAndApplyUpdate(
                updateInfo.download_url!,
                updateInfo.asset_name ?? "alolite",
                updateInfo.latest_version,
                updateInfo.expected_sha256 ?? null,
              )
            }
          >
            Cập nhật ngay
          </Button>
        ) : null}
        <Button
          type="button"
          size="xs"
          variant="ghost"
          onClick={() => setSettingsOpen(true, "update")}
        >
          Chi tiết
        </Button>
        {!updateDownloading ? (
          <Button
            type="button"
            size="icon-xs"
            variant="ghost"
            aria-label="Ẩn thông báo cập nhật"
            onClick={() => dismissUpdateBanner(updateInfo.latest_version)}
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        ) : null}
      </div>
    </div>
  );
}
