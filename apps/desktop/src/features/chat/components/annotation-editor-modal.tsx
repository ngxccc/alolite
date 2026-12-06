import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import {
  Check,
  Copy,
  Download,
  Grid2x2,
  MoveUpRight,
  Pencil,
  Redo2,
  RotateCcw,
  Square,
  Type,
  Undo2,
  X,
} from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Separator } from "@/shared/ui/separator";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import {
  ANNOTATION_INK_SWATCHES,
  DEFAULT_BLUR_BLOCK_SIZE,
  DEFAULT_INK_COLOR,
  FONT_SIZE_PRESETS,
  STROKE_WIDTH_PRESETS,
  type FontSizePreset,
  type StrokeWidthPreset,
} from "@/features/chat/constants/annotation-palette";
import {
  canRedo,
  canUndo,
  clientToCanvasPoint,
  commitOp,
  createHistory,
  normalizeRect,
  redoOp,
  resetHistory,
  undoOp,
  type AnnotationHistory,
  type AnnotationOp,
  type AnnotationTool,
  type Point,
} from "@/features/chat/utils/annotation-model";
import {
  exportAnnotatedPng,
  exportAnnotatedPngBlob,
  renderAnnotatedCanvas,
} from "@/features/chat/utils/annotation-renderer";
import { useUIStore, type PendingAttachment } from "@/stores";

interface AnnotationEditorModalProps {
  open: boolean;
  attachment: PendingAttachment;
  onConfirm: (next: PendingAttachment) => void;
  onClose: () => void;
}

interface ActiveTextDraft {
  position: Point;
  value: string;
}

const TOOL_ITEMS: readonly {
  id: AnnotationTool;
  label: string;
  Icon: typeof Pencil;
}[] = [
  { id: "pen", label: "Vẽ tự do", Icon: Pencil },
  { id: "rect", label: "Khung chữ nhật", Icon: Square },
  { id: "arrow", label: "Mũi tên", Icon: MoveUpRight },
  { id: "blur", label: "Làm mờ vùng nhạy cảm", Icon: Grid2x2 },
  { id: "text", label: "Chèn chữ", Icon: Type },
];

