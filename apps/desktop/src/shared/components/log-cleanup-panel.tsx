import { useCallback, useEffect, useMemo, useState } from "react";
import { FolderOpen, Trash2 } from "lucide-react";
import { clearLogs, formatIpcError, openLogsDir, previewLogCleanup } from "@/shared/commands";
import type {
  LogCategory,
  LogCleanupRequest,
  LogCleanupSummary,
} from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { useUIStore } from "@/stores";
import { cn } from "cn";

type TimePreset = "all" | "1h" | "24h" | "7d" | "30d" | "custom";

const TIME_PRESETS: readonly { id: TimePreset; label: string; secs: number | null }[] = [
  { id: "all", label: "Tất cả", secs: null },
  { id: "1h", label: "Cũ hơn 1 giờ", secs: 3600 },
  { id: "24h", label: "Cũ hơn 24 giờ", secs: 86_400 },
  { id: "7d", label: "Cũ hơn 7 ngày", secs: 7 * 86_400 },
  { id: "30d", label: "Cũ hơn 30 ngày", secs: 30 * 86_400 },
  { id: "custom", label: "Trước ngày…", secs: null },
];

const CATEGORY_OPTIONS: readonly { id: LogCategory; label: string; hint: string }[] = [
  { id: "app", label: "Ứng dụng (App)", hint: "logs/app/" },
  { id: "call", label: "Cuộc gọi (Call)", hint: "logs/call/" },
  { id: "crash", label: "Lỗi Crash", hint: "logs/crash/" },
  { id: "diagnostics", label: "Báo cáo chẩn đoán", hint: "logs/diagnostics/" },
  { id: "dump", label: "Gói HTTP Dump", hint: "logs/dump/" },
];

const DEFAULT_CATEGORIES: LogCategory[] = ["app", "call", "crash"];
const ALL_CATEGORIES: LogCategory[] = ["app", "call", "crash", "diagnostics", "dump"];

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
  }
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
  }
  if (bytes >= 1024) {
    return `${(bytes / 1024).toFixed(1)} KiB`;
  }
  return `${bytes} B`;
}

export interface LogCleanupPanelProps {
  onCleared?: (summary: LogCleanupSummary) => void;
  compact?: boolean;
}

