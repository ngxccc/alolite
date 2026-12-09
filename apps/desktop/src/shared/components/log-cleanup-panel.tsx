import { useCallback, useEffect, useMemo, useState } from "react";
import { CalendarIcon, Check, ChevronsUpDown, FolderOpen, Search, Trash2 } from "lucide-react";
import { clearLogs, formatIpcError, openLogsDir, previewLogCleanup } from "@/shared/commands";
import type {
  LogCategory,
  LogCleanupRequest,
  LogCleanupSummary,
} from "@/shared/types/ipc.generated";
import { Badge } from "@/shared/ui/badge";
import { Button } from "@/shared/ui/button";
import { Calendar } from "@/shared/ui/calendar";
import { Input } from "@/shared/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/shared/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Separator } from "@/shared/ui/separator";
import { useUIStore } from "@/stores";
import { cn } from "cn";

type TimePreset = "all" | "1h" | "24h" | "7d" | "30d" | "custom";

const TIME_PRESETS: readonly { id: TimePreset; label: string; secs: number | null }[] = [
  { id: "all", label: "Tất cả", secs: null },
  { id: "1h", label: "Cũ hơn 1 giờ", secs: 3600 },
  { id: "24h", label: "Cũ hơn 24 giờ", secs: 86_400 },
  { id: "7d", label: "Cũ hơn 7 ngày", secs: 7 * 86_400 },
  { id: "30d", label: "Cũ hơn 30 ngày", secs: 30 * 86_400 },
  { id: "custom", label: "Trước ngày tùy chọn", secs: null },
];

