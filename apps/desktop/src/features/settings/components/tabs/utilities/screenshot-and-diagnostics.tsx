import { useEffect, useState } from "react";
import { Copy, FileText, FolderOpen } from "lucide-react";
import { formatIpcError, getIpcClient, type ScreenshotShortcutInfo } from "@/shared/api/ipc";
import { LogCleanupPanel } from "@/shared/components/log-cleanup-panel";
import { Button } from "@/shared/ui/button";
import { useUIStore } from "@/stores";
import { RowDivider, SectionHeading, SettingCard, SwitchRow } from "../../primitives";
import { CaptureDelayControls } from "./capture-delay-controls";

export function ScreenshotSection() {
  const showToast = useUIStore((s) => s.showToast);
  const screenshotSilentSave = useUIStore((s) => s.screenshotSilentSave);
  const setScreenshotSilentSave = useUIStore((s) => s.setScreenshotSilentSave);
  const [shortcutInfo, setShortcutInfo] = useState<ScreenshotShortcutInfo | null>(null);

  useEffect(() => {
    void getIpcClient()
      .getScreenshotShortcutInfo()
      .then(setShortcutInfo)
      .catch(() => setShortcutInfo(null));
  }, []);

  const shortcutSnippet =
    shortcutInfo?.compositor === "niri"
      ? `Ctrl+Alt+S { spawn "${shortcutInfo.cli_command.replace(" --screenshot", "")}" "--screenshot"; }`
      : (shortcutInfo?.cli_command ?? "");

  return (
    <>
      <SectionHeading>Chụp ảnh màn hình</SectionHeading>
      <SettingCard>
        <SwitchRow
          label="Lưu thẳng vào máy khi bấm phím tắt chụp (Ctrl+Alt+S)"
          desc="Lưu ảnh trực tiếp vào thư mục Pictures/AloLite và không tự bật cửa sổ AloLite lên. Hỗ trợ thêm cờ dòng lệnh --screenshot-save."
          checked={screenshotSilentSave}
          onChange={setScreenshotSilentSave}
        />
        <RowDivider />
        <CaptureDelayControls />
        {shortcutInfo?.is_wayland && !shortcutInfo.global_shortcut_active ? (
          <>
            <RowDivider />
            <div className="flex flex-col gap-2 px-4 py-3">
              <p className="text-xs leading-relaxed text-muted-foreground">
                Phiên Wayland{shortcutInfo.compositor ? ` (${shortcutInfo.compositor})` : ""} chặn
                ứng dụng chạy ngầm hoặc không focus bắt phím tắt toàn cục{" "}
                <code className="rounded bg-muted px-1">Ctrl+Alt+S</code>. Để chụp khi chạy ngầm,
                hãy gán phím tắt trong cấu hình compositor trỏ tới lệnh sau:
              </p>
              <div className="flex items-center justify-between gap-2 rounded-md border border-border/60 bg-muted/40 px-2.5 py-1.5">
                <code className="truncate text-xs text-foreground">{shortcutSnippet}</code>
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  onClick={() => {
                    void navigator.clipboard.writeText(shortcutSnippet).then(
                      () => showToast("Đã sao chép lệnh phím tắt.", "success"),
                      () => showToast("Không thể sao chép vào bộ nhớ tạm.", "error"),
                    );
                  }}
                >
                  <Copy className="mr-1 size-3.5" aria-hidden="true" />
                  Sao chép
                </Button>
              </div>
            </div>
          </>
        ) : null}
      </SettingCard>
    </>
  );
}

export function DiagnosticsSection() {
  const showToast = useUIStore((s) => s.showToast);
  const [lastDiagnosticPath, setLastDiagnosticPath] = useState<string | null>(null);
  const [exportingReport, setExportingReport] = useState(false);

  return (
    <>
      <SectionHeading>Chẩn đoán &amp; Báo lỗi</SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-3 px-4 py-3">
          <p className="text-xs leading-relaxed text-muted-foreground">
            Xuất tệp báo cáo từ thư mục <code className="rounded bg-muted px-1">logs/</code> (nhật
            ký ứng dụng và crash theo phiên) đã ẩn token/cookie, tuyệt đối không kèm{" "}
            <code className="rounded bg-muted px-1">session.json</code> hay lịch sử trò chuyện.
          </p>
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={exportingReport}
              onClick={async () => {
                setExportingReport(true);
                try {
                  const p = await getIpcClient().exportDiagnosticReport();
                  setLastDiagnosticPath(p);
                  showToast(`Đã xuất báo cáo chẩn đoán: ${p}`, "success");
                } catch (err) {
                  showToast(`Không thể xuất báo cáo: ${formatIpcError(err)}`, "error");
                } finally {
                  setExportingReport(false);
                }
              }}
            >
              <FileText className="h-3.5 w-3.5" aria-hidden="true" />
              {exportingReport ? "Đang xuất…" : "Xuất báo cáo chẩn đoán"}
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => {
                void getIpcClient()
                  .openDiagnosticsDir()
                  .catch((err) =>
                    showToast(`Không thể mở thư mục báo cáo: ${formatIpcError(err)}`, "error"),
                  );
              }}
            >
              <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
              Mở thư mục báo cáo
            </Button>
          </div>
          {lastDiagnosticPath ? (
            <div className="text-xs text-muted-foreground">
              Đã lưu tại:{" "}
              <code className="rounded bg-muted px-1.5 py-0.5 break-all text-foreground">
                {lastDiagnosticPath}
              </code>
            </div>
          ) : null}
          <div className="border-t border-border pt-3">
            <LogCleanupPanel />
          </div>
        </div>
      </SettingCard>
    </>
  );
}
