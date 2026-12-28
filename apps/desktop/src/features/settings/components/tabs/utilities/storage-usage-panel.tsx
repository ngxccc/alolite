import { useCallback, useEffect, useState } from "react";
import { Download, HardDrive, RefreshCw, Trash2 } from "lucide-react";
import { formatIpcError } from "@/shared/api/ipc";
import { useChatStore, useUIStore } from "@/stores";
import { Button } from "@/shared/ui/button";
import { Label } from "@/shared/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { cn } from "cn";
import { SectionHeading, SettingCard } from "../../primitives";
import {
  computeStorageSegments,
  computeStorageTotalBytes,
  formatBytes,
} from "./storage-usage-format";

interface StorageUsageSnapshot {
  database_bytes: number;
  media_cache_bytes: number;
  rendered_cache_bytes: number;
  logs_bytes: number;
}

interface StorageUsagePanelProps {
  /** Optional loader callback; backend IPC wiring lands separately from #334 UI. */
  onLoadUsage?: () => Promise<StorageUsageSnapshot>;
  /** Optional cache cleaner callback returning reclaimed bytes. */
  onClearCache?: () => Promise<number>;
  /** Optional chat history export callback returning the saved destination path or null if cancelled. */
  onExportHistory?: (options: {
    format: "json" | "csv";
    scope: "current" | "all";
  }) => Promise<string | null>;
}

const FORMAT_OPTIONS = [
  { value: "json", label: "JSON (.json)" },
  { value: "csv", label: "CSV (.csv)" },
] as const;

const SCOPE_OPTIONS = [
  { value: "current", label: "Hội thoại đang chọn" },
  { value: "all", label: "Toàn bộ tài khoản" },
] as const;