export function AnnotationEditorModal({
  open,
  attachment,
  onConfirm,
  onClose,
}: AnnotationEditorModalProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const imageRef = useRef<HTMLImageElement | null>(null);
  const dragStartRef = useRef<Point | null>(null);
  const textInputRef = useRef<HTMLInputElement | null>(null);
  const textDraftRef = useRef<ActiveTextDraft | null>(null);

  const [imageSize, setImageSize] = useState<{ width: number; height: number } | null>(null);
  const [tool, setTool] = useState<AnnotationTool>("rect");
  const [inkColor, setInkColor] = useState<string>(DEFAULT_INK_COLOR);
  const [strokeWidth, setStrokeWidth] = useState<StrokeWidthPreset>(4);
  const [fontSize, setFontSize] = useState<FontSizePreset>(24);
  const [history, setHistory] = useState<AnnotationHistory>(createHistory);
  const [draftOp, setDraftOp] = useState<AnnotationOp | null>(null);
  const [textDraft, setTextDraftState] = useState<ActiveTextDraft | null>(null);

  const setTextDraft = useCallback(
    (next: ActiveTextDraft | null | ((prev: ActiveTextDraft | null) => ActiveTextDraft | null)) => {
      if (typeof next === "function") {
        setTextDraftState((prev) => {
          const resolved = next(prev);
          textDraftRef.current = resolved;
          return resolved;
        });
      } else {
        textDraftRef.current = next;
        setTextDraftState(next);
      }
    },
    [],
  );
  const [exporting, setExporting] = useState(false);

  useEffect(() => {
    if (!open || !attachment.previewUrl) return;
    let cancelled = false;
    const img = new window.Image();
    img.addEventListener(
      "load",
      () => {
        if (cancelled) return;
        imageRef.current = img;
        setImageSize({ width: img.naturalWidth, height: img.naturalHeight });
        setHistory(createHistory());
        setDraftOp(null);
        setTextDraft(null);
      },
      { once: true },
    );
    img.src = attachment.previewUrl;
    return () => {
      cancelled = true;
    };
  }, [open, attachment.previewUrl, setTextDraft]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const img = imageRef.current;
    if (!canvas || !img || !imageSize) return;
    renderAnnotatedCanvas(canvas, img, history.past, draftOp);
  }, [history.past, draftOp, imageSize]);

  const textDraftX = textDraft?.position.x ?? null;
  const textDraftY = textDraft?.position.y ?? null;

  useEffect(() => {
    if (textDraftX !== null && textDraftY !== null) {
      window.requestAnimationFrame(() => textInputRef.current?.focus());
    }
  }, [textDraftX, textDraftY]);

  const commitTextDraft = useCallback(() => {
    const current = textDraftRef.current;
    if (!current) return;
    textDraftRef.current = null;
    setTextDraftState(null);
    const cleaned = current.value.trim();
    if (cleaned) {
      setHistory((prev) =>
        commitOp(prev, {
          kind: "text",
          position: current.position,
          text: cleaned,
          color: inkColor,
          fontSize,
        }),
      );
    }
  }, [fontSize, inkColor]);

  const resolveOpsWithActiveTextDraft = useCallback((): readonly AnnotationOp[] => {
    const current = textDraftRef.current;
    if (!current || current.value.trim().length === 0) {
      return history.past;
    }
    return [
      ...history.past,
      {
        kind: "text",
        position: current.position,
        text: current.value.trim(),
        color: inkColor,
        fontSize,
      },
    ];
  }, [fontSize, history.past, inkColor]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput = target?.tagName === "INPUT" || target?.tagName === "TEXTAREA";
      if (e.key === "Escape") {
        if (textDraft) {
          e.preventDefault();
          e.stopPropagation();
          setTextDraft(null);
          return;
        }
        return;
      }
      if (inInput) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (e.shiftKey) {
          setHistory((prev) => redoOp(prev));
        } else {
          setHistory((prev) => undoOp(prev));
        }
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
        e.preventDefault();
        setHistory((prev) => redoOp(prev));
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, textDraft, setTextDraft]);

  const getPointFromPointer = (e: ReactPointerEvent<HTMLCanvasElement>): Point | null => {
    const canvas = canvasRef.current;
    if (!canvas || !imageSize) return null;
    const rect = canvas.getBoundingClientRect();
    return clientToCanvasPoint(e.clientX, e.clientY, rect, imageSize.width, imageSize.height);
  };

  const handlePointerDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    const pt = getPointFromPointer(e);
    if (!pt || !imageSize) return;

    if (tool === "text") {
      if (textDraft) {
        commitTextDraft();
      }
      setTextDraft({ position: pt, value: "" });
      return;
    }

    if (textDraft) {
      commitTextDraft();
    }

    e.currentTarget.setPointerCapture(e.pointerId);
    dragStartRef.current = pt;

    if (tool === "pen") {
      setDraftOp({ kind: "pen", points: [pt], color: inkColor, strokeWidth });
    } else if (tool === "rect") {
      setDraftOp({
        kind: "rect",
        rect: normalizeRect(pt, pt, imageSize),
        color: inkColor,
        strokeWidth,
      });
    } else if (tool === "arrow") {
      setDraftOp({ kind: "arrow", from: pt, to: pt, color: inkColor, strokeWidth });
    } else {
      setDraftOp({
        kind: "blur",
        rect: normalizeRect(pt, pt, imageSize),
        blockSize: DEFAULT_BLUR_BLOCK_SIZE,
      });
    }
  };

  const handlePointerMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const start = dragStartRef.current;
    if (!start || !imageSize) return;
    const pt = getPointFromPointer(e);
    if (!pt) return;

    if (tool === "pen") {
      setDraftOp((prev) =>
        prev?.kind === "pen" ? { ...prev, points: [...prev.points, pt] } : prev,
      );
    } else if (tool === "rect") {
      setDraftOp({
        kind: "rect",
        rect: normalizeRect(start, pt, imageSize),
        color: inkColor,
        strokeWidth,
      });
    } else if (tool === "arrow") {
      setDraftOp({ kind: "arrow", from: start, to: pt, color: inkColor, strokeWidth });
    } else {
      setDraftOp({
        kind: "blur",
        rect: normalizeRect(start, pt, imageSize),
        blockSize: DEFAULT_BLUR_BLOCK_SIZE,
      });
    }
  };

  const finishPointerDrag = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (!dragStartRef.current) return;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    dragStartRef.current = null;
    if (draftOp) {
      setHistory((prev) => commitOp(prev, draftOp));
      setDraftOp(null);
    }
  };

  const handleCopyPng = async () => {
    const img = imageRef.current;
    if (!img) return;
    setExporting(true);
    try {
      const opsToExport = resolveOpsWithActiveTextDraft();
      const { blob } = await exportAnnotatedPngBlob(img, opsToExport);
      if (typeof ClipboardItem !== "undefined") {
        await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
        useUIStore.getState().showToast("Đã sao chép ảnh vào bộ nhớ tạm.", "info");
      } else {
        useUIStore.getState().showToast("Trình duyệt không hỗ trợ sao chép ảnh trực tiếp.", "info");
      }
    } catch {
      useUIStore.getState().showToast("Không thể sao chép ảnh vào bộ nhớ tạm.", "error");
    } finally {
      setExporting(false);
    }
  };

  const handleDownloadPng = async () => {
    const img = imageRef.current;
    if (!img) return;
    setExporting(true);
    try {
      const opsToExport = resolveOpsWithActiveTextDraft();
      const { previewUrl } = await exportAnnotatedPng(img, opsToExport);
      const link = document.createElement("a");
      link.href = previewUrl;
      link.download = attachment.fileName || "screenshot.png";
      link.click();
      window.setTimeout(() => URL.revokeObjectURL(previewUrl), 2000);
      useUIStore.getState().showToast("Đã tải xuống ảnh PNG.", "info");
    } catch {
      useUIStore.getState().showToast("Không thể xuất tệp ảnh PNG.", "error");
    } finally {
      setExporting(false);
    }
  };

  const handleConfirm = async () => {
    const img = imageRef.current;
    if (!img) {
      onClose();
      return;
    }
    const opsToExport = resolveOpsWithActiveTextDraft();
    if (opsToExport.length === 0) {
      onClose();
      return;
    }
    setExporting(true);
    try {
      const { bytes, previewUrl } = await exportAnnotatedPng(img, opsToExport);
      onConfirm({
        fileName: attachment.fileName,
        bytes,
        previewUrl,
      });
    } catch {
      useUIStore.getState().showToast("Không thể lưu ảnh đã chỉnh sửa.", "error");
    } finally {
      setExporting(false);
    }
  };

  const textOverlayStyle =
    textDraft && imageSize
      ? {
          left: `${Math.min(Math.max((textDraft.position.x / imageSize.width) * 100, 1), 72)}%`,
          top: `${Math.min(Math.max((textDraft.position.y / imageSize.height) * 100, 1), 90)}%`,
        }
      : undefined;

  return (
    <Dialog open={open} onOpenChange={(next) => (!next ? onClose() : undefined)}>
      <DialogContent
        showCloseButton={false}
        className="flex h-[88vh] w-[90vw] max-w-[90vw] flex-col gap-3 overflow-hidden p-4"
      >
        <div className="flex items-center justify-between gap-2">
          <div>
            <DialogTitle className="text-sm font-semibold text-foreground">
              Chỉnh sửa ảnh chụp màn hình
            </DialogTitle>
            <DialogDescription className="text-xs text-muted-foreground">
              Vẽ, thêm khung, mũi tên, làm mờ thông tin nhạy cảm hoặc chèn chữ trước khi gửi.
            </DialogDescription>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Đóng trình chỉnh sửa"
            onClick={onClose}
          >
            <X className="size-4" aria-hidden="true" />
          </Button>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 rounded-lg border border-border bg-muted/40 px-2.5 py-1.5">
          <div className="flex items-center gap-1">
            {TOOL_ITEMS.map(({ id, label, Icon }) => (
              <Tooltip key={id}>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant={tool === id ? "default" : "ghost"}
                      size="icon-sm"
                      aria-label={label}
                      onClick={() => setTool(id)}
                    >
                      <Icon className="size-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>{label}</TooltipContent>
              </Tooltip>
            ))}
          </div>

          <Separator orientation="vertical" className="mx-1 h-5" />

          <div className="flex items-center gap-1">
            {ANNOTATION_INK_SWATCHES.map((swatch) => (
              <Tooltip key={swatch.id}>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-xs"
                      aria-label={`Màu ${swatch.label}`}
                      className={
                        inkColor === swatch.hex
                          ? "h-6 w-6 rounded-full p-0.5 ring-2 ring-primary ring-offset-1 ring-offset-background"
                          : "h-6 w-6 rounded-full p-0.5"
                      }
                      onClick={() => setInkColor(swatch.hex)}
                    >
                      <span
                        className="block h-4 w-4 rounded-full border border-border"
                        style={{ backgroundColor: swatch.hex }}
                        aria-hidden="true"
                      />
                    </Button>
                  }
                />
                <TooltipContent>{swatch.label}</TooltipContent>
              </Tooltip>
            ))}
          </div>

          <Separator orientation="vertical" className="mx-1 h-5" />

          {tool === "text" ? (
            <div className="flex items-center gap-1">
              {FONT_SIZE_PRESETS.map((size) => (
                <Button
                  key={size}
                  type="button"
                  variant={fontSize === size ? "secondary" : "ghost"}
                  size="xs"
                  onClick={() => setFontSize(size)}
                >
                  {size}px
                </Button>
              ))}
            </div>
          ) : (
            <div className="flex items-center gap-1">
              {STROKE_WIDTH_PRESETS.map((width) => (
                <Button
                  key={width}
                  type="button"
                  variant={strokeWidth === width ? "secondary" : "ghost"}
                  size="xs"
                  onClick={() => setStrokeWidth(width)}
                >
                  {width}px
                </Button>
              ))}
            </div>
          )}

          <Separator orientation="vertical" className="mx-1 h-5" />

          <div className="flex items-center gap-1">
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Hoàn tác (Ctrl+Z)"
                    disabled={!canUndo(history)}
                    onClick={() => setHistory((prev) => undoOp(prev))}
                  >
                    <Undo2 className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Hoàn tác (Ctrl+Z)</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Làm lại (Ctrl+Y)"
                    disabled={!canRedo(history)}
                    onClick={() => setHistory((prev) => redoOp(prev))}
                  >
                    <Redo2 className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Làm lại (Ctrl+Y)</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Đặt lại nét vẽ"
                    disabled={!canUndo(history) && !canRedo(history)}
                    onClick={() => setHistory((prev) => resetHistory(prev))}
                  >
                    <RotateCcw className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Đặt lại nét vẽ</TooltipContent>
            </Tooltip>
          </div>

          <div className="ml-auto flex items-center gap-1.5">
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Sao chép ảnh"
                    disabled={exporting}
                    onClick={() => void handleCopyPng()}
                  >
                    <Copy className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Sao chép ảnh</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Lưu ảnh PNG"
                    disabled={exporting}
                    onClick={() => void handleDownloadPng()}
                  >
                    <Download className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Lưu ảnh PNG</TooltipContent>
            </Tooltip>

            <Button type="button" variant="outline" size="sm" onClick={onClose}>
              Hủy
            </Button>
            <Button
              type="button"
              variant="default"
              size="sm"
              disabled={exporting}
              onClick={() => void handleConfirm()}
            >
              <Check className="mr-1 size-4" aria-hidden="true" />
              Xong
            </Button>
          </div>
        </div>

        <div className="relative flex min-h-0 flex-1 items-center justify-center overflow-auto rounded-lg border border-border bg-canvas/80 p-3">
          <div className="relative inline-block max-h-full max-w-full">
            <canvas
              ref={canvasRef}
              onPointerDown={handlePointerDown}
              onPointerMove={handlePointerMove}
              onPointerUp={finishPointerDrag}
              onPointerCancel={finishPointerDrag}
              className="block max-h-[68vh] max-w-full cursor-crosshair touch-none rounded shadow-md"
            />
            {textDraft && textOverlayStyle ? (
              <div className="absolute z-10 min-w-36" style={textOverlayStyle}>
                <Input
                  ref={textInputRef}
                  value={textDraft.value}
                  placeholder="Nhập nội dung…"
                  aria-label="Nội dung chữ chú thích"
                  onChange={(e) =>
                    setTextDraft((prev) => (prev ? { ...prev, value: e.target.value } : null))
                  }
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      e.stopPropagation();
                      commitTextDraft();
                    } else if (e.key === "Escape") {
                      e.preventDefault();
                      e.stopPropagation();
                      setTextDraft(null);
                    }
                  }}
                  onBlur={commitTextDraft}
                  className="h-8 bg-background/90 text-xs shadow-md"
                />
              </div>
            ) : null}
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
