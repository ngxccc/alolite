export interface AntiPeekingPrefs {
  blurEnabled: boolean;
  autoOnUnfocus: boolean;
}

export const ANTI_PEEKING_STORAGE_KEY = "alolite.anti_peeking_v1";

const DEFAULT_PREFS: AntiPeekingPrefs = {
  blurEnabled: false,
  autoOnUnfocus: false,
};

function getDefaultStorage(): Pick<Storage, "getItem" | "setItem"> | null {
  try {
    if (typeof window !== "undefined") {
      return window.localStorage;
    }
  } catch {
    // Ignore storage access errors in restricted runtimes.
  }
  return null;
}

export function loadAntiPeekingPrefs(
  storage: Pick<Storage, "getItem"> | null = getDefaultStorage(),
): AntiPeekingPrefs {
  if (!storage) return { ...DEFAULT_PREFS };
  try {
    const raw = storage.getItem(ANTI_PEEKING_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_PREFS };
    const parsed = JSON.parse(raw) as Partial<AntiPeekingPrefs> | null;
    if (!parsed || typeof parsed !== "object") return { ...DEFAULT_PREFS };
    return {
      blurEnabled: Boolean(parsed.blurEnabled),
      autoOnUnfocus: Boolean(parsed.autoOnUnfocus),
    };
  } catch {
    return { ...DEFAULT_PREFS };
  }
}

export function saveAntiPeekingPrefs(
  prefs: AntiPeekingPrefs,
  storage: Pick<Storage, "setItem"> | null = getDefaultStorage(),
): void {
  if (!storage) return;
  try {
    storage.setItem(ANTI_PEEKING_STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore quota or privacy-mode storage failures.
  }
}

export function isAntiPeekingActive(
  blurEnabled: boolean,
  autoOnUnfocus: boolean,
  windowBlurred: boolean,
): boolean {
  return blurEnabled || (autoOnUnfocus && windowBlurred);
}
