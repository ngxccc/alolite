import { afterEach, describe, expect, it } from "bun:test";
import {
  ANTI_PEEKING_BUBBLE_BLUR_CLASS,
  ANTI_PEEKING_ITEM_BLUR_CLASS,
  ANTI_PEEKING_STORAGE_KEY,
  ANTI_PEEKING_THREAD_BLUR_CLASS,
  formatAntiPeekingShortcut,
  isAntiPeekingActive,
  isDocumentUnfocused,
  loadAntiPeekingPrefs,
  saveAntiPeekingPrefs,
} from "@/shared/domain/anti-peeking";
import { resetAccountSession, selectAntiPeekingActive, useUIStore } from "@/stores";

describe("anti-peeking domain helpers (#337)", () => {
  afterEach(() => {
    useUIStore.setState({
      antiPeekingBlur: false,
      antiPeekingAutoOnUnfocus: false,
      windowBlurred: false,
    });
  });

  it("computes active state from manual toggle and auto-on-unfocus", () => {
    expect(
      isAntiPeekingActive({ blurEnabled: false, autoOnUnfocus: false, windowBlurred: false }),
    ).toBe(false);
    expect(
      isAntiPeekingActive({ blurEnabled: false, autoOnUnfocus: false, windowBlurred: true }),
    ).toBe(false);
    expect(
      isAntiPeekingActive({ blurEnabled: true, autoOnUnfocus: false, windowBlurred: false }),
    ).toBe(true);
    expect(
      isAntiPeekingActive({ blurEnabled: false, autoOnUnfocus: true, windowBlurred: false }),
    ).toBe(false);
    expect(
      isAntiPeekingActive({ blurEnabled: false, autoOnUnfocus: true, windowBlurred: true }),
    ).toBe(true);
    expect(
      isAntiPeekingActive({
        blurEnabled: false,
        autoOnUnfocus: true,
        windowBlurred: false,
        systemIdle: true,
      }),
    ).toBe(true);
    expect(
      isAntiPeekingActive({
        blurEnabled: false,
        autoOnUnfocus: false,
        windowBlurred: false,
        systemIdle: true,
      }),
    ).toBe(false);
  });

  it("persists and loads preferences across valid, corrupt, missing, and throwing storage", () => {
    expect(loadAntiPeekingPrefs(null)).toEqual({ blurEnabled: false, autoOnUnfocus: false });

    const store = new Map<string, string>();
    const mockStorage = {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => {
        store.set(k, v);
      },
    };

    saveAntiPeekingPrefs({ blurEnabled: true, autoOnUnfocus: true }, mockStorage);
    expect(store.get(ANTI_PEEKING_STORAGE_KEY)).toBe(
      JSON.stringify({ blurEnabled: true, autoOnUnfocus: true }),
    );
    expect(loadAntiPeekingPrefs(mockStorage)).toEqual({
      blurEnabled: true,
      autoOnUnfocus: true,
    });

    const corruptStorage = { getItem: () => "{not-json" };
    expect(loadAntiPeekingPrefs(corruptStorage)).toEqual({
      blurEnabled: false,
      autoOnUnfocus: false,
    });

    const throwingStorage = {
      getItem: () => {
        throw new Error("SecurityError");
      },
      setItem: () => {
        throw new Error("QuotaExceededError");
      },
    };
    expect(() =>
      saveAntiPeekingPrefs({ blurEnabled: true, autoOnUnfocus: false }, throwingStorage),
    ).not.toThrow();
    expect(loadAntiPeekingPrefs(throwingStorage)).toEqual({
      blurEnabled: false,
      autoOnUnfocus: false,
    });
  });

  it("detects unfocused or hidden documents accurately", () => {
    expect(isDocumentUnfocused(null)).toBe(false);
    expect(isDocumentUnfocused({ hidden: false, hasFocus: () => true })).toBe(false);
    expect(isDocumentUnfocused({ hidden: true, hasFocus: () => true })).toBe(true);
    expect(isDocumentUnfocused({ hidden: false, hasFocus: () => false })).toBe(true);
  });

  it("formats shortcut labels for macOS and non-macOS", () => {
    expect(formatAntiPeekingShortcut(true)).toBe("Cmd+Shift+B");
    expect(formatAntiPeekingShortcut(false)).toBe("Ctrl+Shift+B");
  });

  it("uses hover and keyboard focus-visible reveal classes without focus-within leaks", () => {
    expect(ANTI_PEEKING_THREAD_BLUR_CLASS).toContain("group-hover/thread:blur-none");
    expect(ANTI_PEEKING_THREAD_BLUR_CLASS).toContain("group-focus-visible/thread:blur-none");
    expect(ANTI_PEEKING_THREAD_BLUR_CLASS).not.toContain("focus-within");

    expect(ANTI_PEEKING_ITEM_BLUR_CLASS).toContain("hover:blur-none");
    expect(ANTI_PEEKING_ITEM_BLUR_CLASS).toContain("focus-visible:blur-none");
    expect(ANTI_PEEKING_ITEM_BLUR_CLASS).not.toContain("focus-within");

    expect(ANTI_PEEKING_BUBBLE_BLUR_CLASS).toContain("hover:blur-none");
    expect(ANTI_PEEKING_BUBBLE_BLUR_CLASS).toContain("focus-visible:blur-none");
    expect(ANTI_PEEKING_BUBBLE_BLUR_CLASS).not.toContain("focus-within");
  });

  it("transitions useUIStore anti-peeking state and preserves prefs across account reset", () => {
    expect(selectAntiPeekingActive(useUIStore.getState())).toBe(false);

    useUIStore.getState().setAntiPeekingBlur(true);
    expect(useUIStore.getState().antiPeekingBlur).toBe(true);
    expect(selectAntiPeekingActive(useUIStore.getState())).toBe(true);

    useUIStore.getState().toggleAntiPeekingBlur();
    expect(useUIStore.getState().antiPeekingBlur).toBe(false);
    expect(selectAntiPeekingActive(useUIStore.getState())).toBe(false);

    useUIStore.getState().setAntiPeekingAutoOnUnfocus(true);
    useUIStore.getState().setWindowBlurred(true);
    expect(selectAntiPeekingActive(useUIStore.getState())).toBe(true);

    useUIStore.getState().setAntiPeekingBlur(true);
    resetAccountSession();
    expect(useUIStore.getState().antiPeekingBlur).toBe(true);
    expect(useUIStore.getState().antiPeekingAutoOnUnfocus).toBe(true);
  });
});
