/**
 * Font family presets, size bounds, and translation language options (#339).
 */

export const CHAT_TYPOGRAPHY_STORAGE_KEY = "alolite.appearance.chatTypography";
export const CHAT_FONT_SIZE_MIN_PX = 12;
export const CHAT_FONT_SIZE_MAX_PX = 22;
export const CHAT_FONT_SIZE_DEFAULT_PX = 14;

export const CHAT_FONT_FAMILY_OPTIONS = [
  { id: "inter", label: "Inter (Mặc định)", css: "var(--font-sans, 'Inter', sans-serif)" },
  { id: "system", label: "Hệ thống", css: "system-ui, -apple-system, sans-serif" },
  { id: "serif", label: "Serif", css: "Georgia, 'Times New Roman', serif" },
  { id: "mono", label: "Monospace", css: "'JetBrains Mono', ui-monospace, monospace" },
] as const;

export const TRANSLATE_TARGET_LANGUAGES = [
  { code: "vi", label: "Tiếng Việt" },
  { code: "en", label: "English" },
  { code: "ja", label: "日本語" },
  { code: "ko", label: "한국어" },
  { code: "zh", label: "中文" },
  { code: "fr", label: "Français" },
] as const;
