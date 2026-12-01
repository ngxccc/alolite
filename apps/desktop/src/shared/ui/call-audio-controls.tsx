import { Mic, Volume2 } from "lucide-react";
import type { AudioDeviceList } from "@/shared/types/ipc.generated";
import { Label } from "@/shared/ui/label";
import { Progress } from "@/shared/ui/progress";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/shared/ui/select";
import { Slider } from "@/shared/ui/slider";
import { Switch } from "@/shared/ui/switch";

export interface CallAudioControlsProps {
  devices: AudioDeviceList;
  micValue: string;
  speakerValue: string;
  autoMic: boolean;
  autoSpeaker: boolean;
  micPct: number;
  speakerPct: number;
  micGainPct: number;
  speakerGainPct: number;
  micLevel: number;
  speakerLevel?: number;
  showSpeakerLevel?: boolean;
  idPrefix?: string;
  onMicChange: (val: string) => void;
  onSpeakerChange: (val: string) => void;
  onAutoMicChange: (checked: boolean) => void;
  onAutoSpeakerChange: (checked: boolean) => void;
  onMicPctChange: (pct: number) => void;
  onSpeakerPctChange: (pct: number) => void;
}

export function CallAudioControls({
  devices,
  micValue,
  speakerValue,
  autoMic,
  autoSpeaker,
  micPct,
  speakerPct,
  micGainPct,
  speakerGainPct,
  micLevel,
  speakerLevel = 0,
  showSpeakerLevel = false,
  idPrefix = "call",
  onMicChange,
  onSpeakerChange,
  onAutoMicChange,
  onAutoSpeakerChange,
  onMicPctChange,
  onSpeakerPctChange,
}: CallAudioControlsProps) {
  const selectedMicDev = devices.inputs.find((d) => d.id === micValue);
  const selectedSpeakerDev = devices.outputs.find((d) => d.id === speakerValue);
  const displayedMicPct = autoMic ? micGainPct : micPct;
  const displayedSpkPct = autoSpeaker ? speakerGainPct : speakerPct;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <span className="flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
          <Mic className="h-3 w-3" aria-hidden="true" />
          Micro
        </span>
        <Select value={micValue} onValueChange={(val) => onMicChange(String(val ?? ""))}>
          <SelectTrigger size="sm" className="w-full min-w-0" aria-label="Chọn micro">
            <SelectValue placeholder="Micro mặc định">
              {selectedMicDev?.name ?? "Micro mặc định"}
            </SelectValue>
          </SelectTrigger>
          <SelectContent
            align="start"
            className="w-max max-w-[min(36rem,calc(100vw-2rem))] min-w-(--anchor-width)"
          >
            {devices.inputs.map((dev) => (
              <SelectItem key={dev.id} value={dev.id} title={dev.name}>
                {dev.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <div className="mt-1 flex flex-col gap-1.5">
          <div className="flex items-center justify-between gap-2">
            <Label
              htmlFor={`${idPrefix}-auto-mic`}
              className="text-[11px] font-normal text-muted-foreground"
            >
              Tự động (AGC)
            </Label>
            <Switch
              id={`${idPrefix}-auto-mic`}
              size="sm"
              checked={autoMic}
              onCheckedChange={onAutoMicChange}
            />
          </div>
          <div className="flex items-center gap-2">
            <span className="text-[11px] text-muted-foreground">
              {autoMic ? "AGC" : "Thủ công"}
            </span>
            <Slider
              min={0}
              max={150}
              step={5}
              disabled={autoMic}
              value={[displayedMicPct]}
              aria-label="Âm lượng micro"
              className="flex-1"
              onValueChange={(v: number | readonly number[]) => {
                const next = Array.isArray(v) ? Number(v[0] ?? 0) : Number(v);
                onMicPctChange(next);
              }}
            />
            <span className="w-9 text-right font-mono text-[11px] text-muted-foreground tabular-nums">
              {displayedMicPct}%
            </span>
          </div>
          <div className="flex items-center gap-2">
            <span className="text-[10px] text-muted-foreground">Mức thu</span>
            <Progress
              value={micLevel}
              aria-label="Mức thu micro"
              className="flex-1 **:data-[slot=progress-indicator]:bg-online **:data-[slot=progress-track]:h-1.5"
            />
            <span className="w-9 text-right font-mono text-[10px] text-muted-foreground tabular-nums">
              {micLevel}%
            </span>
          </div>
        </div>
      </div>

      <div className="flex flex-col gap-1">
        <span className="flex items-center gap-1.5 text-[11px] font-medium text-muted-foreground">
          <Volume2 className="h-3 w-3" aria-hidden="true" />
          Loa
        </span>
        <Select value={speakerValue} onValueChange={(val) => onSpeakerChange(String(val ?? ""))}>
          <SelectTrigger size="sm" className="w-full min-w-0" aria-label="Chọn loa">
            <SelectValue placeholder="Loa mặc định">
              {selectedSpeakerDev?.name ?? "Loa mặc định"}
            </SelectValue>
          </SelectTrigger>
          <SelectContent
            align="start"
            className="w-max max-w-[min(36rem,calc(100vw-2rem))] min-w-(--anchor-width)"
          >
            {devices.outputs.map((dev) => (
              <SelectItem key={dev.id} value={dev.id} title={dev.name}>
                {dev.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <div className="mt-1 flex flex-col gap-1.5">
          <div className="flex items-center justify-between gap-2">
            <Label
              htmlFor={`${idPrefix}-auto-spk`}
              className="text-[11px] font-normal text-muted-foreground"
            >
              Tự động (AGC)
            </Label>
            <Switch
              id={`${idPrefix}-auto-spk`}
              size="sm"
              checked={autoSpeaker}
              onCheckedChange={onAutoSpeakerChange}
            />
          </div>
          <div className="flex items-center gap-2">
            <span className="text-[11px] text-muted-foreground">
              {autoSpeaker ? "AGC" : "Thủ công"}
            </span>
            <Slider
              min={0}
              max={150}
              step={5}
              disabled={autoSpeaker}
              value={[displayedSpkPct]}
              aria-label="Âm lượng loa"
              className="flex-1"
              onValueChange={(v: number | readonly number[]) => {
                const next = Array.isArray(v) ? Number(v[0] ?? 0) : Number(v);
                onSpeakerPctChange(next);
              }}
            />
            <span className="w-9 text-right font-mono text-[11px] text-muted-foreground tabular-nums">
              {displayedSpkPct}%
            </span>
          </div>
          {showSpeakerLevel && (
            <div className="flex items-center gap-2">
              <span className="text-[10px] text-muted-foreground">Mức phát</span>
              <Progress
                value={speakerLevel}
                aria-label="Mức phát loa"
                className="flex-1 **:data-[slot=progress-indicator]:bg-online **:data-[slot=progress-track]:h-1.5"
              />
              <span className="w-9 text-right font-mono text-[10px] text-muted-foreground tabular-nums">
                {speakerLevel}%
              </span>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
