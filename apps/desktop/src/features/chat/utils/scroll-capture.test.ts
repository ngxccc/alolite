import { describe, expect, it } from "bun:test";
import { MAX_SCROLL_CAPTURE_FRAMES, MAX_SCROLL_STITCH_HEIGHT_PX } from "./scroll-capture.constants";
import {
  canAppendScrollFrame,
  computeEffectiveFrameHeight,
  computeStitchedHeight,
} from "./scroll-capture";

describe("scroll-capture (#293)", () => {
  it("computes effective frame heights accounting for vertical overlap", () => {
    expect(computeEffectiveFrameHeight({ width: 800, height: 600, overlapPx: 120 })).toBe(480);
    expect(computeEffectiveFrameHeight({ width: 800, height: 600, overlapPx: 700 })).toBe(0);
    expect(computeEffectiveFrameHeight({ width: 800, height: -10, overlapPx: 0 })).toBe(0);
  });

  it("sums total stitched height keeping the first frame intact", () => {
    expect(
      computeStitchedHeight([
        { width: 800, height: 600, overlapPx: 0 },
        { width: 800, height: 600, overlapPx: 100 },
        { width: 800, height: 400, overlapPx: 50 },
      ]),
    ).toBe(1450);
  });

  it("enforces max frame count, max height, and non-zero scroll progress", () => {
    const first = { width: 800, height: 600, overlapPx: 0 };
    expect(canAppendScrollFrame([first], { width: 800, height: 600, overlapPx: 600 })).toEqual({
      allowed: false,
      reason: "no_progress",
    });

    const fullHeightFrame = {
      width: 800,
      height: MAX_SCROLL_STITCH_HEIGHT_PX,
      overlapPx: 0,
    };
    expect(
      canAppendScrollFrame([fullHeightFrame], { width: 800, height: 100, overlapPx: 0 }),
    ).toEqual({
      allowed: false,
      reason: "max_height",
    });

    const manyFrames = Array.from({ length: MAX_SCROLL_CAPTURE_FRAMES }, () => ({
      width: 800,
      height: 100,
      overlapPx: 0,
    }));
    expect(canAppendScrollFrame(manyFrames, { width: 800, height: 100, overlapPx: 0 })).toEqual({
      allowed: false,
      reason: "max_frames",
    });
  });
});
