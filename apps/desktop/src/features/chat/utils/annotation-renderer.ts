import {
  computeArrowHead,
  pixelateRegionRgba,
  type AnnotationOp,
  type NormalizedRect,
} from "./annotation-model";

function renderOp(
  ctx: CanvasRenderingContext2D,
  op: AnnotationOp,
  width: number,
  height: number,
): void {
  switch (op.kind) {
    case "pen":
    case "highlighter": {
      if (op.points.length < 2) return;
      ctx.save();
      if (op.kind === "highlighter") {
        ctx.globalAlpha = 0.35;
      }
      ctx.strokeStyle = op.color;
      ctx.lineWidth = op.strokeWidth;
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      ctx.beginPath();
      const first = op.points[0]!;
      ctx.moveTo(first.x, first.y);
      for (let i = 1; i < op.points.length; i += 1) {
        const pt = op.points[i]!;
        ctx.lineTo(pt.x, pt.y);
      }
      ctx.stroke();
      ctx.restore();
      return;
    }
    case "rect": {
      ctx.save();
      ctx.strokeStyle = op.color;
      ctx.lineWidth = op.strokeWidth;
      ctx.lineJoin = "miter";
      ctx.strokeRect(op.rect.x, op.rect.y, op.rect.width, op.rect.height);
      ctx.restore();
      return;
    }
    case "ellipse": {
      const rx = op.rect.width / 2;
      const ry = op.rect.height / 2;
      if (rx < 0.5 || ry < 0.5) return;
      ctx.save();
      ctx.strokeStyle = op.color;
      ctx.lineWidth = op.strokeWidth;
      ctx.beginPath();
      ctx.ellipse(op.rect.x + rx, op.rect.y + ry, rx, ry, 0, 0, Math.PI * 2);
      ctx.stroke();
      ctx.restore();
      return;
    }
    case "arrow": {
      const head = computeArrowHead(op.from, op.to, op.strokeWidth);
      if (!head) return;
      const [tip, left, right] = head;
      ctx.save();
      ctx.strokeStyle = op.color;
      ctx.fillStyle = op.color;
      ctx.lineWidth = op.strokeWidth;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(op.from.x, op.from.y);
      ctx.lineTo(tip.x, tip.y);
      ctx.stroke();

      ctx.beginPath();
      ctx.moveTo(tip.x, tip.y);
      ctx.lineTo(left.x, left.y);
      ctx.lineTo(right.x, right.y);
      ctx.closePath();
      ctx.fill();
      ctx.restore();
      return;
    }
    case "blur": {
      const rx = Math.max(0, Math.floor(op.rect.x));
      const ry = Math.max(0, Math.floor(op.rect.y));
      const rw = Math.min(width - rx, Math.ceil(op.rect.width));
      const rh = Math.min(height - ry, Math.ceil(op.rect.height));
      if (rw < 1 || rh < 1) return;
      const imageData = ctx.getImageData(rx, ry, rw, rh);
      const pixelated = pixelateRegionRgba(
        imageData.data,
        rw,
        rh,
        { x: 0, y: 0, width: rw, height: rh },
        op.blockSize,
      );
      imageData.data.set(pixelated);
      ctx.putImageData(imageData, rx, ry);
      return;
    }
    case "text": {
      const lines = op.text.split("\n");
      ctx.save();
      ctx.font = `600 ${op.fontSize}px Inter, system-ui, sans-serif`;
      ctx.textBaseline = "top";
      ctx.lineWidth = Math.max(2, Math.round(op.fontSize / 10));
      ctx.strokeStyle = "rgba(0, 0, 0, 0.55)";
      ctx.fillStyle = op.color;
      const lineHeight = op.fontSize * 1.25;
      for (let i = 0; i < lines.length; i += 1) {
        const line = lines[i] ?? "";
        const y = op.position.y + i * lineHeight;
        ctx.strokeText(line, op.position.x, y);
        ctx.fillText(line, op.position.x, y);
      }
      ctx.restore();
      return;
    }
    case "callout": {
      const radius = Math.max(8, op.size / 2);
      ctx.save();
      ctx.shadowColor = "rgba(0, 0, 0, 0.45)";
      ctx.shadowBlur = 6;
      ctx.fillStyle = op.color;
      ctx.beginPath();
      ctx.arc(op.position.x, op.position.y, radius, 0, Math.PI * 2);
      ctx.fill();

      ctx.shadowBlur = 0;
      ctx.lineWidth = Math.max(2, Math.round(radius / 6));
      ctx.strokeStyle = "#ffffff";
      ctx.stroke();

      ctx.fillStyle = "#ffffff";
      ctx.font = `700 ${Math.round(op.size * 0.54)}px Inter, system-ui, sans-serif`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(String(op.number), op.position.x, op.position.y + 0.5);
      ctx.restore();
      return;
    }
  }
}