export function LogCleanupPanel({ onCleared, compact = false }: LogCleanupPanelProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [preset, setPreset] = useState<TimePreset>("all");
  const [customDate, setCustomDate] = useState<string>("");
  const [selectedCategories, setSelectedCategories] = useState<LogCategory[]>(DEFAULT_CATEGORIES);
  const [preview, setPreview] = useState<LogCleanupSummary | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [clearing, setClearing] = useState(false);

  const request = useMemo<LogCleanupRequest | null>(() => {
    if (selectedCategories.length === 0) return null;
    if (preset === "custom") {
      if (!customDate) return null;
      const ms = new Date(`${customDate}T00:00:00`).getTime();
      if (Number.isNaN(ms)) return null;
      return {
        categories: selectedCategories,
        older_than_secs: null,
        before_unix_secs: Math.floor(ms / 1000),
        clear_active_session: true,
      };
    }
    const found = TIME_PRESETS.find((p) => p.id === preset);
    return {
      categories: selectedCategories,
      older_than_secs: found?.secs ?? null,
      before_unix_secs: null,
      clear_active_session: true,
    };
  }, [preset, customDate, selectedCategories]);

  const refreshPreview = useCallback(async (req: LogCleanupRequest | null) => {
    if (!req) {
      setPreview(null);
      return;
    }
    setLoadingPreview(true);
    try {
      const res = await previewLogCleanup(req);
      setPreview(res);
    } catch {
      setPreview(null);
    } finally {
      setLoadingPreview(false);
    }
  }, []);

  useEffect(() => {
    void refreshPreview(request);
  }, [request, refreshPreview]);

  const toggleCategory = (cat: LogCategory) => {
    setSelectedCategories((prev) =>
      prev.includes(cat) ? prev.filter((c) => c !== cat) : [...prev, cat],
    );
  };

  const allSelected = selectedCategories.length === ALL_CATEGORIES.length;

  const handleClear = async () => {
    if (!request) return;
    setClearing(true);
    try {
      const summary = await clearLogs(request);
      const parts = [
        `Đã xóa ${summary.deleted_files} tệp log (${formatBytes(summary.freed_bytes)})`,
      ];
      if (summary.skipped_files > 0) {
        parts.push(`bỏ qua ${summary.skipped_files} tệp đang mở`);
      }
      if (summary.rotated_active_session) {
        parts.push("đã mở tệp phiên mới sạch");
      }
      showToast(parts.join(" · "), "success");
      onCleared?.(summary);
      await refreshPreview(request);
    } catch (err) {
      showToast(`Không thể xóa log: ${formatIpcError(err)}`, "error");
    } finally {
      setClearing(false);
    }
  };

  return (
    <div className={cn("flex flex-col gap-3", compact ? "text-xs" : "")}>
      <div className="flex flex-col gap-1.5">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-medium text-foreground">Mốc thời gian cần xóa</span>
          {preview ? (
            <Badge variant="secondary" className="tabular-nums">
              {loadingPreview
                ? "Đang tính…"
                : `${preview.matched_files} tệp · ${formatBytes(preview.freed_bytes)}`}
            </Badge>
          ) : null}
        </div>
        <div className="flex flex-wrap gap-1.5">
          {TIME_PRESETS.map((item) => (
            <Button
              key={item.id}
              type="button"
              size="sm"
              variant={preset === item.id ? "default" : "outline"}
              className="h-7 px-2.5 text-xs"
              onClick={() => setPreset(item.id)}
            >
              {item.label}
            </Button>
          ))}
        </div>
        {preset === "custom" ? (
          <div className="flex items-center gap-2 pt-1">
            <span className="text-xs text-muted-foreground">Xóa tệp sửa đổi trước ngày:</span>
            <Input
              type="date"
              value={customDate}
              onChange={(e) => setCustomDate(e.target.value)}
              className="h-7 w-44 text-xs"
            />
          </div>
        ) : null}
      </div>

      <div className="flex flex-col gap-1.5">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-medium text-foreground">Loại log cần xóa</span>
          <div className="flex items-center gap-1.5">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="h-6 px-2 text-xs"
              onClick={() => setSelectedCategories(DEFAULT_CATEGORIES)}
            >
              Mặc định
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="h-6 px-2 text-xs"
              onClick={() =>
                setSelectedCategories(allSelected ? DEFAULT_CATEGORIES : ALL_CATEGORIES)
              }
            >
              {allSelected ? "Bỏ chọn bớt" : "Chọn tất cả"}
            </Button>
          </div>
        </div>
        <div className="flex flex-wrap gap-1.5">
          {CATEGORY_OPTIONS.map((opt) => {
            const active = selectedCategories.includes(opt.id);
            return (
              <Button
                key={opt.id}
                type="button"
                size="sm"
                variant={active ? "secondary" : "outline"}
                className={cn(
                  "h-7 gap-1.5 px-2.5 text-xs",
                  active ? "border-primary/40 bg-primary/10 text-primary" : "text-muted-foreground",
                )}
                title={opt.hint}
                onClick={() => toggleCategory(opt.id)}
              >
                <span>{opt.label}</span>
              </Button>
            );
          })}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2 pt-0.5">
        <Button
          type="button"
          variant="destructive"
          size="sm"
          disabled={clearing || !request || (preview !== null && preview.matched_files === 0)}
          onClick={() => void handleClear()}
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          {clearing ? "Đang xóa…" : "Xóa log đã chọn"}
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => {
            void openLogsDir().catch((err) =>
              showToast(`Không thể mở thư mục logs: ${formatIpcError(err)}`, "error"),
            );
          }}
        >
          <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
          Mở thư mục logs
        </Button>
      </div>
    </div>
  );
}
