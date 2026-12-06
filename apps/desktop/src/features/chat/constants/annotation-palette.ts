export interface InkSwatch {
  readonly id: string;
  readonly label: string;
  readonly hex: string;
}

export const ANNOTATION_INK_SWATCHES: readonly InkSwatch[] = [
  { id: "red", label: "Đỏ", hex: "#ef4444" },
  { id: "orange", label: "Cam", hex: "#f97316" },
  { id: "yellow", label: "Vàng", hex: "#facc15" },
  { id: "green", label: "Xanh lá", hex: "#22c55e" },
  { id: "blue", label: "Xanh dương", hex: "#3b82f6" },
  { id: "purple", label: "Tím", hex: "#a855f7" },
  { id: "white", label: "Trắng", hex: "#ffffff" },
  { id: "black", label: "Đen", hex: "#18181b" },
];

export const DEFAULT_INK_COLOR = "#ef4444";

export const STROKE_WIDTH_PRESETS = [2, 4, 8] as const;
export type StrokeWidthPreset = (typeof STROKE_WIDTH_PRESETS)[number];

export const FONT_SIZE_PRESETS = [16, 24, 36] as const;
export type FontSizePreset = (typeof FONT_SIZE_PRESETS)[number];

export const DEFAULT_BLUR_BLOCK_SIZE = 12;
