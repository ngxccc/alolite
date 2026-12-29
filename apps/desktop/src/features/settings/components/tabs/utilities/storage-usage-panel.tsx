import { useCallback, useEffect, useRef, useState } from "react";
import { Download, HardDrive, RefreshCw, Trash2 } from "lucide-react";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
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

type ExportFormat = "json" | "csv" | "md";

const FORMAT_OPTIONS = [
  { value: "json", label: "JSON (.json)" },
  { value: "csv", label: "CSV (.csv)" },
  { value: "md", label: "Markdown (.md)" },
] as const;

const SCOPE_OPTIONS = [
  { value: "current", label: "Hội thoại đang chọn" },
  { value: "all", label: "Toàn bộ tài khoản" },
] as const;

function buildDefaultExportFileName(format: ExportFormat, threadId: string | null): string {
  const scopePart = threadId ? threadId.replace(/[^a-zA-Z0-9_-]/g, "_") : "all";
  return `alolite-chat-${scopePart}.${format}`;
}

export function StorageUsagePanel() {
  const showToast = useUIStore((s) => s.showToast);
  const selectedThreadId = useChatStore((s) => s.selectedThreadId);

  const [usage, setUsage] = useState<StorageUsageSnapshot | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [confirmingClear, setConfirmingClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [exportFormat, setExportFormat] = useState<ExportFormat>("json");
  const [exportScope, setExportScope] = useState<"current" | "all">(
    selectedThreadId ? "current" : "all",
  );
  const [exporting, setExporting] = useState(false);
  const [lastExportSummary, setLastExportSummary] = useState<{
    path: string;
    count: number;
  } | null>(null);

  const loadSeqRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const effectiveScope = selectedThreadId ? exportScope : "all";

  const loadUsage = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    setLoading(true);
    setLoadError(null);
    try {
      const next = await getIpcClient().getStorageUsage();
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      setUsage(next);
    } catch (err) {
      if (!mountedRef.current || seq !== loadSeqRef.current) return;
      const msg = formatIpcError(err);
      setLoadError(msg);
      showToast(`Không thể kiểm tra dung lượng: ${msg}`, "error");
    } finally {
      if (mountedRef.current && seq === loadSeqRef.current) {
        setLoading(false);
      }
    }
  }, [showToast]);

  useEffect(() => {
    void loadUsage();
  }, [loadUsage]);

  const handleClearCache = async () => {
    setClearing(true);
    try {
      const freedBytes = await getIpcClient().clearStorageCache();
      if (!mountedRef.current) return;
      setConfirmingClear(false);
      showToast(`Đã giải phóng ${formatBytes(freedBytes)} bộ nhớ đệm.`, "success");
      await loadUsage();
    } catch (err) {
      if (!mountedRef.current) return;
      showToast(`Không thể xóa bộ nhớ đệm: ${formatIpcError(err)}`, "error");
    } finally {
      if (mountedRef.current) {
        setClearing(false);
      }
    }
  };

  const handleExport = async () => {
    setExporting(true);
    try {
      const threadId = effectiveScope === "current" ? selectedThreadId : null;
      const filterName =
        exportFormat === "json" ? "JSON" : exportFormat === "csv" ? "CSV" : "Markdown";
      const destPath = await getIpcClient().pickSaveFile({
        defaultPath: buildDefaultExportFileName(exportFormat, threadId),
        title: "Xuất lịch sử trò chuyện",
        filterName,
        extensions: [exportFormat],
      });
      if (!destPath) return;

      const count = await getIpcClient().exportChatHistory({
        threadId,
        format: exportFormat,
        destPath,
      });
      if (!mountedRef.current) return;
      setLastExportSummary({ path: destPath, count });
      showToast(`Đã xuất ${count} tin nhắn: ${destPath}`, "success");
    } catch (err) {
      if (!mountedRef.current) return;
      showToast(`Không thể xuất lịch sử: ${formatIpcError(err)}`, "error");
    } finally {
      if (mountedRef.current) {
        setExporting(false);
      }
    }
  };

  const segments = usage ? computeStorageSegments(usage) : null;
  const totalBytes = usage ? computeStorageTotalBytes(usage) : 0;

  return (
    <>
      <SectionHeading
        description="Kiểm tra dung lượng lưu trữ cục bộ, dọn bộ nhớ đệm an toàn và xuất lịch sử trò chuyện."
        action={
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
              {usage ? formatBytes(totalBytes) : loading ? "Đang đo…" : "Chưa đo"}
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
                      className={cn(
                        "h-full transition-[width] duration-200 motion-reduce:transition-none",
                        seg.barClassName,
                      )}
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
          ) : loadError ? (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-destructive/30 bg-destructive/5 px-3 py-2 text-xs text-destructive">
              <span>Không thể đọc dung lượng: {loadError}</span>
              <Button type="button" variant="outline" size="sm" onClick={() => void loadUsage()}>
                Thử lại
              </Button>
            </div>
          ) : (
            <p className="text-xs leading-relaxed text-muted-foreground">
              {loading
                ? "Đang tính toán dung lượng bộ nhớ cục bộ…"
                : "Chưa có dữ liệu dung lượng cho phiên hiện tại."}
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
                  disabled={clearing}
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
                  items={FORMAT_OPTIONS}
                  value={exportFormat}
                  onValueChange={(val) => {
                    if (val === "json" || val === "csv" || val === "md") setExportFormat(val);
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
                  items={SCOPE_OPTIONS}
                  value={effectiveScope}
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
                disabled={exporting}
                onClick={() => void handleExport()}
              >
                <Download className="h-3.5 w-3.5" aria-hidden="true" />
                {exporting ? "Đang xuất…" : "Xuất lịch sử"}
              </Button>
            </div>
            {lastExportSummary ? (
              <div className="text-xs text-muted-foreground">
                Đã xuất {lastExportSummary.count} tin nhắn tại:{" "}
                <code className="rounded bg-muted px-1.5 py-0.5 break-all text-foreground">
                  {lastExportSummary.path}
                </code>
              </div>
            ) : null}
          </div>
        </div>
      </SettingCard>
    </>
  );
}
