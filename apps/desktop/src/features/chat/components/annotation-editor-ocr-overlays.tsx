import type { RefObject } from "react";
import { Copy, CornerDownLeft, Loader2, X } from "lucide-react";
import type { OcrLineDto, OcrProgressDto } from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Textarea } from "@/shared/ui/textarea";
import { cn } from "cn";
import { useUIStore } from "@/stores";

interface AnnotationOcrCanvasLayerProps {
  ocrLines: readonly OcrLineDto[];
  imageSize: { width: number; height: number } | null;
  canvasRef: RefObject<HTMLCanvasElement | null>;
  spacePressed: boolean;
}

export function AnnotationOcrCanvasLayer({
  ocrLines,
  imageSize,
  canvasRef,
  spacePressed,
}: AnnotationOcrCanvasLayerProps) {
  if (ocrLines.length === 0 || !imageSize) return null;

  return (
    <div
      aria-label="Lớp văn bản OCR trên ảnh"
      onPointerDown={(e) => {
        if (!spacePressed) {
          e.stopPropagation();
        }
      }}
      className={cn(
        "absolute inset-0 z-10",
        spacePressed ? "pointer-events-none" : "pointer-events-auto",
      )}
    >
      {ocrLines.map((line, index) => {
        const rawCanvasWidth = canvasRef.current?.clientWidth ?? 0;
        const rawCanvasHeight = canvasRef.current?.clientHeight ?? 0;
        const canvasWidth = rawCanvasWidth > 0 ? rawCanvasWidth : imageSize.width;
        const canvasHeight = rawCanvasHeight > 0 ? rawCanvasHeight : imageSize.height;
        const scaledFontSize = Math.max(
          8,
          Math.round(line.height * 0.55 * (canvasHeight / imageSize.height)),
        );
        const boxCssWidth = line.width * (canvasWidth / imageSize.width);
        const ctx = canvasRef.current?.getContext("2d");
        let scaleX = 1;
        if (ctx && boxCssWidth > 0) {
          ctx.font = `${scaledFontSize}px sans-serif`;
          const measured = ctx.measureText(line.text).width;
          if (measured > 0) {
            scaleX = boxCssWidth / measured;
          }
        }
        return (
          <div
            key={`${index}-${Math.round(line.x)}-${Math.round(line.y)}`}
            title={line.text}
            style={{
              left: `${(line.x / imageSize.width) * 100}%`,
              top: `${(line.y / imageSize.height) * 100}%`,
              width: `${(line.width / imageSize.width) * 100}%`,
              height: `${(line.height / imageSize.height) * 100}%`,
            }}
            className="absolute flex cursor-text items-center overflow-hidden rounded-[3px] border border-primary/40 bg-primary/5 transition-colors hover:border-primary hover:bg-primary/15"
          >
            <span
              style={{
                fontSize: `${scaledFontSize}px`,
                fontFamily: "sans-serif",
                transform: `scaleX(${scaleX})`,
              }}
              className="inline-block origin-left leading-none whitespace-pre text-transparent select-text selection:bg-primary/35 selection:text-transparent"
            >
              {line.text}
            </span>
          </div>
        );
      })}
    </div>
  );
}

interface AnnotationOcrPanelsProps {
  ocrLoading: boolean;
  ocrProgress: OcrProgressDto | null;
  ocrText: string | null;
  ocrLinesCount: number;
  ocrEngine: string | null;
  onCancelOcr: () => void;
  onCopyOcrText: () => void;
  onInsertOcrText?: (text: string) => void;
  onClearOcr: () => void;
}

