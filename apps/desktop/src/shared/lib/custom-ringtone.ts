/**
 * Pure validation, persistence, and preview playback helpers for custom ringtone & ringback (#338).
 */

import {
  ALLOWED_RINGTONE_EXTENSIONS,
  CUSTOM_RINGTONE_STORAGE_KEY,
} from "./custom-ringtone.constants";

interface CustomToneEntry {
  fileName: string;
  dataUrl: string;
}

interface CustomRingtonePrefs {
  ringtone: CustomToneEntry | null;
  ringback: CustomToneEntry | null;
}

const ALLOWED_EXT_SET = new Set<string>(ALLOWED_RINGTONE_EXTENSIONS);
const SAFE_DATA_AUDIO_RE = /^data:audio\/(?:wav|x-wav|mpeg|mp3|ogg|flac|opus|webm);base64,/i;

export function isAllowedRingtoneFileName(fileName: string): boolean {
  const trimmed = fileName.trim().toLowerCase();
  const dotIdx = trimmed.lastIndexOf(".");
  if (dotIdx < 0 || dotIdx === trimmed.length - 1) return false;
  const ext = trimmed.slice(dotIdx + 1);
  return ALLOWED_EXT_SET.has(ext);
}

export function isSafeAudioDataUrl(dataUrl: unknown): dataUrl is string {
  return typeof dataUrl === "string" && SAFE_DATA_AUDIO_RE.test(dataUrl.trim());
}

function sanitizeToneEntry(raw: unknown): CustomToneEntry | null {
  if (!raw || typeof raw !== "object") return null;
  const rec = raw as Record<string, unknown>;
  if (typeof rec.fileName !== "string" || !isSafeAudioDataUrl(rec.dataUrl)) return null;
  if (!isAllowedRingtoneFileName(rec.fileName)) {
    return null;
  }
  return { fileName: rec.fileName, dataUrl: rec.dataUrl.trim() };
}

export function loadCustomRingtonePrefs(): CustomRingtonePrefs {
  const empty: CustomRingtonePrefs = { ringtone: null, ringback: null };
  try {
    if (typeof window === "undefined") return empty;
    const raw = window.localStorage.getItem(CUSTOM_RINGTONE_STORAGE_KEY);
    if (!raw) return empty;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return empty;
    const rec = parsed as Record<string, unknown>;
    return {
      ringtone: sanitizeToneEntry(rec.ringtone),
      ringback: sanitizeToneEntry(rec.ringback),
    };
  } catch {
    return empty;
  }
}

export function saveCustomRingtonePrefs(prefs: CustomRingtonePrefs): boolean {
  try {
    if (typeof window === "undefined") return false;
    window.localStorage.setItem(CUSTOM_RINGTONE_STORAGE_KEY, JSON.stringify(prefs));
    return true;
  } catch {
    return false;
  }
}

export function playAudioPreview(
  dataUrl: string,
  volumePct: number,
  onFallback: () => () => void,
): () => void {
  if (typeof Audio === "undefined") {
    return onFallback();
  }
  let stopped = false;
  let stopFallback: (() => void) | null = null;
  const audio = new Audio(dataUrl);
  audio.volume = Math.max(0, Math.min(1, volumePct / 100));

  const triggerFallback = () => {
    if (stopped || stopFallback) return;
    stopFallback = onFallback();
  };

  void audio.play().catch(() => {
    triggerFallback();
  });

  return () => {
    stopped = true;
    audio.pause();
    audio.currentTime = 0;
    stopFallback?.();
  };
}