function drawSelectionBox(ctx: CanvasRenderingContext2D, rect: NormalizedRect): void {
  const pad = 6;
  ctx.save();
  ctx.strokeStyle = "#3b82f6";
  ctx.lineWidth = 2;
  ctx.setLineDash([6, 4]);
  ctx.strokeRect(rect.x - pad, rect.y - pad, rect.width + pad * 2, rect.height + pad * 2);
  ctx.restore();
}

function drawCropOverlay(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  cropRect: NormalizedRect,
): void {
  ctx.save();
  ctx.fillStyle = "rgba(0, 0, 0, 0.55)";
  ctx.beginPath();
  ctx.rect(0, 0, width, height);
  ctx.rect(cropRect.x, cropRect.y, cropRect.width, cropRect.height);
  ctx.fill("evenodd");

  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 2;
  ctx.strokeRect(cropRect.x, cropRect.y, cropRect.width, cropRect.height);
  ctx.restore();
}

export function renderAnnotatedCanvas(
  canvas: HTMLCanvasElement,
  image: HTMLImageElement,
  ops: readonly AnnotationOp[],
  draftOp: AnnotationOp | null = null,
): void {
  const width = image.naturalWidth || image.width;
  const height = image.naturalHeight || image.height;
  if (width <= 0 || height <= 0) return;

  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }

  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return;

  ctx.clearRect(0, 0, width, height);
  ctx.drawImage(image, 0, 0, width, height);

  for (const op of ops) {
    renderOp(ctx, op, width, height);
  }
  if (draftOp) {
    renderOp(ctx, draftOp, width, height);
  }
}

export function renderCompositeFrame(
  displayCanvas: HTMLCanvasElement,
  cacheCanvas: HTMLCanvasElement,
  options?: {
    draftOp?: AnnotationOp | null;
    selectionBounds?: NormalizedRect | null;
    cropOverlay?: NormalizedRect | null;
  },
): void {
  const width = cacheCanvas.width;
  const height = cacheCanvas.height;
  if (width <= 0 || height <= 0) return;

  if (displayCanvas.width !== width || displayCanvas.height !== height) {
    displayCanvas.width = width;
    displayCanvas.height = height;
  }

  const ctx = displayCanvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return;

  ctx.clearRect(0, 0, width, height);
  ctx.drawImage(cacheCanvas, 0, 0);

  if (options?.draftOp) {
    renderOp(ctx, options.draftOp, width, height);
  }
  if (options?.selectionBounds) {
    drawSelectionBox(ctx, options.selectionBounds);
  }
  if (options?.cropOverlay) {
    drawCropOverlay(ctx, width, height, options.cropOverlay);
  }
}

export async function exportAnnotatedPngBlob(
  image: HTMLImageElement,
  ops: readonly AnnotationOp[],
  cropRect?: NormalizedRect | null,
): Promise<{ bytes: Uint8Array; blob: Blob }> {
  const offscreen = document.createElement("canvas");
  renderAnnotatedCanvas(offscreen, image, ops, null);

  let targetCanvas = offscreen;
  if (cropRect && cropRect.width >= 2 && cropRect.height >= 2) {
    const sx = Math.max(0, Math.floor(cropRect.x));
    const sy = Math.max(0, Math.floor(cropRect.y));
    const sw = Math.min(offscreen.width - sx, Math.round(cropRect.width));
    const sh = Math.min(offscreen.height - sy, Math.round(cropRect.height));
    if (sw >= 2 && sh >= 2) {
      const cropped = document.createElement("canvas");
      cropped.width = sw;
      cropped.height = sh;
      const cctx = cropped.getContext("2d");
      if (cctx) {
        cctx.drawImage(offscreen, sx, sy, sw, sh, 0, 0, sw, sh);
        targetCanvas = cropped;
      }
    }
  }

  const blob = await new Promise<Blob>((resolve, reject) => {
    targetCanvas.toBlob((result) => {
      if (result) {
        resolve(result);
      } else {
        reject(new Error("Không thể xuất ảnh PNG từ canvas."));
      }
    }, "image/png");
  });

  const bytes = new Uint8Array(await blob.arrayBuffer());
  return { bytes, blob };
}

export async function exportAnnotatedPng(
  image: HTMLImageElement,
  ops: readonly AnnotationOp[],
  cropRect?: NormalizedRect | null,
): Promise<{ bytes: Uint8Array; previewUrl: string; blob: Blob }> {
  const { bytes, blob } = await exportAnnotatedPngBlob(image, ops, cropRect);
  const previewUrl = URL.createObjectURL(blob);
  return { bytes, previewUrl, blob };
}
