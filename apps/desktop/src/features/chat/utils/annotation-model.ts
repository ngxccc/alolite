import { MAX_ZOOM, MIN_ZOOM } from "../constants/annotation-palette";

export type AnnotationTool =
  | "select"
  | "pen"
  | "highlighter"
  | "rect"
  | "ellipse"
  | "arrow"
  | "blur"
  | "text"
  | "callout"
  | "crop";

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
      readonly kind: "highlighter";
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
      readonly kind: "ellipse";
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
    }
  | {
      readonly kind: "callout";
      readonly position: Point;
      readonly number: number;
      readonly color: string;
      readonly size: number;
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
    case "highlighter":
      return op.points.length < 2;
    case "rect":
    case "ellipse":
    case "blur":
      return op.rect.width < 1 || op.rect.height < 1;
    case "arrow":
      return Math.hypot(op.to.x - op.from.x, op.to.y - op.from.y) < 1;
    case "text":
      return op.text.trim().length === 0;
    case "callout":
      return op.number < 1 || op.size < 4;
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

export function removeOpAt(history: AnnotationHistory, index: number): AnnotationHistory {
  if (index < 0 || index >= history.past.length) {
    return history;
  }
  return {
    past: history.past.filter((_, idx) => idx !== index),
    future: [],
  };
}

export function updateOpAt(
  history: AnnotationHistory,
  index: number,
  nextOp: AnnotationOp,
): AnnotationHistory {
  if (index < 0 || index >= history.past.length || isDegenerateOp(nextOp)) {
    return history;
  }
  return {
    past: history.past.map((op, idx) => (idx === index ? nextOp : op)),
    future: [],
  };
}

function clamp(val: number, min: number, max: number): number {
  return Math.min(Math.max(val, min), max);
}

export function clampZoom(val: number): number {
  return clamp(Number(val.toFixed(2)), MIN_ZOOM, MAX_ZOOM);
}

export function zoomAtPoint(params: {
  zoom: number;
  pan: Point;
  nextZoom: number;
  cursorX: number;
  cursorY: number;
  viewportCenterX: number;
  viewportCenterY: number;
}): { zoom: number; pan: Point } {
  const clamped = clampZoom(params.nextZoom);
  if (clamped === params.zoom) {
    return { zoom: params.zoom, pan: params.pan };
  }
  const ratio = clamped / params.zoom;
  const dx = params.cursorX - params.viewportCenterX;
  const dy = params.cursorY - params.viewportCenterY;
  return {
    zoom: clamped,
    pan: {
      x: dx - (dx - params.pan.x) * ratio,
      y: dy - (dy - params.pan.y) * ratio,
    },
  };
}

export function sanitizeFileName(raw: string, fallback = "screenshot.png"): string {
  const cleaned = raw
    .trim()
    .replace(/[\\/:*?"<>|]+/g, "_")
    .replace(/\s+/g, " ");
  if (!cleaned) {
    return fallback;
  }
  if (/\.png$/i.test(cleaned)) {
    return cleaned;
  }
  const withoutTrailingDots = cleaned.replace(/\.+$/, "");
  return withoutTrailingDots ? `${withoutTrailingDots}.png` : fallback;
}

export function appendPenPoint(
  points: readonly Point[],
  next: Point,
  minDistance = 1.5,
): readonly Point[] {
  const prev = points[points.length - 1];
  if (!prev) {
    return [next];
  }
  if (Math.hypot(next.x - prev.x, next.y - prev.y) < minDistance) {
    return points;
  }
  return [...points, next];
}

export function nextCalloutNumber(ops: readonly AnnotationOp[]): number {
  let maxNum = 0;
  for (const op of ops) {
    if (op.kind === "callout" && op.number > maxNum) {
      maxNum = op.number;
    }
  }
  return maxNum + 1;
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

export function getOpBounds(op: AnnotationOp): NormalizedRect {
  switch (op.kind) {
    case "rect":
    case "ellipse":
    case "blur":
      return op.rect;
    case "arrow": {
      const minX = Math.min(op.from.x, op.to.x);
      const minY = Math.min(op.from.y, op.to.y);
      const maxX = Math.max(op.from.x, op.to.x);
      const maxY = Math.max(op.from.y, op.to.y);
      return { x: minX, y: minY, width: maxX - minX, height: maxY - minY };
    }
    case "pen":
    case "highlighter": {
      let minX = Infinity;
      let minY = Infinity;
      let maxX = -Infinity;
      let maxY = -Infinity;
      for (const pt of op.points) {
        if (pt.x < minX) minX = pt.x;
        if (pt.y < minY) minY = pt.y;
        if (pt.x > maxX) maxX = pt.x;
        if (pt.y > maxY) maxY = pt.y;
      }
      if (!Number.isFinite(minX)) {
        return { x: 0, y: 0, width: 0, height: 0 };
      }
      return { x: minX, y: minY, width: maxX - minX, height: maxY - minY };
    }
    case "text": {
      const lines = op.text.split("\n");
      const maxChars = lines.reduce((max, line) => Math.max(max, line.length), 1);
      const width = Math.max(op.fontSize, maxChars * op.fontSize * 0.62);
      const height = Math.max(op.fontSize * 1.25, lines.length * op.fontSize * 1.25);
      return { x: op.position.x, y: op.position.y, width, height };
    }
    case "callout": {
      const r = op.size / 2;
      return {
        x: op.position.x - r,
        y: op.position.y - r,
        width: op.size,
        height: op.size,
      };
    }
  }
}

export function hitTestOps(
  ops: readonly AnnotationOp[],
  point: Point,
  tolerance = 8,
): number | null {
  for (let i = ops.length - 1; i >= 0; i -= 1) {
    const op = ops[i]!;
    const box = getOpBounds(op);
    if (
      point.x >= box.x - tolerance &&
      point.x <= box.x + box.width + tolerance &&
      point.y >= box.y - tolerance &&
      point.y <= box.y + box.height + tolerance
    ) {
      return i;
    }
  }
  return null;
}

export function moveOp(op: AnnotationOp, dx: number, dy: number): AnnotationOp {
  switch (op.kind) {
    case "pen":
    case "highlighter":
      return {
        ...op,
        points: op.points.map((pt) => ({ x: pt.x + dx, y: pt.y + dy })),
      };
    case "rect":
    case "ellipse":
    case "blur":
      return {
        ...op,
        rect: { ...op.rect, x: op.rect.x + dx, y: op.rect.y + dy },
      };
    case "arrow":
      return {
        ...op,
        from: { x: op.from.x + dx, y: op.from.y + dy },
        to: { x: op.to.x + dx, y: op.to.y + dy },
      };
    case "text":
    case "callout":
      return {
        ...op,
        position: { x: op.position.x + dx, y: op.position.y + dy },
      };
  }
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
