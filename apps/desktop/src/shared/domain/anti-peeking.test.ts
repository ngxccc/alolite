import { describe, expect, it } from "bun:test";
import {
  isAntiPeekingActive,
  loadAntiPeekingPrefs,
  saveAntiPeekingPrefs,
} from "@/shared/domain/anti-peeking";

describe("anti-peeking domain helpers (#337)", () => {
  it("computes active state from manual toggle and auto-on-unfocus", () => {
    expect(isAntiPeekingActive(false, false, false)).toBe(false);
    expect(isAntiPeekingActive(false, false, true)).toBe(false);
    expect(isAntiPeekingActive(true, false, false)).toBe(true);
    expect(isAntiPeekingActive(false, true, false)).toBe(false);
    expect(isAntiPeekingActive(false, true, true)).toBe(true);
  });

  it("persists and loads preferences safely across valid, corrupt, and missing storage", () => {
    expect(loadAntiPeekingPrefs(null)).toEqual({ blurEnabled: false, autoOnUnfocus: false });

    const store = new Map<string, string>();
    const mockStorage = {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => {
        store.set(k, v);
      },
    };

    saveAntiPeekingPrefs({ blurEnabled: true, autoOnUnfocus: true }, mockStorage);
    expect(loadAntiPeekingPrefs(mockStorage)).toEqual({
      blurEnabled: true,
      autoOnUnfocus: true,
    });

    const corruptStorage = { getItem: () => "{not-json" };
    expect(loadAntiPeekingPrefs(corruptStorage)).toEqual({
      blurEnabled: false,
      autoOnUnfocus: false,
    });
  });
});
