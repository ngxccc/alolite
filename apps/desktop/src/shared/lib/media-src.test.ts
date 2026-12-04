import { afterEach, describe, expect, test } from "bun:test";
import { resolveMediaAssetSrc } from "./media-src";

describe("resolveMediaAssetSrc", () => {
  const globalWithTauri = globalThis as { window?: { __TAURI_INTERNALS__?: unknown } };
  const prevWindow = globalWithTauri.window;

  afterEach(() => {
    globalWithTauri.window = prevWindow;
  });

  test("passes through data, blob, http, https, and asset URLs unchanged", () => {
    expect(resolveMediaAssetSrc("")).toBe("");
    expect(resolveMediaAssetSrc("data:image/png;base64,abc")).toBe("data:image/png;base64,abc");
    expect(resolveMediaAssetSrc("https://cdn.example.test/a.png")).toBe(
      "https://cdn.example.test/a.png",
    );
    expect(resolveMediaAssetSrc("asset://localhost/a.png")).toBe("asset://localhost/a.png");
  });

  test("converts local file paths via Tauri convertFileSrc when in Tauri runtime", () => {
    globalWithTauri.window = {
      __TAURI_INTERNALS__: {
        convertFileSrc: (filePath: string, protocol = "asset") =>
          `${protocol}://localhost/${encodeURIComponent(filePath)}`,
      },
    };
    const resolved = resolveMediaAssetSrc("/home/user/.local/share/alolite/stickers_cache/s1.png");
    expect(resolved).toBe(
      "asset://localhost/%2Fhome%2Fuser%2F.local%2Fshare%2Falolite%2Fstickers_cache%2Fs1.png",
    );
  });

  test("returns raw path outside Tauri runtime", () => {
    globalWithTauri.window = undefined;
    expect(resolveMediaAssetSrc("/tmp/stickers_cache/s1.png")).toBe("/tmp/stickers_cache/s1.png");
  });
});
