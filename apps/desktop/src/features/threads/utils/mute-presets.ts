export type MuteDurationPresetId = "15m" | "1h" | "4h" | "until_8am" | "indefinite";

export interface MuteDurationPreset {
  readonly id: MuteDurationPresetId;
  readonly label: string;
}

export const MUTE_DURATION_PRESETS: readonly MuteDurationPreset[] = [
  { id: "15m", label: "Trong 15 phút" },
  { id: "1h", label: "Trong 1 giờ" },
  { id: "4h", label: "Trong 4 giờ" },
  { id: "until_8am", label: "Cho đến 8:00 sáng" },
  { id: "indefinite", label: "Cho đến khi được mở lại" },
];

export function secondsUntilNext8Am(now: Date = new Date()): number {
  const target = new Date(now.getTime());
  target.setHours(8, 0, 0, 0);
  if (target.getTime() <= now.getTime()) {
    target.setDate(target.getDate() + 1);
  }
  return Math.max(60, Math.round((target.getTime() - now.getTime()) / 1000));
}

export function resolveMuteDurationSec(
  presetId: MuteDurationPresetId,
  now: Date = new Date(),
): number {
  switch (presetId) {
    case "15m":
      return 900;
    case "1h":
      return 3600;
    case "4h":
      return 14400;
    case "until_8am":
      return secondsUntilNext8Am(now);
    case "indefinite":
      return -1;
  }
}

export function computeMuteUntilSec(
  durationSec: number,
  nowSec: number = Math.floor(Date.now() / 1000),
): number {
  return durationSec > 0 ? nowSec + durationSec : -1;
}
