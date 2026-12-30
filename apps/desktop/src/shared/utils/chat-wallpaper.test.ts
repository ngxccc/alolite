import { describe, expect, it } from "bun:test";
import {
  DEFAULT_WALLPAPER_DIMMER_PCT,
  MAX_WALLPAPER_DIMMER_PCT,
  MIN_WALLPAPER_DIMMER_PCT,
} from "./chat-wallpaper.constants";
import {
  clampWallpaperDimmer,
  defaultWallpaperConfig,
  getWallpaperPresetClassName,
  isSafeWallpaperImageUrl,
  resolveWallpaperForThread,
} from "./chat-wallpaper";

describe("chat-wallpaper (#333)", () => {
  it("clamps dimmer percentages safely to [0, 85]", () => {
    expect(clampWallpaperDimmer(-10)).toBe(MIN_WALLPAPER_DIMMER_PCT);
    expect(clampWallpaperDimmer(120)).toBe(MAX_WALLPAPER_DIMMER_PCT);
    expect(clampWallpaperDimmer(42.6)).toBe(43);
    expect(clampWallpaperDimmer("invalid")).toBe(DEFAULT_WALLPAPER_DIMMER_PCT);
  });

  it("validates safe wallpaper image URLs and rejects unsafe schemes", () => {
    expect(isSafeWallpaperImageUrl("https://example.com/bg.jpg")).toBe(true);
    expect(isSafeWallpaperImageUrl("asset://localhost/bg.png")).toBe(true);
    expect(isSafeWallpaperImageUrl("data:image/png;base64,abc")).toBe(true);
    expect(isSafeWallpaperImageUrl("data:image/svg+xml;base64,abc")).toBe(false);
    expect(isSafeWallpaperImageUrl("asset://evil.com/bg.png")).toBe(false);
    expect(isSafeWallpaperImageUrl("asset://localhost/../etc/passwd")).toBe(false);
    expect(isSafeWallpaperImageUrl("javascript:alert(1)")).toBe(false);
    expect(isSafeWallpaperImageUrl("")).toBe(false);
    expect(isSafeWallpaperImageUrl(null)).toBe(false);
  });

  it("prefers per-thread override over global default wallpaper and ignores prototype keys", () => {
    const store = {
      global: { presetId: "ocean", dimmerPercent: 30, customImageUrl: null },
      byThread: {
        t1: { presetId: "sunset", dimmerPercent: 55, customImageUrl: null },
      },
    };
    expect(resolveWallpaperForThread(store, "t1").presetId).toBe("sunset");
    expect(resolveWallpaperForThread(store, "t2").presetId).toBe("ocean");
    expect(resolveWallpaperForThread(store, "__proto__").presetId).toBe("ocean");
    expect(resolveWallpaperForThread(store, "constructor").presetId).toBe("ocean");
    expect(resolveWallpaperForThread(store, null).presetId).toBe("ocean");
  });

  it("falls back to default canvas class for unknown preset IDs", () => {
    expect(getWallpaperPresetClassName("nonexistent")).toBe("bg-canvas");
    expect(defaultWallpaperConfig().presetId).toBe("default");
  });
});
