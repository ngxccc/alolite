import { computeArrowHead, pixelateRegionRgba, type AnnotationOp } from "./annotation-model";

function renderOp(
  ctx: CanvasRenderingContext2D,
  op: AnnotationOp,
  width: number,
  height: number,
): void {
  switch (op.kind) {
    case "pen": {
      if (op.points.length < 2) return;
      ctx.save();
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
  }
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

export async function exportAnnotatedPngBlob(
  image: HTMLImageElement,
  ops: readonly AnnotationOp[],
): Promise<{ bytes: Uint8Array; blob: Blob }> {
  const offscreen = document.createElement("canvas");
  renderAnnotatedCanvas(offscreen, image, ops, null);

  const blob = await new Promise<Blob>((resolve, reject) => {
    offscreen.toBlob((result) => {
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
): Promise<{ bytes: Uint8Array; previewUrl: string; blob: Blob }> {
  const { bytes, blob } = await exportAnnotatedPngBlob(image, ops);
  const previewUrl = URL.createObjectURL(blob);
  return { bytes, previewUrl, blob };
}
