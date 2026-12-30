import { useRef, useState } from "react";
import { ImagePlus, RotateCcw } from "lucide-react";
import { useUIStore } from "@/stores";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Label } from "@/shared/ui/label";
import { Slider } from "@/shared/ui/slider";
import { cn } from "cn";
import {
  DEFAULT_WALLPAPER_DIMMER_PCT,
  MAX_WALLPAPER_DIMMER_PCT,
  MAX_WALLPAPER_IMAGE_BYTES,
  MIN_WALLPAPER_DIMMER_PCT,
  WALLPAPER_PRESETS,
} from "@/shared/utils/chat-wallpaper.constants";
import {
  clampWallpaperDimmer,
  defaultWallpaperConfig,
  loadWallpaperStore,
  saveWallpaperStore,
} from "@/shared/utils/chat-wallpaper";
import { SectionHeading, SettingCard } from "../../primitives";

export function ChatWallpaperSettings() {
  const showToast = useUIStore((s) => s.showToast);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [store, setStore] = useState(() => loadWallpaperStore());
  const globalCfg = store.global;

  const persistStore = (next: typeof store): boolean => {
    const saved = saveWallpaperStore(next);
    if (!saved) {
      showToast("Không thể lưu hình nền (có thể vượt quá dung lượng bộ nhớ cục bộ).", "error");
      return false;
    }
    setStore(next);
    return true;
  };

  const updateGlobal = (patch: Partial<typeof globalCfg>): boolean => {
    return persistStore({
      ...store,
      global: { ...store.global, ...patch },
    });
  };

  const handleFileSelected = (file: File | undefined) => {
    if (!file) return;
    if (!file.type.startsWith("image/") || file.type === "image/svg+xml") {
      showToast("Vui lòng chọn tệp hình ảnh hợp lệ (PNG, JPG, WebP, GIF).", "error");
      return;
    }
    if (file.size > MAX_WALLPAPER_IMAGE_BYTES) {
      showToast("Ảnh nền quá lớn (tối đa 2 MB).", "error");
      return;
    }
    const reader = new FileReader();
    reader.addEventListener("load", () => {
      if (typeof reader.result === "string") {
        const ok = updateGlobal({ customImageUrl: reader.result, presetId: "default" });
        if (ok) {
          showToast("Đã cập nhật ảnh nền cuộc trò chuyện.", "success");
        }
      }
    });
    reader.addEventListener("error", () => {
      showToast("Không thể đọc tệp ảnh nền đã chọn.", "error");
    });
    reader.readAsDataURL(file);
  };

  const isDefault =
    globalCfg.presetId === "default" &&
    !globalCfg.customImageUrl &&
    globalCfg.dimmerPercent === DEFAULT_WALLPAPER_DIMMER_PCT;

  return (
    <>
      <SectionHeading
        description="Áp dụng hình nền mặc định cho các cuộc trò chuyện kèm lớp phủ tăng độ tương phản."
        action={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={isDefault}
            onClick={() => {
              persistStore({ ...store, global: defaultWallpaperConfig() });
            }}
          >
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            Đặt lại
          </Button>
        }
      >
        Hình nền cuộc trò chuyện
      </SectionHeading>
      <SettingCard>
        <div className="flex flex-col gap-4 px-4 py-3.5">
          <div className="grid grid-cols-3 gap-2.5 sm:grid-cols-6">
            {WALLPAPER_PRESETS.map((preset) => {
              const active = !globalCfg.customImageUrl && globalCfg.presetId === preset.id;
              return (
                <Button
                  key={preset.id}
                  type="button"
                  variant="ghost"
                  className={cn(
                    "flex h-auto flex-col items-center gap-1.5 rounded-lg border p-2 text-center",
                    active
                      ? "border-primary bg-primary/5"
                      : "border-border hover:border-muted-foreground",
                  )}
                  onClick={() => updateGlobal({ presetId: preset.id, customImageUrl: null })}
                >
                  <span
                    className={cn(
                      "h-8 w-full rounded-md border border-border/60",
                      preset.previewClassName,
                    )}
                    aria-hidden="true"
                  />
                  <span className="line-clamp-1 text-[11px] font-medium text-foreground">
                    {preset.label}
                  </span>
                </Button>
              );
            })}
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
            <div className="flex items-center gap-2">
              <Input
                ref={fileInputRef}
                id="chat-wallpaper-file"
                type="file"
                accept="image/png,image/jpeg,image/webp,image/gif,image/avif,image/bmp"
                className="sr-only"
                onChange={(e) => {
                  handleFileSelected(e.target.files?.[0]);
                  e.target.value = "";
                }}
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => fileInputRef.current?.click()}
              >
                <ImagePlus className="h-3.5 w-3.5" aria-hidden="true" />
                Chọn ảnh từ máy
              </Button>
              {globalCfg.customImageUrl ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => updateGlobal({ customImageUrl: null })}
                >
                  Gỡ ảnh tùy chỉnh
                </Button>
              ) : null}
            </div>
          </div>

          <div className="flex flex-col gap-2 border-t border-border pt-3">
            <div className="flex items-center justify-between gap-2 text-xs">
              <Label htmlFor="chat-wallpaper-dimmer">Độ phủ tối tăng tương phản</Label>
              <span className="font-medium text-foreground tabular-nums">
                {globalCfg.dimmerPercent}%
              </span>
            </div>
            <Slider
              id="chat-wallpaper-dimmer"
              min={MIN_WALLPAPER_DIMMER_PCT}
              max={MAX_WALLPAPER_DIMMER_PCT}
              step={5}
              value={[globalCfg.dimmerPercent]}
              onValueChange={(vals: unknown) => {
                const raw: unknown = Array.isArray(vals) ? vals[0] : vals;
                updateGlobal({ dimmerPercent: clampWallpaperDimmer(raw) });
              }}
            />
          </div>
        </div>
      </SettingCard>
    </>
  );
}
