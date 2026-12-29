/**
 * Pure clamping, persistence, CSS variable application, and translation input guards (#339).
 */

import {
  CHAT_FONT_FAMILY_OPTIONS,
  CHAT_FONT_SIZE_DEFAULT_PX,
  CHAT_FONT_SIZE_MAX_PX,
  CHAT_FONT_SIZE_MIN_PX,
  CHAT_TYPOGRAPHY_STORAGE_KEY,
  TRANSLATE_TARGET_LANGUAGES,
} from "./chat-typography.constants";

interface ChatTypographyPrefs {
  fontFamilyId: string;
  fontSizePx: number;
  translateTargetLang: string;
}

const VALID_FONT_IDS = new Set<string>(CHAT_FONT_FAMILY_OPTIONS.map((o) => o.id));
const VALID_LANG_CODES = new Set<string>(TRANSLATE_TARGET_LANGUAGES.map((l) => l.code));
const LETTER_RE = /\p{L}/u;
const URL_ONLY_RE = /^https?:\/\/\S+$/i;

export function clampChatFontSizePx(value: unknown): number {
  const numeric =
    typeof value === "number" ? value : typeof value === "string" ? Number(value) : NaN;
  if (!Number.isFinite(numeric)) {
    return CHAT_FONT_SIZE_DEFAULT_PX;
  }
  return Math.min(CHAT_FONT_SIZE_MAX_PX, Math.max(CHAT_FONT_SIZE_MIN_PX, Math.round(numeric)));
}

export function resolveFontFamilyCss(fontFamilyId: string): string {
  return (
    CHAT_FONT_FAMILY_OPTIONS.find((o) => o.id === fontFamilyId)?.css ??
    CHAT_FONT_FAMILY_OPTIONS[0].css
  );
}

/**
 * Returns false for empty, whitespace-only, URL-only, or emoji/punctuation-only text.
 */
export function isTranslatableMessageText(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed || URL_ONLY_RE.test(trimmed)) {
    return false;
  }
  return LETTER_RE.test(trimmed);
}

export function defaultChatTypographyPrefs(): ChatTypographyPrefs {
  return {
    fontFamilyId: "inter",
    fontSizePx: CHAT_FONT_SIZE_DEFAULT_PX,
    translateTargetLang: "vi",
  };
}

export function applyChatTypographyCssVars(prefs: ChatTypographyPrefs): void {
  if (typeof document === "undefined") return;
  document.documentElement.style.setProperty(
    "--alolite-chat-font-family",
    resolveFontFamilyCss(prefs.fontFamilyId),
  );
  document.documentElement.style.setProperty(
    "--alolite-chat-font-size",
    `${clampChatFontSizePx(prefs.fontSizePx)}px`,
  );
}

export function loadChatTypographyPrefs(): ChatTypographyPrefs {
  const defaults = defaultChatTypographyPrefs();
  try {
    if (typeof window === "undefined") return defaults;
    const raw = window.localStorage.getItem(CHAT_TYPOGRAPHY_STORAGE_KEY);
    if (!raw) return defaults;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return defaults;
    const rec = parsed as Record<string, unknown>;
    return {
      fontFamilyId:
        typeof rec.fontFamilyId === "string" && VALID_FONT_IDS.has(rec.fontFamilyId)
          ? rec.fontFamilyId
          : defaults.fontFamilyId,
      fontSizePx: clampChatFontSizePx(rec.fontSizePx),
      translateTargetLang:
        typeof rec.translateTargetLang === "string" && VALID_LANG_CODES.has(rec.translateTargetLang)
          ? rec.translateTargetLang
          : defaults.translateTargetLang,
    };
  } catch {
    return defaults;
  }
}

export function saveChatTypographyPrefs(prefs: ChatTypographyPrefs): boolean {
  let saved = false;
  try {
    if (typeof window !== "undefined") {
      window.localStorage.setItem(CHAT_TYPOGRAPHY_STORAGE_KEY, JSON.stringify(prefs));
      saved = true;
    }
  } catch {
    saved = false;
  }
  applyChatTypographyCssVars(prefs);
  return saved;
}
