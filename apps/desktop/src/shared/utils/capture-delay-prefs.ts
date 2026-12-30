/**
 * Pure clamping, persistence, and non-blocking delay helpers for screenshot capture delays (#340).
 */

import {
  DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS,
  DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS,
  MAX_CAPTURE_DELAY_MS,
  MIN_CAPTURE_DELAY_MS,
} from "./capture-delay-prefs.constants";

const STORAGE_KEY = "alolite.screenshot.captureDelayPrefs";

interface CaptureDelayPrefs {
  withWindowMs: number;
  hideWindowMs: number;
}

export function clampCaptureDelayMs(value: unknown, fallback: number): number {
  const numeric =
    typeof value === "number" ? value : typeof value === "string" ? Number(value) : NaN;
  if (!Number.isFinite(numeric)) {
    return fallback;
  }
  return Math.min(MAX_CAPTURE_DELAY_MS, Math.max(MIN_CAPTURE_DELAY_MS, Math.round(numeric)));
}

export function loadCaptureDelayPrefs(): CaptureDelayPrefs {
  const defaults: CaptureDelayPrefs = {
    withWindowMs: DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS,
    hideWindowMs: DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS,
  };
  try {
    if (typeof window === "undefined") return defaults;
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaults;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return defaults;
    const record = parsed as Record<string, unknown>;
    return {
      withWindowMs: clampCaptureDelayMs(record.withWindowMs, DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS),
      hideWindowMs: clampCaptureDelayMs(record.hideWindowMs, DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS),
    };
  } catch {
    return defaults;
  }
}

export function saveCaptureDelayPrefs(prefs: CaptureDelayPrefs): CaptureDelayPrefs {
  const sanitized: CaptureDelayPrefs = {
    withWindowMs: clampCaptureDelayMs(prefs.withWindowMs, DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS),
    hideWindowMs: clampCaptureDelayMs(prefs.hideWindowMs, DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS),
  };
  try {
    if (typeof window !== "undefined") {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(sanitized));
    }
  } catch {
    // Ignore storage quota or sandbox errors; caller still keeps in-memory state.
  }
  return sanitized;
}

/**
 * Waits for `ms` milliseconds without blocking the UI thread.
 * Resolves `true` when the delay finishes, or `false` if cancelled via `signal`.
 */
export function waitForCaptureDelay(ms: number, signal?: AbortSignal): Promise<boolean> {
  const clamped = clampCaptureDelayMs(ms, 0);
  if (signal?.aborted) {
    return Promise.resolve(false);
  }
  if (clamped === 0) {
    return Promise.resolve(true);
  }
  return new Promise<boolean>((resolve) => {
    const onAbort = () => {
      clearTimeout(timer);
      resolve(false);
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve(true);
    }, clamped);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}
