import type { MuteDurationPresetId } from "./mute-presets.types";
export type { MuteDurationPresetId, MuteDurationPreset } from "./mute-presets.types";
export { MUTE_DURATION_PRESETS } from "./mute-presets.constants";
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
