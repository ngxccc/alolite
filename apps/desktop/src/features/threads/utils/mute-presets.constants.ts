import type { MuteDurationPreset } from "./mute-presets.types";

export const MUTE_DURATION_PRESETS: readonly MuteDurationPreset[] = [
  { id: "15m", label: "Trong 15 phút" },
  { id: "1h", label: "Trong 1 giờ" },
  { id: "4h", label: "Trong 4 giờ" },
  { id: "until_8am", label: "Cho đến 8:00 sáng" },
  { id: "indefinite", label: "Cho đến khi được mở lại" },
];
