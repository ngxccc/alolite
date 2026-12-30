import type { Dispatch, MutableRefObject, RefObject, SetStateAction } from "react";
import { GripHorizontal } from "lucide-react";
import type { NormalizedRect, Point } from "@/features/chat/utils/annotation-model";
import { Button } from "@/shared/ui/button";
import { Textarea } from "@/shared/ui/textarea";

export interface ActiveTextDraft {
  position: Point;
  value: string;
  editingIndex: number | null;
}

export interface InlineTextMetrics {
  left: string;
  top: string;
  fontSize: string;
  lineHeight: string;
  width: string;
  height: string;
}

export function computeInlineTextMetrics(
  textDraft: ActiveTextDraft | null,
  imageSize: { width: number; height: number } | null,
  canvasEl: HTMLCanvasElement | null,
  viewportEl: HTMLDivElement | null,
  cacheCanvasEl: HTMLCanvasElement | null,
  fontSize: number,
): InlineTextMetrics | undefined {
  if (!textDraft || !imageSize || !canvasEl || !viewportEl) {
    return undefined;
  }
  const cRect = canvasEl.getBoundingClientRect();
  const vRect = viewportEl.getBoundingClientRect();
  if (cRect.width <= 0 || cRect.height <= 0) return undefined;
  const scaleX = cRect.width / imageSize.width;
  const scaleY = cRect.height / imageSize.height;
  const scaledFontSize = Math.max(1, fontSize * scaleY);
  const lineHeightPx = scaledFontSize * 1.25;
  const displayText = textDraft.value.length > 0 ? textDraft.value : "Nhập chữ…";
  const lines = displayText.split("\n");

  let maxLineWidth = Math.max(72, scaledFontSize * 2.5);
  const measureCtx = cacheCanvasEl?.getContext("2d");
  if (measureCtx) {
    measureCtx.save();
    measureCtx.font = `600 ${fontSize}px Inter, system-ui, sans-serif`;
    for (const line of lines) {
      const w = measureCtx.measureText(line || " ").width * scaleX;
      if (w + 18 > maxLineWidth) {
        maxLineWidth = w + 18;
      }
    }
    measureCtx.restore();
  }

  const screenX = cRect.left - vRect.left + textDraft.position.x * scaleX;
  const screenY = cRect.top - vRect.top + textDraft.position.y * scaleY;
  return {
    left: `${Math.max(4, screenX)}px`,
    top: `${Math.max(4, screenY)}px`,
    fontSize: `${scaledFontSize}px`,
    lineHeight: `${lineHeightPx}px`,
    width: `${Math.ceil(maxLineWidth)}px`,
    height: `${Math.ceil(Math.max(1, lines.length) * lineHeightPx + 4)}px`,
  };
}

interface AnnotationCropBarProps {
  visible: boolean;
  cropDraft: NormalizedRect | null;
  appliedCrop: NormalizedRect | null;
  onApplyCrop: (crop: NormalizedRect) => void;
  onCancelDraft: () => void;
  onClearAppliedCrop: () => void;
}

export function AnnotationCropBar({
  visible,
  cropDraft,
  appliedCrop,
  onApplyCrop,
  onCancelDraft,
  onClearAppliedCrop,
}: AnnotationCropBarProps) {
  if (!visible) return null;

  if (cropDraft && cropDraft.width >= 8 && cropDraft.height >= 8) {
    return (
      <div className="fixed top-16 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-lg border border-border bg-popover/95 px-3 py-1.5 shadow-xl backdrop-blur-md">
        <span className="text-xs text-muted-foreground tabular-nums">
          {Math.round(cropDraft.width)} × {Math.round(cropDraft.height)} px
        </span>
        <Button type="button" size="xs" variant="default" onClick={() => onApplyCrop(cropDraft)}>
          Áp dụng cắt (Enter)
        </Button>
        <Button type="button" size="xs" variant="ghost" onClick={onCancelDraft}>
          Hủy
        </Button>
      </div>
    );
  }

  if (appliedCrop) {
    return (
      <div className="fixed top-16 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-lg border border-border bg-popover/95 px-3 py-1.5 shadow-xl backdrop-blur-md">
        <span className="text-xs text-muted-foreground tabular-nums">
          Đang cắt: {Math.round(appliedCrop.width)} × {Math.round(appliedCrop.height)} px
        </span>
        <Button type="button" size="xs" variant="secondary" onClick={onClearAppliedCrop}>
          Bỏ cắt (Ctrl+A)
        </Button>
      </div>
    );
  }

  return null;
}

