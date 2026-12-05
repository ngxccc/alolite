import { describe, expect, it } from "bun:test";
import {
  computeSpriteFrameStep,
  computeSpriteStripStyle,
  DEFAULT_STICKER_FRAME_DURATION_MS,
  parseStickerSpriteMeta,
} from "./sticker-sprite";

describe("parseStickerSpriteMeta", () => {
  it("parses snake_case IPC metadata and computes FPS", () => {
    const meta = parseStickerSpriteMeta({
      sticker_id: 101001,
      cate_id: 12815,
      sticker_type: 7,
      label: "Bé Hai #1",
      sprite_url: "http://stc-stick.zdn.vn/sprites/101001.png",
      thumb_url: "http://stc-stick.zdn.vn/webp/101001.webp",
      total_frames: 10,
      duration_ms: 100,
      fkey: 25,
      ext: 1,
    });

    expect(meta.spriteUrl).toBe("https://stc-stick.zdn.vn/sprites/101001.png");
    expect(meta.thumbUrl).toBe("https://stc-stick.zdn.vn/webp/101001.webp");
    expect(meta.totalFrames).toBe(10);
    expect(meta.durationMs).toBe(100);
    expect(meta.fps).toBe(10);
    expect(meta.fkey).toBe(9);
    expect(meta.isAnimated).toBe(true);
    expect(meta.isSpriteStrip).toBe(true);
    expect(meta.isNativeAnimatedWebp).toBe(false);
  });

  it("parses camelCase wire metadata and defaults duration to 250ms (4 FPS)", () => {
    const meta = parseStickerSpriteMeta({
      stickerSpriteUrl: "https://stc-stick.zdn.vn/sprites/22.webp",
      stickerWebpUrl: "https://stc-stick.zdn.vn/thumb/22.webp",
      totalFrames: "0",
      duration: 0,
      ext: 2,
    });

    expect(meta.durationMs).toBe(DEFAULT_STICKER_FRAME_DURATION_MS);
    expect(meta.fps).toBe(4);
    expect(meta.isAnimated).toBe(true);
    expect(meta.isNativeAnimatedWebp).toBe(true);
    expect(meta.isSpriteStrip).toBe(false);
  });

  it("treats single-frame non-webp sticker without sprite animation as static", () => {
    const meta = parseStickerSpriteMeta({
      sprite_url: "https://stc-stick.zdn.vn/static/1.png",
      total_frames: 1,
      duration_ms: 120,
      ext: 1,
    });

    expect(meta.isAnimated).toBe(false);
    expect(meta.isSpriteStrip).toBe(false);
    expect(meta.isNativeAnimatedWebp).toBe(false);
  });
});

describe("computeSpriteFrameStep", () => {
  it("steps through frames at durationMs cadence and wraps around", () => {
    expect(computeSpriteFrameStep({ totalFrames: 4, durationMs: 100, elapsedMs: 0 })).toEqual({
      frameIndex: 0,
      completedLoops: 0,
      stopped: false,
    });
    expect(computeSpriteFrameStep({ totalFrames: 4, durationMs: 100, elapsedMs: 250 })).toEqual({
      frameIndex: 2,
      completedLoops: 0,
      stopped: false,
    });
    expect(computeSpriteFrameStep({ totalFrames: 4, durationMs: 100, elapsedMs: 520 })).toEqual({
      frameIndex: 1,
      completedLoops: 1,
      stopped: false,
    });
  });

  it("stops on resting fkey when maxLoops is reached", () => {
    const step = computeSpriteFrameStep({
      totalFrames: 6,
      durationMs: 100,
      elapsedMs: 1200,
      fkey: 3,
      maxLoops: 2,
    });
    expect(step).toEqual({
      frameIndex: 3,
      completedLoops: 2,
      stopped: true,
    });
  });
});

describe("computeSpriteStripStyle", () => {
  it("computes horizontal sprite-sheet background size and negative X offset", () => {
    const style = computeSpriteStripStyle({
      frameIndex: 3,
      totalFrames: 8,
      viewportSize: 128,
      spriteUrl: "https://stc-stick.zdn.vn/sprites/101001.png",
    });

    expect(style).toEqual({
      backgroundImage: 'url("https://stc-stick.zdn.vn/sprites/101001.png")',
      backgroundSize: "1024px 128px",
      backgroundPosition: "-384px 0px",
      backgroundRepeat: "no-repeat",
    });
  });
});
