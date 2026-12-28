/**
 * Presets and dimmer bounds for global and per-thread chat wallpapers (#333).
 */

export const WALLPAPER_STORAGE_KEY = "alolite.appearance.chatWallpapers";
export const WALLPAPER_CHANGED_EVENT = "alolite:chat-wallpaper-changed";
export const MIN_WALLPAPER_DIMMER_PCT = 0;
export const MAX_WALLPAPER_DIMMER_PCT = 85;
export const DEFAULT_WALLPAPER_DIMMER_PCT = 35;

export const WALLPAPER_PRESETS = [
  { id: "default", label: "Mặc định", previewClassName: "bg-canvas" },
  {
    id: "ocean",
    label: "Đại dương",
    previewClassName: "bg-linear-to-br from-primary/25 via-chart-2/20 to-chart-3/25",
  },
  {
    id: "sunset",
    label: "Hoàng hôn",
    previewClassName: "bg-linear-to-br from-warning/25 via-chart-4/20 to-destructive/20",
  },
  {
    id: "forest",
    label: "Rừng xanh",
    previewClassName: "bg-linear-to-br from-success/25 via-chart-2/20 to-accent/30",
  },
  {
    id: "lavender",
    label: "Oải hương",
    previewClassName: "bg-linear-to-br from-chart-5/25 via-primary/15 to-secondary/40",
  },
  {
    id: "avatar_blur",
    label: "Làm mờ ảnh đại diện",
    previewClassName: "bg-muted",
  },
] as const;