export function AnnotationOcrPanels({
  ocrLoading,
  ocrProgress,
  ocrText,
  ocrLinesCount,
  ocrEngine,
  onCancelOcr,
  onCopyOcrText,
  onInsertOcrText,
  onClearOcr,
}: AnnotationOcrPanelsProps) {
  return (
    <>
      {ocrLoading ? (
        <div className="fixed top-16 right-4 z-30 flex items-center gap-3 rounded-xl border border-border bg-popover/95 px-3 py-2 text-xs text-foreground shadow-2xl backdrop-blur-md">
          <Loader2 className="size-3.5 shrink-0 animate-spin text-primary" aria-hidden="true" />
          <span className="tabular-nums">
            {ocrProgress?.stage === "downloading"
              ? (() => {
                  const dlMb = (ocrProgress.downloaded_bytes / (1024 * 1024)).toFixed(1);
                  if (ocrProgress.total_bytes && ocrProgress.total_bytes > 0) {
                    const totalMb = (ocrProgress.total_bytes / (1024 * 1024)).toFixed(1);
                    const pct = Math.min(
                      100,
                      Math.round((ocrProgress.downloaded_bytes / ocrProgress.total_bytes) * 100),
                    );
                    return `Đang tải model OCR (${ocrProgress.model ?? ""}): ${dlMb}/${totalMb} MB (${pct}%)`;
                  }
                  return `Đang tải model OCR (${ocrProgress.model ?? ""}): ${dlMb} MB`;
                })()
              : "Đang nhận diện văn bản..."}
          </span>
          <Button type="button" variant="outline" size="xs" onClick={onCancelOcr}>
            Hủy
          </Button>
        </div>
      ) : null}

      {ocrText !== null && ocrLinesCount > 0 ? (
        <div className="fixed top-16 right-4 z-30 flex flex-wrap items-center gap-2 rounded-xl border border-border bg-popover/95 px-3 py-2 shadow-2xl backdrop-blur-md">
          <span className="text-xs font-medium text-foreground tabular-nums">
            Đã nhận diện {ocrLinesCount} dòng — kéo chuột trên ảnh để bôi đen
          </span>
          <Button type="button" variant="outline" size="xs" onClick={onCopyOcrText}>
            <Copy className="mr-1 size-3.5" aria-hidden="true" />
            Sao chép tất cả
          </Button>
          {onInsertOcrText ? (
            <Button
              type="button"
              variant="default"
              size="xs"
              onClick={() => {
                onInsertOcrText(ocrText);
                useUIStore.getState().showToast("Đã chèn văn bản vào tin nhắn.", "info");
              }}
            >
              <CornerDownLeft className="mr-1 size-3.5" aria-hidden="true" />
              Chèn tất cả
            </Button>
          ) : null}
          <Button
            type="button"
            variant="ghost"
            size="icon-xs"
            aria-label="Đóng lớp kết quả OCR"
            onClick={onClearOcr}
          >
            <X className="size-3.5" aria-hidden="true" />
          </Button>
        </div>
      ) : ocrText !== null ? (
        <div className="fixed top-16 right-4 z-30 flex w-80 max-w-[92vw] flex-col gap-2 rounded-xl border border-border bg-popover/95 p-3 shadow-2xl backdrop-blur-md">
          <div className="flex items-center justify-between gap-2">
            <div className="text-xs font-semibold text-foreground">
              Văn bản đã nhận diện{ocrEngine ? ` (${ocrEngine})` : ""}
            </div>
            <div className="flex items-center gap-1">
              <Button type="button" variant="outline" size="xs" onClick={onCopyOcrText}>
                <Copy className="mr-1 size-3.5" aria-hidden="true" />
                Sao chép
              </Button>
              {onInsertOcrText ? (
                <Button
                  type="button"
                  variant="default"
                  size="xs"
                  onClick={() => {
                    onInsertOcrText(ocrText);
                    useUIStore.getState().showToast("Đã chèn văn bản vào tin nhắn.", "info");
                  }}
                >
                  <CornerDownLeft className="mr-1 size-3.5" aria-hidden="true" />
                  Chèn
                </Button>
              ) : null}
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="Đóng khung kết quả OCR"
                onClick={onClearOcr}
              >
                <X className="size-3.5" aria-hidden="true" />
              </Button>
            </div>
          </div>
          <Textarea
            readOnly
            value={ocrText}
            rows={4}
            aria-label="Văn bản nhận diện từ OCR"
            className="max-h-40 resize-none bg-background text-xs select-text"
          />
        </div>
      ) : null}
    </>
  );
}