export function StorageUsagePanel({
  onLoadUsage,
  onClearCache,
  onExportHistory,
}: StorageUsagePanelProps) {
  const showToast = useUIStore((s) => s.showToast);
  const selectedThreadId = useChatStore((s) => s.selectedThreadId);

  const [usage, setUsage] = useState<StorageUsageSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [confirmingClear, setConfirmingClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [exportFormat, setExportFormat] = useState<"json" | "csv">("json");
  const [exportScope, setExportScope] = useState<"current" | "all">(
    selectedThreadId ? "current" : "all",
  );
  const [exporting, setExporting] = useState(false);
  const [lastExportPath, setLastExportPath] = useState<string | null>(null);

  const loadUsage = useCallback(async () => {
    if (!onLoadUsage) return;
    setLoading(true);
    try {
      const next = await onLoadUsage();
      setUsage(next);
    } catch (err) {
      showToast(`Không thể kiểm tra dung lượng: ${formatIpcError(err)}`, "error");
    } finally {
      setLoading(false);
    }
  }, [onLoadUsage, showToast]);

  useEffect(() => {
    if (!onLoadUsage) return;
    void loadUsage();
  }, [onLoadUsage, loadUsage]);

  const handleClearCache = async () => {
    if (!onClearCache) {
      setConfirmingClear(false);
      showToast("Tính năng dọn bộ nhớ đệm đang chờ kết nối IPC phía Core.", "info");
      return;
    }
    setClearing(true);
    try {
      const freedBytes = await onClearCache();
      setConfirmingClear(false);
      showToast(`Đã giải phóng ${formatBytes(freedBytes)} bộ nhớ đệm.`, "success");
      await loadUsage();
    } catch (err) {
      showToast(`Không thể xóa bộ nhớ đệm: ${formatIpcError(err)}`, "error");
    } finally {
      setClearing(false);
    }
  };

  const handleExport = async () => {
    if (!onExportHistory) {
      showToast("Tính năng xuất lịch sử trò chuyện đang chờ kết nối IPC phía Core.", "info");
      return;
    }
    setExporting(true);
    try {
      const path = await onExportHistory({ format: exportFormat, scope: exportScope });
      if (path) {
        setLastExportPath(path);
        showToast(`Đã xuất lịch sử trò chuyện: ${path}`, "success");
      }
    } catch (err) {
      showToast(`Không thể xuất lịch sử: ${formatIpcError(err)}`, "error");
    } finally {
      setExporting(false);
    }
  };

  const segments = usage ? computeStorageSegments(usage) : null;
  const totalBytes = usage ? computeStorageTotalBytes(usage) : 0;

  return (
    <>
      <SectionHeading
        description="Kiểm tra dung lượng lưu trữ cục bộ, dọn bộ nhớ đệm an toàn và xuất lịch sử trò chuyện."
        action={
          onLoadUsage ? (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={loading}
              onClick={() => void loadUsage()}
            >
              <RefreshCw
                className={cn("h-3.5 w-3.5", loading && "animate-spin")}
                aria-hidden="true"
              />
              Làm mới
            </Button>
          ) : null
        }
      >
        Dung lượng &amp; Xuất dữ liệu
      </SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-3 px-4 py-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-medium text-foreground">
              <HardDrive className="h-4 w-4 text-muted-foreground" aria-hidden="true" />
              <span>Tổng dung lượng cục bộ</span>
            </div>
            <span className="text-sm font-semibold text-foreground tabular-nums">
              {usage ? formatBytes(totalBytes) : "Chưa đo"}
            </span>
          </div>

          {segments ? (
            <>
              <div
                className="flex h-2.5 w-full overflow-hidden rounded-full bg-muted"
                aria-hidden="true"
              >
                {segments.map((seg) =>
                  seg.percent > 0 ? (
                    <div
                      key={seg.key}
                      className={cn("h-full transition-[width] duration-300", seg.barClassName)}
                      style={{ width: `${Math.max(seg.percent, 1)}%` }}
                    />
                  ) : null,
                )}
              </div>
              <div className="grid gap-1.5 sm:grid-cols-2">
                {segments.map((seg) => (
                  <div
                    key={seg.key}
                    className="flex items-center justify-between gap-2 rounded-md bg-muted/40 px-2.5 py-1.5 text-xs"
                  >
                    <span className="flex items-center gap-1.5 truncate text-muted-foreground">
                      <span
                        className={cn("h-2 w-2 shrink-0 rounded-full", seg.barClassName)}
                        aria-hidden="true"
                      />
                      <span className="truncate">{seg.label}</span>
                    </span>
                    <span className="shrink-0 font-medium text-foreground tabular-nums">
                      {formatBytes(seg.bytes)}
                    </span>
                  </div>
                ))}
              </div>
            </>
          ) : (
            <p className="text-xs leading-relaxed text-muted-foreground">
              Số liệu dung lượng theo <code className="rounded bg-muted px-1">history.db</code>, bộ
              nhớ đệm media, ảnh thu nhỏ và nhật ký sẽ hiển thị khi lệnh IPC dung lượng được kết
              nối.
            </p>
          )}

          <div className="flex flex-col gap-2 border-t border-border pt-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <p className="text-xs text-muted-foreground">
                Xóa bộ nhớ đệm media và ảnh thu nhỏ. Không xóa lịch sử tin nhắn hay phiên đăng nhập.
              </p>
              {confirmingClear ? (
                <div className="flex items-center gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={clearing}
                    onClick={() => setConfirmingClear(false)}
                  >
                    Hủy
                  </Button>
                  <Button
                    type="button"
                    variant="destructive"
                    size="sm"
                    disabled={clearing}
                    onClick={() => void handleClearCache()}
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                    {clearing ? "Đang xóa…" : "Xác nhận xóa"}
                  </Button>
                </div>
              ) : (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={clearing || !onClearCache}
                  onClick={() => setConfirmingClear(true)}
                >
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  Xóa bộ nhớ đệm
                </Button>
              )}
            </div>
          </div>

          <div className="flex flex-col gap-2.5 border-t border-border pt-3">
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="flex flex-col gap-1.5">
                <Label htmlFor="storage-export-format">Định dạng xuất</Label>
                <Select
                  value={exportFormat}
                  onValueChange={(val) => {
                    if (val === "json" || val === "csv") setExportFormat(val);
                  }}
                >
                  <SelectTrigger id="storage-export-format" className="w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {FORMAT_OPTIONS.map((opt) => (
                      <SelectItem key={opt.value} value={opt.value}>
                        {opt.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              <div className="flex flex-col gap-1.5">
                <Label htmlFor="storage-export-scope">Phạm vi</Label>
                <Select
                  value={exportScope}
                  onValueChange={(val) => {
                    if (val === "current" || val === "all") setExportScope(val);
                  }}
                >
                  <SelectTrigger id="storage-export-scope" className="w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {SCOPE_OPTIONS.map((opt) => (
                      <SelectItem
                        key={opt.value}
                        value={opt.value}
                        disabled={opt.value === "current" && !selectedThreadId}
                      >
                        {opt.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs text-muted-foreground">
                Không bao giờ xuất khóa phiên, cookie hay dữ liệu nhạy cảm.
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={exporting || !onExportHistory}
                onClick={() => void handleExport()}
              >
                <Download className="h-3.5 w-3.5" aria-hidden="true" />
                {exporting ? "Đang xuất…" : "Xuất lịch sử"}
              </Button>
            </div>
            {lastExportPath ? (
              <div className="text-xs text-muted-foreground">
                Đã xuất tại:{" "}
                <code className="rounded bg-muted px-1.5 py-0.5 break-all text-foreground">
                  {lastExportPath}
                </code>
              </div>
            ) : null}
          </div>
        </div>
      </SettingCard>
    </>
  );
}
