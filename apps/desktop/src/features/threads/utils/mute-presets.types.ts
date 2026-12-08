export type MuteDurationPresetId = "15m" | "1h" | "4h" | "until_8am" | "indefinite";

export interface MuteDurationPreset {
  readonly id: MuteDurationPresetId;
  readonly label: string;
}
