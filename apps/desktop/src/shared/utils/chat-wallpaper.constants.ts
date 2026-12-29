/**
 * Presets and dimmer bounds for global and per-thread chat wallpapers (#333).
 */

export const WALLPAPER_STORAGE_KEY = "alolite.appearance.chatWallpapers";
export const WALLPAPER_CHANGED_EVENT = "alolite:chat-wallpaper-changed";
export const MIN_WALLPAPER_DIMMER_PCT = 0;
export const MAX_WALLPAPER_DIMMER_PCT = 85;
export const DEFAULT_WALLPAPER_DIMMER_PCT = 35;
/** Cap raw image files at 2 MB so base64 (~2.67 MB) stays within typical localStorage quotas. */
export const MAX_WALLPAPER_IMAGE_BYTES = 2 * 1024 * 1024;

export const WALLPAPER_PRESETS = [
  { id: "default", label: "Mặc định", previewClassName: "bg-canvas" },
  {
    id: "ocean",
    label: "Đại dương",
    previewClassName: "bg-linear-to-br from-primary/25 via-ring/20 to-accent/35",
  },
  {
    id: "sunset",
    label: "Hoàng hôn",
    previewClassName: "bg-linear-to-br from-warning/25 via-destructive/15 to-accent/30",
  },
  {
    id: "forest",
    label: "Rừng xanh",
    previewClassName: "bg-linear-to-br from-online/25 via-accent/30 to-secondary/40",
  },
  {
    id: "lavender",
    label: "Oải hương",
    previewClassName: "bg-linear-to-br from-primary/20 via-secondary/40 to-muted/60",
  },
  {
    id: "avatar_blur",
    label: "Làm mờ ảnh đại diện",
    previewClassName: "bg-muted",
  },
] as const;
