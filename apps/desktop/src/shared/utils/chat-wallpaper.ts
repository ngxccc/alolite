/**
 * Pure persistence and resolution helpers for global and per-thread chat wallpapers (#333).
 */

import {
  DEFAULT_WALLPAPER_DIMMER_PCT,
  MAX_WALLPAPER_DIMMER_PCT,
  MIN_WALLPAPER_DIMMER_PCT,
  WALLPAPER_CHANGED_EVENT,
  WALLPAPER_PRESETS,
  WALLPAPER_STORAGE_KEY,
} from "./chat-wallpaper.constants";

interface ChatWallpaperConfig {
  presetId: string;
  dimmerPercent: number;
  customImageUrl: string | null;
}

interface ChatWallpaperStore {
  global: ChatWallpaperConfig;
  byThread: Record<string, ChatWallpaperConfig>;
}

const VALID_PRESET_IDS = new Set<string>(WALLPAPER_PRESETS.map((p) => p.id));

export function clampWallpaperDimmer(value: unknown): number {
  const numeric =
    typeof value === "number" ? value : typeof value === "string" ? Number(value) : NaN;
  if (!Number.isFinite(numeric)) {
    return DEFAULT_WALLPAPER_DIMMER_PCT;
  }
  return Math.min(
    MAX_WALLPAPER_DIMMER_PCT,
    Math.max(MIN_WALLPAPER_DIMMER_PCT, Math.round(numeric)),
  );
}

const SAFE_DATA_IMAGE_PREFIX = /^data:image\/(?:png|jpeg|jpg|webp|gif|avif|bmp);base64,/i;
const FORBIDDEN_RECORD_KEYS = new Set(["__proto__", "constructor", "prototype"]);

export function isSafeWallpaperImageUrl(url: unknown): url is string {
  if (typeof url !== "string") return false;
  const trimmed = url.trim();
  if (!trimmed) return false;
  if (SAFE_DATA_IMAGE_PREFIX.test(trimmed)) {
    return true;
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === "https:" || parsed.protocol === "http:") {
      return Boolean(parsed.hostname);
    }
    if (parsed.protocol === "blob:") {
      return true;
    }
    if (parsed.protocol === "asset:") {
      return !trimmed.includes("..") && parsed.hostname === "localhost";
    }
    return false;
  } catch {
    return false;
  }
}

export function defaultWallpaperConfig(): ChatWallpaperConfig {
  return {
    presetId: "default",
    dimmerPercent: DEFAULT_WALLPAPER_DIMMER_PCT,
    customImageUrl: null,
  };
}

function sanitizeConfig(raw: unknown): ChatWallpaperConfig {
  if (!raw || typeof raw !== "object") {
    return defaultWallpaperConfig();
  }
  const record = raw as Record<string, unknown>;
  const presetId =
    typeof record.presetId === "string" && VALID_PRESET_IDS.has(record.presetId)
      ? record.presetId
      : "default";
  return {
    presetId,
    dimmerPercent: clampWallpaperDimmer(record.dimmerPercent),
    customImageUrl: isSafeWallpaperImageUrl(record.customImageUrl) ? record.customImageUrl : null,
  };
}

export function loadWallpaperStore(): ChatWallpaperStore {
  const empty: ChatWallpaperStore = { global: defaultWallpaperConfig(), byThread: {} };
  try {
    if (typeof window === "undefined") return empty;
    const raw = window.localStorage.getItem(WALLPAPER_STORAGE_KEY);
    if (!raw) return empty;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return empty;
    const record = parsed as Record<string, unknown>;
    const byThread: Record<string, ChatWallpaperConfig> = {};
    if (record.byThread && typeof record.byThread === "object") {
      for (const [id, cfg] of Object.entries(record.byThread as Record<string, unknown>)) {
        if (FORBIDDEN_RECORD_KEYS.has(id)) continue;
        byThread[id] = sanitizeConfig(cfg);
      }
    }
    return {
      global: sanitizeConfig(record.global),
      byThread,
    };
  } catch {
    return empty;
  }
}

export function saveWallpaperStore(store: ChatWallpaperStore): boolean {
  try {
    if (typeof window === "undefined") return false;
    window.localStorage.setItem(WALLPAPER_STORAGE_KEY, JSON.stringify(store));
    window.dispatchEvent(new CustomEvent(WALLPAPER_CHANGED_EVENT));
    return true;
  } catch {
    return false;
  }
}

export function resolveWallpaperForThread(
  store: ChatWallpaperStore,
  threadId?: string | null,
): ChatWallpaperConfig {
  if (
    threadId &&
    !FORBIDDEN_RECORD_KEYS.has(threadId) &&
    Object.prototype.hasOwnProperty.call(store.byThread, threadId)
  ) {
    const override = store.byThread[threadId];
    if (override) {
      return override;
    }
  }
  return store.global;
}

export function getWallpaperPresetClassName(presetId: string): string {
  return WALLPAPER_PRESETS.find((p) => p.id === presetId)?.previewClassName ?? "bg-canvas";
}

export function subscribeWallpaperChanges(onChange: () => void): () => void {
  if (typeof window === "undefined") return () => undefined;
  window.addEventListener(WALLPAPER_CHANGED_EVENT, onChange);
  return () => window.removeEventListener(WALLPAPER_CHANGED_EVENT, onChange);
}
