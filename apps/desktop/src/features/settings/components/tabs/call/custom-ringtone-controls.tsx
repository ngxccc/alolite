import { useEffect, useRef, useState } from "react";
import { Music, Play, RotateCcw, Square } from "lucide-react";
import { useUIStore } from "@/stores";
import { Button } from "@/shared/ui/button";
import { Input } from "@/shared/ui/input";
import { Separator } from "@/shared/ui/separator";
import { startIncomingRingtone } from "@/shared/lib/ringtone";
import {
  CUSTOM_RINGTONE_ACCEPT,
  MAX_CUSTOM_RINGTONE_BYTES,
} from "@/shared/lib/custom-ringtone.constants";
import {
  isAllowedRingtoneFileName,
  loadCustomRingtonePrefs,
  playAudioPreview,
  saveCustomRingtonePrefs,
} from "@/shared/lib/custom-ringtone";

interface CustomRingtoneControlsProps {
  enabled: boolean;
  volumePct: number;
}

export function CustomRingtoneControls({ enabled, volumePct }: CustomRingtoneControlsProps) {
  const showToast = useUIStore((s) => s.showToast);
  const [prefs, setPrefs] = useState(() => loadCustomRingtonePrefs());
  const prefsRef = useRef(prefs);
  prefsRef.current = prefs;
  const [playingSlot, setPlayingSlot] = useState<"ringtone" | "ringback" | null>(null);
  const stopRef = useRef<(() => void) | null>(null);
  const ringtoneInputRef = useRef<HTMLInputElement | null>(null);
  const ringbackInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    return () => {
      stopRef.current?.();
      stopRef.current = null;
    };
  }, []);

  const stopPreview = () => {
    stopRef.current?.();
    stopRef.current = null;
    setPlayingSlot(null);
  };

  const persistPrefs = (next: typeof prefs): boolean => {
    if (!saveCustomRingtonePrefs(next)) {
      showToast("Không thể lưu tệp âm thanh (có thể vượt dung lượng bộ nhớ cục bộ).", "error");
      return false;
    }
    prefsRef.current = next;
    setPrefs(next);
    return true;
  };

  const handleSelectFile = (slot: "ringtone" | "ringback", file: File | undefined) => {
    if (!file) return;
    if (!isAllowedRingtoneFileName(file.name)) {
      showToast("Chỉ hỗ trợ tệp âm thanh WAV, MP3, OGG, FLAC hoặc OPUS.", "error");
      return;
    }
    if (file.size > MAX_CUSTOM_RINGTONE_BYTES) {
      showToast("Tệp âm thanh quá lớn (tối đa 2 MB).", "error");
      return;
    }
    const reader = new FileReader();
    reader.addEventListener("load", () => {
      if (typeof reader.result === "string") {
        const ok = persistPrefs({
          ...prefsRef.current,
          [slot]: { fileName: file.name, dataUrl: reader.result },
        });
        if (ok) {
          showToast(
            `Đã đặt ${slot === "ringtone" ? "nhạc chuông" : "nhạc chờ"}: ${file.name}`,
            "success",
          );
        }
      }
    });
    reader.addEventListener("error", () => {
      showToast("Không thể đọc tệp âm thanh đã chọn.", "error");
    });
    reader.readAsDataURL(file);
  };

  const handleReset = (slot: "ringtone" | "ringback") => {
    if (playingSlot === slot) stopPreview();
    persistPrefs({ ...prefsRef.current, [slot]: null });
  };

  const handlePreview = (slot: "ringtone" | "ringback") => {
    if (playingSlot === slot) {
      stopPreview();
      return;
    }
    stopPreview();
    const entry = prefs[slot];
    setPlayingSlot(slot);
    if (entry) {
      stopRef.current = playAudioPreview(entry.dataUrl, volumePct, () =>
        startIncomingRingtone({ enabled: true, volumePct, singleBurst: true }),
      );
    } else {
      stopRef.current = startIncomingRingtone({ enabled: true, volumePct, singleBurst: true });
    }
  };

  const renderSlot = (
    slot: "ringtone" | "ringback",
    label: string,
    inputRef: React.RefObject<HTMLInputElement | null>,
  ) => {
    const entry = prefs[slot];
    const isPlaying = playingSlot === slot;
    return (
      <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2 text-sm text-foreground">
            <Music className="h-4 w-4 shrink-0 text-muted-foreground" aria-hidden="true" />
            <span className="truncate">{label}</span>
          </div>
          <p className="truncate pl-6 text-xs text-muted-foreground">
            {entry ? entry.fileName : "Mặc định (âm tổng hợp)"}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          <Input
            ref={inputRef}
            id={`custom-${slot}-file`}
            type="file"
            accept={CUSTOM_RINGTONE_ACCEPT}
            className="sr-only"
            onChange={(e) => {
              handleSelectFile(slot, e.target.files?.[0]);
              e.target.value = "";
            }}
          />
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!enabled}
            onClick={() => inputRef.current?.click()}
          >
            Chọn tệp
          </Button>
          <Button
            type="button"
            variant="outline"
            size="icon-sm"
            aria-label={isPlaying ? `Dừng nghe thử ${label}` : `Nghe thử ${label}`}
            disabled={!enabled}
            onClick={() => handlePreview(slot)}
          >
            {isPlaying ? (
              <Square className="h-3.5 w-3.5" aria-hidden="true" />
            ) : (
              <Play className="h-3.5 w-3.5" aria-hidden="true" />
            )}
          </Button>
          {entry ? (
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label={`Đặt lại ${label} về mặc định`}
              onClick={() => handleReset(slot)}
            >
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          ) : null}
        </div>
      </div>
    );
  };

  return (
    <>
      <Separator />
      {renderSlot("ringtone", "Tệp nhạc chuông tùy chỉnh", ringtoneInputRef)}
      <Separator />
      {renderSlot("ringback", "Tệp nhạc chờ cuộc gọi đi", ringbackInputRef)}
    </>
  );
}