interface AnnotationInlineTextEditorProps {
  textDraft: ActiveTextDraft;
  metrics: InlineTextMetrics;
  inkColor: string;
  imageSize: { width: number; height: number } | null;
  canvasRef: RefObject<HTMLCanvasElement | null>;
  textInputRef: RefObject<HTMLTextAreaElement | null>;
  textDragRef: MutableRefObject<{ clientX: number; clientY: number; startPos: Point } | null>;
  setTextDraft: Dispatch<SetStateAction<ActiveTextDraft | null>>;
  onCommit: () => void;
  onCancel: () => void;
}

export function AnnotationInlineTextEditor({
  textDraft,
  metrics,
  inkColor,
  imageSize,
  canvasRef,
  textInputRef,
  textDragRef,
  setTextDraft,
  onCommit,
  onCancel,
}: AnnotationInlineTextEditorProps) {
  return (
    <div className="absolute z-30" style={{ left: metrics.left, top: metrics.top }}>
      <div
        onPointerDown={(e) => {
          e.preventDefault();
          e.stopPropagation();
          e.currentTarget.setPointerCapture(e.pointerId);
          textDragRef.current = {
            clientX: e.clientX,
            clientY: e.clientY,
            startPos: textDraft.position,
          };
        }}
        onPointerMove={(e) => {
          if (!textDragRef.current || !canvasRef.current || !imageSize) return;
          const cRect = canvasRef.current.getBoundingClientRect();
          if (cRect.width <= 0 || cRect.height <= 0) return;
          const scaleX = imageSize.width / cRect.width;
          const scaleY = imageSize.height / cRect.height;
          const dx = (e.clientX - textDragRef.current.clientX) * scaleX;
          const dy = (e.clientY - textDragRef.current.clientY) * scaleY;
          const nextPos = {
            x: Math.min(Math.max(textDragRef.current.startPos.x + dx, 0), imageSize.width - 10),
            y: Math.min(Math.max(textDragRef.current.startPos.y + dy, 0), imageSize.height - 10),
          };
          setTextDraft((prev) => (prev ? { ...prev, position: nextPos } : null));
        }}
        onPointerUp={(e) => {
          if (!textDragRef.current) return;
          if (e.currentTarget.hasPointerCapture(e.pointerId)) {
            e.currentTarget.releasePointerCapture(e.pointerId);
          }
          textDragRef.current = null;
          window.requestAnimationFrame(() => textInputRef.current?.focus());
        }}
        title="Kéo để di chuyển chữ (Enter: xong, Esc: hủy)"
        className="absolute -top-6 left-0 flex cursor-move items-center gap-1 rounded bg-primary/90 px-1.5 py-0.5 text-[10px] font-medium whitespace-nowrap text-primary-foreground shadow"
      >
        <GripHorizontal className="size-3 shrink-0" aria-hidden="true" />
        <span>Di chuyển</span>
      </div>
      <Textarea
        ref={textInputRef}
        wrap="off"
        value={textDraft.value}
        placeholder="Nhập chữ…"
        aria-label="Nội dung chữ chú thích"
        onChange={(e) => setTextDraft((prev) => (prev ? { ...prev, value: e.target.value } : null))}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            e.stopPropagation();
            onCommit();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onCancel();
          }
        }}
        style={{
          width: metrics.width,
          height: metrics.height,
          fontSize: metrics.fontSize,
          lineHeight: metrics.lineHeight,
          color: inkColor,
          fontFamily: "Inter, system-ui, sans-serif",
          fontWeight: 600,
          textShadow: "0 1px 2px rgba(0, 0, 0, 0.65), 0 0 2px rgba(0, 0, 0, 0.55)",
        }}
        className="min-h-0 resize-none overflow-hidden rounded border border-dashed border-primary/85 bg-transparent px-0.5 py-0 whitespace-pre shadow-none placeholder:text-muted-foreground/70 focus-visible:ring-1 focus-visible:ring-primary/70"
      />
    </div>
  );
}
