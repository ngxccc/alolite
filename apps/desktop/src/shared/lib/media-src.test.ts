import { afterEach, describe, expect, test } from "bun:test";
import { nextMediaAssetVersion, resolveMediaAssetSrc } from "./media-src";

describe("resolveMediaAssetSrc", () => {
  const globalWithTauri = globalThis as { window?: { __TAURI_INTERNALS__?: unknown } };
  const prevWindow = globalWithTauri.window;

  afterEach(() => {
    if (prevWindow === undefined) {
      delete globalWithTauri.window;
    } else {
      globalWithTauri.window = prevWindow;
    }
  });

  test("passes through data, blob, http, https, and asset URLs unchanged", () => {
    expect(resolveMediaAssetSrc("")).toBe("");
    expect(resolveMediaAssetSrc("   \t\n  ")).toBe("");
    expect(resolveMediaAssetSrc("data:image/png;base64,abc")).toBe("data:image/png;base64,abc");
    expect(resolveMediaAssetSrc("blob:https://app.local/1234")).toBe("blob:https://app.local/1234");
    expect(resolveMediaAssetSrc("https://cdn.example.test/a.png")).toBe(
      "https://cdn.example.test/a.png",
    );
    expect(resolveMediaAssetSrc("asset://localhost/a.png")).toBe("asset://localhost/a.png");
    expect(resolveMediaAssetSrc("http://asset.localhost/a.png")).toBe(
      "http://asset.localhost/a.png",
    );
  });

  test("converts local Unix, Windows, special-char, and file:// paths via convertFileSrc in Tauri runtime", () => {
    globalWithTauri.window = {
      __TAURI_INTERNALS__: {
        convertFileSrc: (filePath: string, protocol = "asset") =>
          `${protocol}://localhost/${encodeURIComponent(filePath)}`,
      },
    };
    expect(resolveMediaAssetSrc("/home/user/.local/share/alolite/stickers_cache/v2/s1.png")).toBe(
      "asset://localhost/%2Fhome%2Fuser%2F.local%2Fshare%2Falolite%2Fstickers_cache%2Fv2%2Fs1.png",
    );
    expect(
      resolveMediaAssetSrc("C:\\Users\\Alice\\AppData\\Local\\alolite\\stickers_cache\\v2\\s1.png"),
    ).toBe(
      "asset://localhost/C%3A%5CUsers%5CAlice%5CAppData%5CLocal%5Calolite%5Cstickers_cache%5Cv2%5Cs1.png",
    );
    expect(resolveMediaAssetSrc("/tmp/my #1 file?%20.png")).toBe(
      "asset://localhost/%2Ftmp%2Fmy%20%231%20file%3F%2520.png",
    );
    expect(resolveMediaAssetSrc("file:///tmp/stickers_cache/v2/s1.png")).toBe(
      "asset://localhost/%2Ftmp%2Fstickers_cache%2Fv2%2Fs1.png",
    );
    // Loose scheme strings without `//` are not treated as valid remote URLs.
    expect(resolveMediaAssetSrc("http:not-a-url.png")).toBe(
      "asset://localhost/http%3Anot-a-url.png",
    );
  });

  test("appends cache-busting version only to asset-protocol URLs", () => {
    globalWithTauri.window = {
      __TAURI_INTERNALS__: {
        convertFileSrc: (filePath: string, protocol = "asset") =>
          `${protocol}://localhost/${encodeURIComponent(filePath)}`,
      },
    };
    const v1 = nextMediaAssetVersion();
    const v2 = nextMediaAssetVersion();
    expect(v2).toBeGreaterThan(v1);

    expect(resolveMediaAssetSrc("/tmp/ava_1.png", v1)).toBe(
      `asset://localhost/%2Ftmp%2Fava_1.png?v=${v1}`,
    );
    expect(resolveMediaAssetSrc("http://asset.localhost/ava_1.png", v2)).toBe(
      `http://asset.localhost/ava_1.png?v=${v2}`,
    );
    expect(resolveMediaAssetSrc("data:image/png;base64,abc", v1)).toBe("data:image/png;base64,abc");
    expect(resolveMediaAssetSrc("blob:https://app.local/1234", v1)).toBe(
      "blob:https://app.local/1234",
    );
    expect(resolveMediaAssetSrc("https://cdn.example.test/a.png", v1)).toBe(
      "https://cdn.example.test/a.png",
    );
  });

  test("falls back safely outside Tauri runtime or when __TAURI_INTERNALS__ lacks convertFileSrc", () => {
    delete globalWithTauri.window;
    expect(resolveMediaAssetSrc("/tmp/stickers_cache/v2/s1.png")).toBe(
      "/tmp/stickers_cache/v2/s1.png",
    );

    globalWithTauri.window = { __TAURI_INTERNALS__: {} };
    expect(resolveMediaAssetSrc("/tmp/stickers_cache/v2/s1.png")).toBe(
      "/tmp/stickers_cache/v2/s1.png",
    );
  });
});
