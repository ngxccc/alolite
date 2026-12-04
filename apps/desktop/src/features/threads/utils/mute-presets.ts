export interface MuteDurationOption {
  id: "15m" | "1h" | "4h" | "until_8am" | "indefinite";
  label: string;
  durationSec: number;
}

export function secondsUntilNext8Am(now: Date = new Date()): number {
  const target = new Date(now.getTime());
  target.setHours(8, 0, 0, 0);
  if (target.getTime() <= now.getTime()) {
    target.setDate(target.getDate() + 1);
  }
  return Math.max(60, Math.round((target.getTime() - now.getTime()) / 1000));
}

export function buildMuteDurationOptions(now: Date = new Date()): MuteDurationOption[] {
  return [
    { id: "15m", label: "Trong 15 phút", durationSec: 900 },
    { id: "1h", label: "Trong 1 giờ", durationSec: 3600 },
    { id: "4h", label: "Trong 4 giờ", durationSec: 14400 },
    { id: "until_8am", label: "Cho đến 8:00 sáng", durationSec: secondsUntilNext8Am(now) },
    { id: "indefinite", label: "Cho đến khi được mở lại", durationSec: -1 },
  ];
}

export function computeMuteUntilSec(
  durationSec: number,
  nowSec: number = Math.floor(Date.now() / 1000),
): number {
  return durationSec > 0 ? nowSec + durationSec : -1;
}
