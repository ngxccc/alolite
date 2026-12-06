export type AnnotationTool = "pen" | "rect" | "arrow" | "blur" | "text";

export interface Point {
  readonly x: number;
  readonly y: number;
}

export interface Size {
  readonly width: number;
  readonly height: number;
}

export interface NormalizedRect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

export type AnnotationOp =
  | {
      readonly kind: "pen";
      readonly points: readonly Point[];
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "rect";
      readonly rect: NormalizedRect;
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "arrow";
      readonly from: Point;
      readonly to: Point;
      readonly color: string;
      readonly strokeWidth: number;
    }
  | {
      readonly kind: "blur";
      readonly rect: NormalizedRect;
      readonly blockSize: number;
    }
  | {
      readonly kind: "text";
      readonly position: Point;
      readonly text: string;
      readonly color: string;
      readonly fontSize: number;
    };

export interface AnnotationHistory {
  readonly past: readonly AnnotationOp[];
  readonly future: readonly AnnotationOp[];
}

export function createHistory(): AnnotationHistory {
  return { past: [], future: [] };
}

export function canUndo(history: AnnotationHistory): boolean {
  return history.past.length > 0;
}

export function canRedo(history: AnnotationHistory): boolean {
  return history.future.length > 0;
}

function isDegenerateOp(op: AnnotationOp): boolean {
  switch (op.kind) {
    case "pen":
      return op.points.length < 2;
    case "rect":
    case "blur":
      return op.rect.width < 1 || op.rect.height < 1;
    case "arrow":
      return Math.hypot(op.to.x - op.from.x, op.to.y - op.from.y) < 1;
    case "text":
      return op.text.trim().length === 0;
  }
}

export function commitOp(history: AnnotationHistory, op: AnnotationOp): AnnotationHistory {
  if (isDegenerateOp(op)) {
    return history;
  }
  return {
    past: [...history.past, op],
    future: [],
  };
}

export function undoOp(history: AnnotationHistory): AnnotationHistory {
  if (history.past.length === 0) {
    return history;
  }
  const last = history.past[history.past.length - 1]!;
  return {
    past: history.past.slice(0, -1),
    future: [last, ...history.future],
  };
}

export function redoOp(history: AnnotationHistory): AnnotationHistory {
  if (history.future.length === 0) {
    return history;
  }
  const next = history.future[0]!;
  return {
    past: [...history.past, next],
    future: history.future.slice(1),
  };
}

export function resetHistory(history: AnnotationHistory): AnnotationHistory {
  if (history.past.length === 0 && history.future.length === 0) {
    return history;
  }
  return createHistory();
}

function clamp(val: number, min: number, max: number): number {
  return Math.min(Math.max(val, min), max);
}

export function normalizeRect(start: Point, end: Point, bounds: Size): NormalizedRect {
  const x1 = clamp(Math.min(start.x, end.x), 0, bounds.width);
  const y1 = clamp(Math.min(start.y, end.y), 0, bounds.height);
  const x2 = clamp(Math.max(start.x, end.x), 0, bounds.width);
  const y2 = clamp(Math.max(start.y, end.y), 0, bounds.height);
  return {
    x: x1,
    y: y1,
    width: Math.max(0, x2 - x1),
    height: Math.max(0, y2 - y1),
  };
}

export function computeArrowHead(
  from: Point,
  to: Point,
  strokeWidth: number,
): [Point, Point, Point] | null {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const len = Math.hypot(dx, dy);
  if (len < 1) {
    return null;
  }
  const headLength = Math.max(12, strokeWidth * 4);
  const angle = Math.atan2(dy, dx);
  const spread = Math.PI / 6;
  const left: Point = {
    x: to.x - headLength * Math.cos(angle - spread),
    y: to.y - headLength * Math.sin(angle - spread),
  };
  const right: Point = {
    x: to.x - headLength * Math.cos(angle + spread),
    y: to.y - headLength * Math.sin(angle + spread),
  };
  return [to, left, right];
}

export function clientToCanvasPoint(
  clientX: number,
  clientY: number,
  canvasRect: { left: number; top: number; width: number; height: number },
  imageWidth: number,
  imageHeight: number,
): Point {
  if (canvasRect.width <= 0 || canvasRect.height <= 0 || imageWidth <= 0 || imageHeight <= 0) {
    return { x: 0, y: 0 };
  }
  const scaleX = imageWidth / canvasRect.width;
  const scaleY = imageHeight / canvasRect.height;
  return {
    x: clamp((clientX - canvasRect.left) * scaleX, 0, imageWidth),
    y: clamp((clientY - canvasRect.top) * scaleY, 0, imageHeight),
  };
}

export function pixelateRegionRgba(
  rgba: Uint8ClampedArray,
  imageWidth: number,
  imageHeight: number,
  rect: NormalizedRect,
  blockSize: number,
): Uint8ClampedArray {
  const out = new Uint8ClampedArray(rgba);
  const step = Math.max(2, Math.round(blockSize));
  const startX = clamp(Math.floor(rect.x), 0, imageWidth);
  const startY = clamp(Math.floor(rect.y), 0, imageHeight);
  const endX = clamp(Math.ceil(rect.x + rect.width), 0, imageWidth);
  const endY = clamp(Math.ceil(rect.y + rect.height), 0, imageHeight);

  if (endX <= startX || endY <= startY) {
    return out;
  }

  for (let by = startY; by < endY; by += step) {
    const maxY = Math.min(by + step, endY);
    for (let bx = startX; bx < endX; bx += step) {
      const maxX = Math.min(bx + step, endX);
      let rSum = 0;
      let gSum = 0;
      let bSum = 0;
      let aSum = 0;
      let count = 0;

      for (let y = by; y < maxY; y += 1) {
        for (let x = bx; x < maxX; x += 1) {
          const idx = (y * imageWidth + x) * 4;
          rSum += rgba[idx] ?? 0;
          gSum += rgba[idx + 1] ?? 0;
          bSum += rgba[idx + 2] ?? 0;
          aSum += rgba[idx + 3] ?? 0;
          count += 1;
        }
      }

      if (count === 0) continue;
      const rAvg = Math.round(rSum / count);
      const gAvg = Math.round(gSum / count);
      const bAvg = Math.round(bSum / count);
      const aAvg = Math.round(aSum / count);

      for (let y = by; y < maxY; y += 1) {
        for (let x = bx; x < maxX; x += 1) {
          const idx = (y * imageWidth + x) * 4;
          out[idx] = rAvg;
          out[idx + 1] = gAvg;
          out[idx + 2] = bAvg;
          out[idx + 3] = aAvg;
        }
      }
    }
  }

  return out;
}

export function uint8ArrayToBase64(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  const parts: string[] = [];
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, i + chunkSize);
    let chunk = "";
    for (const byte of slice) {
      chunk += String.fromCharCode(byte);
    }
    parts.push(chunk);
  }
  return btoa(parts.join(""));
}
