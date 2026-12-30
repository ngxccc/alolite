import { describe, expect, it } from "bun:test";
import {
  computeDoubleClickZoom,
  computeWheelZoom,
  computeZoomedView,
  formatImageTransform,
} from "./image-viewer-modal";
import { DEFAULT_MAX_ZOOM, DEFAULT_MIN_ZOOM } from "@/shared/lib/zoom";

describe("ImageViewerModal transform helpers", () => {
  it("formats translate3d and scale CSS transform deterministically", () => {
    expect(formatImageTransform({ x: 0, y: 0 }, 1)).toBe("translate3d(0px, 0px, 0) scale(1)");
    expect(formatImageTransform({ x: -42, y: 18.5 }, 2.25)).toBe(
      "translate3d(-42px, 18.5px, 0) scale(2.25)",
    );
  });

  it("preserves pan when zooming above 1 and resets pan when zooming to or below 1", () => {
    const pan = { x: 120, y: -64 };
    const zoomedIn = computeZoomedView(pan, 2.5);
    expect(zoomedIn.zoom).toBe(2.5);
    expect(zoomedIn.pan).toEqual(pan);

    const resetAtOne = computeZoomedView(pan, 1);
    expect(resetAtOne.zoom).toBe(1);
    expect(resetAtOne.pan).toEqual({ x: 0, y: 0 });

    const zoomedOut = computeZoomedView(pan, 0.5);
    expect(zoomedOut.zoom).toBe(0.5);
    expect(zoomedOut.pan).toEqual({ x: 0, y: 0 });
  });

  it("clamps wheel zoom increments within configured bounds", () => {
    expect(computeWheelZoom(1, -100)).toBe(1.15);
    expect(computeWheelZoom(1, 100)).toBe(0.85);
    expect(computeWheelZoom(DEFAULT_MAX_ZOOM, -100)).toBe(DEFAULT_MAX_ZOOM);
    expect(computeWheelZoom(DEFAULT_MIN_ZOOM, 100)).toBe(DEFAULT_MIN_ZOOM);
  });

  it("toggles double-click zoom between 1x and 2x", () => {
    expect(computeDoubleClickZoom(1)).toBe(2);
    expect(computeDoubleClickZoom(2)).toBe(1);
    expect(computeDoubleClickZoom(1.5)).toBe(1);
    expect(computeDoubleClickZoom(0.75)).toBe(1);
  });
});
