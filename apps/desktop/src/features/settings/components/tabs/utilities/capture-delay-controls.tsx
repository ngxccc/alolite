import { useState } from "react";
import { RotateCcw } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import {
  DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS,
  DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS,
  MAX_CAPTURE_DELAY_MS,
  MIN_CAPTURE_DELAY_MS,
} from "@/shared/utils/capture-delay-prefs.constants";
import {
  clampCaptureDelayMs,
  loadCaptureDelayPrefs,
  saveCaptureDelayPrefs,
} from "@/shared/utils/capture-delay-prefs";

export function CaptureDelayControls() {
  const [prefs, setPrefs] = useState(() => loadCaptureDelayPrefs());

  const updateField = (field: "withWindowMs" | "hideWindowMs", raw: string) => {
    const fallback =
      field === "withWindowMs"
        ? DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS
        : DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS;
    const nextValue = raw.trim() === "" ? 0 : clampCaptureDelayMs(raw, fallback);
    const saved = saveCaptureDelayPrefs({
      ...prefs,
      [field]: nextValue,
    });
    setPrefs(saved);
  };

  const resetDefaults = () => {
    const saved = saveCaptureDelayPrefs({
      withWindowMs: DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS,
      hideWindowMs: DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS,
    });
    setPrefs(saved);
  };

  const isDefault =
    prefs.withWindowMs === DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS &&
    prefs.hideWindowMs === DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS;

  return (
    <div className="flex flex-col gap-3 px-4 py-3">
      <div className="grid gap-3 sm:grid-cols-2">
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="capture-delay-with-window">Độ trễ giữ cửa sổ AloLite (ms)</Label>
          <Input
            id="capture-delay-with-window"
            type="number"
            min={MIN_CAPTURE_DELAY_MS}
            max={MAX_CAPTURE_DELAY_MS}
            step={50}
            value={prefs.withWindowMs}
            onChange={(e) => updateField("withWindowMs", e.target.value)}
            className="tabular-nums"
          />
          <span className="text-xs text-muted-foreground">
            0–10.000 ms (mặc định {DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS} ms)
          </span>
        </div>

        <div className="flex flex-col gap-1.5">
          <Label htmlFor="capture-delay-hide-window">Độ trễ ẩn cửa sổ AloLite (ms)</Label>
          <Input
            id="capture-delay-hide-window"
            type="number"
            min={MIN_CAPTURE_DELAY_MS}
            max={MAX_CAPTURE_DELAY_MS}
            step={50}
            value={prefs.hideWindowMs}
            onChange={(e) => updateField("hideWindowMs", e.target.value)}
            className="tabular-nums"
          />
          <span className="text-xs text-muted-foreground">
            0–10.000 ms (mặc định {DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS} ms)
          </span>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-xs text-muted-foreground">
          Giúp hiệu ứng ẩn/hiện cửa sổ trên Wayland/X11 hoàn tất trước khi chụp.
        </span>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          disabled={isDefault}
          onClick={resetDefaults}
        >
          <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
          Đặt lại mặc định
        </Button>
      </div>
    </div>
  );
}