const CATEGORY_OPTIONS: readonly {
  id: LogCategory;
  label: string;
  shortLabel: string;
  hint: string;
}[] = [
  { id: "app", label: "Ứng dụng", shortLabel: "Ứng dụng", hint: "logs/app/" },
  { id: "call", label: "Cuộc gọi", shortLabel: "Cuộc gọi", hint: "logs/call/" },
  { id: "crash", label: "Lỗi Crash", shortLabel: "Lỗi Crash", hint: "logs/crash/" },
  {
    id: "diagnostics",
    label: "Báo cáo chẩn đoán",
    shortLabel: "Chẩn đoán",
    hint: "logs/diagnostics/",
  },
  { id: "dump", label: "Gói HTTP Dump", shortLabel: "HTTP Dump", hint: "logs/dump/" },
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

function formatDateVi(date: Date): string {
  const dd = String(date.getDate()).padStart(2, "0");
  const mm = String(date.getMonth() + 1).padStart(2, "0");
  const yyyy = date.getFullYear();
  return `${dd}/${mm}/${yyyy}`;
}

export interface LogCleanupPanelProps {
  onCleared?: (summary: LogCleanupSummary) => void;
  compact?: boolean;
}

export function LogCleanupPanel({ onCleared, compact = false }: LogCleanupPanelProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [preset, setPreset] = useState<TimePreset>("all");
  const [customDate, setCustomDate] = useState<Date | undefined>(undefined);
  const [datePickerOpen, setDatePickerOpen] = useState(false);
  const [selectedCategories, setSelectedCategories] = useState<LogCategory[]>(DEFAULT_CATEGORIES);
  const [categoryOpen, setCategoryOpen] = useState(false);
  const [categoryQuery, setCategoryQuery] = useState("");
  const [preview, setPreview] = useState<LogCleanupSummary | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [clearing, setClearing] = useState(false);

  const selectedPreset = useMemo(
    () =>
      TIME_PRESETS.find((item) => item.id === preset) ?? {
        id: "all" as const,
        label: "Tất cả",
        secs: null,
      },
    [preset],
  );

  const filteredCategories = useMemo(() => {
    const q = categoryQuery.trim().toLowerCase();
    if (!q) return CATEGORY_OPTIONS;
    return CATEGORY_OPTIONS.filter(
      (opt) =>
        opt.label.toLowerCase().includes(q) ||
        opt.shortLabel.toLowerCase().includes(q) ||
        opt.hint.toLowerCase().includes(q) ||
        opt.id.toLowerCase().includes(q),
    );
  }, [categoryQuery]);

  const categorySummary = useMemo(() => {
    if (selectedCategories.length === 0) return "Chọn loại log…";
    if (selectedCategories.length === ALL_CATEGORIES.length) {
      return `Tất cả loại log (${ALL_CATEGORIES.length}/${ALL_CATEGORIES.length})`;
    }
    return CATEGORY_OPTIONS.filter((opt) => selectedCategories.includes(opt.id))
      .map((opt) => opt.shortLabel)
      .join(", ");
  }, [selectedCategories]);

  const request = useMemo<LogCleanupRequest | null>(() => {
    if (selectedCategories.length === 0) return null;
    if (preset === "custom") {
      if (!customDate) return null;
      const startOfDay = new Date(
        customDate.getFullYear(),
        customDate.getMonth(),
        customDate.getDate(),
        0,
        0,
        0,
        0,
      );
      return {
        categories: selectedCategories,
        older_than_secs: null,
        before_unix_secs: Math.floor(startOfDay.getTime() / 1000),
        clear_active_session: true,
      };
    }
    return {
      categories: selectedCategories,
      older_than_secs: selectedPreset.secs,
      before_unix_secs: null,
      clear_active_session: true,
    };
  }, [preset, customDate, selectedCategories, selectedPreset]);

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

  const handlePresetChange = (value: string | null) => {
    if (!value) return;
    const next = value as TimePreset;
    setPreset(next);
    if (next === "custom" && !customDate) {
      setDatePickerOpen(true);
    }
  };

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
        <div className="flex flex-wrap items-center gap-2">
          <Select value={preset} onValueChange={handlePresetChange}>
            <SelectTrigger size="sm" aria-label="Mốc thời gian cần xóa" className="w-48 text-xs">
              <SelectValue>{selectedPreset.label}</SelectValue>
            </SelectTrigger>
            <SelectContent align="start">
              {TIME_PRESETS.map((item) => (
                <SelectItem key={item.id} value={item.id} className="text-xs">
                  {item.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>

          {preset === "custom" ? (
            <Popover open={datePickerOpen} onOpenChange={setDatePickerOpen}>
              <PopoverTrigger
                render={
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="h-7 min-w-36 justify-between gap-2 text-xs font-normal tabular-nums"
                  />
                }
              >
                <span className={customDate ? "text-foreground" : "text-muted-foreground"}>
                  {customDate ? formatDateVi(customDate) : "Chọn ngày…"}
                </span>
                <CalendarIcon
                  className="h-3.5 w-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
              </PopoverTrigger>
              <PopoverContent className="w-auto p-0" align="start">
                <Calendar
                  mode="single"
                  selected={customDate}
                  onSelect={(day) => {
                    setCustomDate(day);
                    if (day) {
                      setDatePickerOpen(false);
                    }
                  }}
                />
              </PopoverContent>
            </Popover>
          ) : null}
        </div>
      </div>

      <div className="flex flex-col gap-1.5">
        <div className="flex items-center justify-between gap-2">
          <span className="text-xs font-medium text-foreground">Loại log cần xóa</span>
          <div className="flex items-center gap-1">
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

        <Popover
          open={categoryOpen}
          onOpenChange={(open) => {
            setCategoryOpen(open);
            if (!open) setCategoryQuery("");
          }}
        >
          <PopoverTrigger
            render={
              <Button
                type="button"
                variant="outline"
                size="sm"
                role="combobox"
                aria-expanded={categoryOpen}
                aria-label="Chọn loại log cần xóa"
                className="h-8 w-full max-w-sm justify-between gap-2 text-xs font-normal"
              />
            }
          >
            <span
              className={cn(
                "truncate",
                selectedCategories.length === 0 ? "text-muted-foreground" : "text-foreground",
              )}
            >
              {categorySummary}
            </span>
            <ChevronsUpDown
              className="h-3.5 w-3.5 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
          </PopoverTrigger>
          <PopoverContent className="w-72 p-0" align="start">
            <div className="border-b border-border p-2">
              <div className="relative">
                <Search
                  className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground"
                  aria-hidden="true"
                />
                <Input
                  value={categoryQuery}
                  onChange={(e) => setCategoryQuery(e.target.value)}
                  placeholder="Tìm loại log…"
                  className="h-7 pl-8 text-xs"
                />
              </div>
            </div>
            <div className="flex flex-col gap-0.5 p-1">
              {filteredCategories.length === 0 ? (
                <div className="px-2 py-3 text-center text-xs text-muted-foreground">
                  Không tìm thấy loại log phù hợp.
                </div>
              ) : (
                filteredCategories.map((opt) => {
                  const selected = selectedCategories.includes(opt.id);
                  return (
                    <Button
                      key={opt.id}
                      type="button"
                      variant="ghost"
                      size="sm"
                      className={cn(
                        "h-8 w-full justify-between gap-2 px-2 text-xs font-normal",
                        selected ? "bg-accent/60 text-accent-foreground" : "text-foreground",
                      )}
                      onClick={() => toggleCategory(opt.id)}
                    >
                      <span className="flex min-w-0 items-center gap-2 truncate">
                        <Check
                          className={cn(
                            "h-3.5 w-3.5 shrink-0 text-primary",
                            selected ? "opacity-100" : "opacity-0",
                          )}
                          aria-hidden="true"
                        />
                        <span className="truncate">{opt.label}</span>
                      </span>
                      <span className="shrink-0 text-[11px] text-muted-foreground">{opt.hint}</span>
                    </Button>
                  );
                })
              )}
            </div>
            <Separator />
            <div className="flex items-center justify-between gap-1 p-1">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="h-7 px-2 text-xs text-muted-foreground"
                onClick={() => setSelectedCategories(DEFAULT_CATEGORIES)}
              >
                Mặc định
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="h-7 px-2 text-xs text-muted-foreground"
                onClick={() => setSelectedCategories(allSelected ? [] : ALL_CATEGORIES)}
              >
                {allSelected ? "Bỏ chọn hết" : "Chọn tất cả"}
              </Button>
            </div>
          </PopoverContent>
        </Popover>

        {selectedCategories.length > 0 ? (
          <div className="flex flex-wrap gap-1 pt-0.5">
            {CATEGORY_OPTIONS.filter((opt) => selectedCategories.includes(opt.id)).map((opt) => (
              <Badge
                key={opt.id}
                variant="secondary"
                className="text-[11px] font-normal"
                title={opt.hint}
              >
                {opt.shortLabel}
              </Badge>
            ))}
          </div>
        ) : null}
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
