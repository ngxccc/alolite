import { describe, expect, it } from "bun:test";
import {
  canRedo,
  canUndo,
  clientToCanvasPoint,
  commitOp,
  computeArrowHead,
  createHistory,
  normalizeRect,
  pixelateRegionRgba,
  redoOp,
  resetHistory,
  uint8ArrayToBase64,
  undoOp,
  type AnnotationOp,
} from "./annotation-model";

describe("annotation-model pure state and geometry (QC-7)", () => {
  it("supports commit, undo, redo, branch truncation, and reset cleanly", () => {
    const rectOp: AnnotationOp = {
      kind: "rect",
      rect: { x: 10, y: 10, width: 40, height: 30 },
      color: "#ef4444",
      strokeWidth: 4,
    };
    const arrowOp: AnnotationOp = {
      kind: "arrow",
      from: { x: 0, y: 0 },
      to: { x: 50, y: 50 },
      color: "#3b82f6",
      strokeWidth: 4,
    };
    const textOp: AnnotationOp = {
      kind: "text",
      position: { x: 20, y: 30 },
      text: "Chú thích",
      color: "#ffffff",
      fontSize: 24,
    };

    let h = createHistory();
    expect(canUndo(h)).toBe(false);
    expect(canRedo(h)).toBe(false);
    expect(undoOp(h)).toBe(h);
    expect(redoOp(h)).toBe(h);

    h = commitOp(h, rectOp);
    h = commitOp(h, arrowOp);
    expect(h.past).toHaveLength(2);
    expect(canUndo(h)).toBe(true);

    h = undoOp(h);
    expect(h.past).toEqual([rectOp]);
    expect(h.future).toEqual([arrowOp]);
    expect(canRedo(h)).toBe(true);

    h = redoOp(h);
    expect(h.past).toEqual([rectOp, arrowOp]);
    expect(h.future).toHaveLength(0);

    h = undoOp(h);
    h = commitOp(h, textOp);
    expect(h.past).toEqual([rectOp, textOp]);
    expect(h.future).toHaveLength(0);

    h = resetHistory(h);
    expect(h.past).toHaveLength(0);
    expect(h.future).toHaveLength(0);
  });

  it("drops degenerate ops without mutating history", () => {
    const h = createHistory();
    expect(
      commitOp(h, {
        kind: "text",
        position: { x: 10, y: 10 },
        text: "   ",
        color: "#ffffff",
        fontSize: 16,
      }),
    ).toBe(h);
    expect(
      commitOp(h, {
        kind: "rect",
        rect: { x: 10, y: 10, width: 0, height: 20 },
        color: "#ef4444",
        strokeWidth: 4,
      }),
    ).toBe(h);
    expect(
      commitOp(h, {
        kind: "blur",
        rect: { x: 10, y: 10, width: 20, height: 0 },
        blockSize: 12,
      }),
    ).toBe(h);
    expect(
      commitOp(h, {
        kind: "arrow",
        from: { x: 5, y: 5 },
        to: { x: 5, y: 5 },
        color: "#ef4444",
        strokeWidth: 4,
      }),
    ).toBe(h);
    expect(
      commitOp(h, {
        kind: "pen",
        points: [{ x: 1, y: 1 }],
        color: "#ef4444",
        strokeWidth: 4,
      }),
    ).toBe(h);
  });

  it("normalizes rectangles across all drag quadrants and clamps to bounds", () => {
    const bounds = { width: 200, height: 100 };
    expect(normalizeRect({ x: 80, y: 60 }, { x: 20, y: 10 }, bounds)).toEqual({
      x: 20,
      y: 10,
      width: 60,
      height: 50,
    });
    expect(normalizeRect({ x: -10, y: -5 }, { x: 250, y: 150 }, bounds)).toEqual({
      x: 0,
      y: 0,
      width: 200,
      height: 100,
    });
  });

  it("computes arrow head vertices and maps client points to native canvas coordinates", () => {
    expect(computeArrowHead({ x: 10, y: 10 }, { x: 10, y: 10 }, 4)).toBeNull();
    const head = computeArrowHead({ x: 0, y: 0 }, { x: 100, y: 0 }, 4);
    expect(head).not.toBeNull();
    expect(head?.[0]).toEqual({ x: 100, y: 0 });
    expect(head?.[1].x).toBeLessThan(100);
    expect(head?.[2].x).toBeLessThan(100);

    const pt = clientToCanvasPoint(
      150,
      100,
      { left: 50, top: 50, width: 200, height: 100 },
      800,
      400,
    );
    expect(pt).toEqual({ x: 400, y: 200 });
  });

  it("pixelates strictly inside target rect and leaves outside pixels unchanged", () => {
    const width = 4;
    const height = 4;
    const rgba = new Uint8ClampedArray(width * height * 4);
    for (let y = 0; y < height; y += 1) {
      for (let x = 0; x < width; x += 1) {
        const idx = (y * width + x) * 4;
        rgba[idx] = x * 50;
        rgba[idx + 1] = y * 50;
        rgba[idx + 2] = 100;
        rgba[idx + 3] = 255;
      }
    }

    const out = pixelateRegionRgba(rgba, width, height, { x: 0, y: 0, width: 2, height: 2 }, 2);

    expect(out[0]).toBe(25);
    expect(out[1]).toBe(25);
    expect(out[(1 * width + 1) * 4]).toBe(25);
    expect(out[(1 * width + 1) * 4 + 1]).toBe(25);

    const outsideIdx = (3 * width + 3) * 4;
    expect(out[outsideIdx]).toBe(rgba[outsideIdx]);
    expect(out[outsideIdx + 1]).toBe(rgba[outsideIdx + 1]);
    expect(out[outsideIdx + 2]).toBe(rgba[outsideIdx + 2]);
    expect(out[outsideIdx + 3]).toBe(rgba[outsideIdx + 3]);
  });

  it("encodes Uint8Array bytes to base64 accurately", () => {
    expect(uint8ArrayToBase64(new Uint8Array([72, 101, 108, 108, 111]))).toBe("SGVsbG8=");
  });
});
