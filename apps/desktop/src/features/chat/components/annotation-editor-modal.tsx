import { clampZoom } from "@/shared/lib/zoom";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Dialog, DialogContent } from "@/shared/ui/dialog";
import {
  CALLOUT_SIZE_PRESETS,
  DEFAULT_BLUR_BLOCK_SIZE,
  DEFAULT_CALLOUT_SIZE,
  DEFAULT_HIGHLIGHTER_WIDTH,
  DEFAULT_INK_COLOR,
  FONT_SIZE_PRESETS,
  HIGHLIGHTER_WIDTH_PRESETS,
  MAX_BLUR_BLOCK_SIZE,
  MAX_CALLOUT_SIZE,
  MAX_FONT_SIZE,
  MAX_HIGHLIGHTER_WIDTH,
  MAX_STROKE_WIDTH,
  MIN_BLUR_BLOCK_SIZE,
  MIN_CALLOUT_SIZE,
  MIN_FONT_SIZE,
  MIN_HIGHLIGHTER_WIDTH,
  MIN_STROKE_WIDTH,
  STROKE_WIDTH_PRESETS,
} from "@/features/chat/constants/annotation-palette";
import {
  commitOp,
  createHistory,
  getOpBounds,
  redoOp,
  removeOpAt,
  resetHistory,
  sanitizeFileName,
  undoOp,
  updateOpAt,
  type AnnotationHistory,
  type AnnotationOp,
  type AnnotationTool,
  type NormalizedRect,
  type Point,
} from "@/features/chat/utils/annotation-model";
import {
  renderAnnotatedCanvas,
  renderCompositeFrame,
} from "@/features/chat/utils/annotation-renderer";
import { cn } from "cn";
import type { PendingAttachment } from "@/stores";
import { AnnotationCropBar } from "./annotation-editor/annotation-crop-bar";
import {
  AnnotationInlineTextEditor,
  computeInlineTextMetrics,
} from "./annotation-editor/annotation-inline-text-editor";
import {
  AnnotationOcrCanvasLayer,
  AnnotationOcrPanels,
} from "./annotation-editor/annotation-ocr-overlays";
import { AnnotationToolDock } from "./annotation-editor/annotation-tool-dock";
import { AnnotationTopBar } from "./annotation-editor/annotation-top-bar";
import type { ActiveTextDraft, SizeControlConfig } from "./annotation-editor/types";
import { useAnnotationExport } from "./annotation-editor/use-annotation-export";
import { useAnnotationKeyboard } from "./annotation-editor/use-annotation-keyboard";
import { useAnnotationOcr } from "./annotation-editor/use-annotation-ocr";
import { useAnnotationPointer } from "./annotation-editor/use-annotation-pointer";

interface AnnotationEditorModalProps {
  open: boolean;
  attachment: PendingAttachment;
  canAttachToChat?: boolean;
  onConfirm: (next: PendingAttachment) => void;
  onInsertOcrText?: (text: string) => void;
  onClose: () => void;
}

export function AnnotationEditorModal({
  open,
  attachment,
  canAttachToChat = true,
  onConfirm,
  onInsertOcrText,
  onClose,
}: AnnotationEditorModalProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const cacheCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const imageRef = useRef<HTMLImageElement | null>(null);
  const activeDraftOpRef = useRef<AnnotationOp | null>(null);
  const rafIdRef = useRef<number | null>(null);
  const textInputRef = useRef<HTMLTextAreaElement | null>(null);
  const textDraftRef = useRef<ActiveTextDraft | null>(null);

  const [imageSize, setImageSize] = useState<{ width: number; height: number } | null>(null);
  const [fileNameDraft, setFileNameDraft] = useState<string>(attachment.fileName);
  const [tool, setTool] = useState<AnnotationTool>("rect");
  const [inkColor, setInkColor] = useState<string>(DEFAULT_INK_COLOR);
  const [strokeWidth, setStrokeWidth] = useState<number>(4);
  const [highlighterWidth, setHighlighterWidth] = useState<number>(DEFAULT_HIGHLIGHTER_WIDTH);
  const [fontSize, setFontSize] = useState<number>(24);
  const [calloutSize, setCalloutSize] = useState<number>(DEFAULT_CALLOUT_SIZE);
  const [blurBlockSize, setBlurBlockSize] = useState<number>(DEFAULT_BLUR_BLOCK_SIZE);

  const [history, setHistory] = useState<AnnotationHistory>(createHistory);
  const [selectedOpIndex, setSelectedOpIndex] = useState<number | null>(null);
  const [hiddenOpIndex, setHiddenOpIndex] = useState<number | null>(null);
  const [draftOp, setDraftOp] = useState<AnnotationOp | null>(null);
  const [textDraft, setTextDraftState] = useState<ActiveTextDraft | null>(null);
  const [cropDraft, setCropDraft] = useState<NormalizedRect | null>(null);
  const [appliedCrop, setAppliedCrop] = useState<NormalizedRect | null>(null);

  const [zoom, setZoom] = useState<number>(1);
  const [pan, setPan] = useState<Point>({ x: 0, y: 0 });
  const [spacePressed, setSpacePressed] = useState<boolean>(false);
  const [isPanning, setIsPanning] = useState<boolean>(false);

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

  const resolveOpsWithActiveTextDraft = useCallback((): readonly AnnotationOp[] => {
    const current = textDraftRef.current;
    if (!current || current.value.trim().length === 0) return history.past;
    const textOp: AnnotationOp = {
      kind: "text",
      position: current.position,
      text: current.value.replace(/\s+$/, ""),
      color: inkColor,
      fontSize,
    };
    if (current.editingIndex !== null) {
      return history.past.map((op, idx) => (idx === current.editingIndex ? textOp : op));
    }
    return [...history.past, textOp];
  }, [fontSize, history.past, inkColor]);

  const resolvedFileName = sanitizeFileName(fileNameDraft, attachment.fileName || "screenshot.png");
  const ocr = useAnnotationOcr({ open, imageRef, appliedCrop, resolveOpsWithActiveTextDraft });
  const { resetOcrState, cleanupOcr } = ocr;
  const exportActions = useAnnotationExport({
    imageRef,
    attachment,
    resolvedFileName,
    appliedCrop,
    resolveOpsWithActiveTextDraft,
    onConfirm,
    onClose,
  });

  useEffect(() => {
    if (!open || !attachment.previewUrl) return;
    let cancelled = false;
    setFileNameDraft(attachment.fileName || "screenshot.png");
    const img = new window.Image();
    img.addEventListener(
      "load",
      () => {
        if (cancelled) return;
        imageRef.current = img;
        setImageSize({ width: img.naturalWidth, height: img.naturalHeight });
        setHistory(createHistory());
        setSelectedOpIndex(null);
        setHiddenOpIndex(null);
        setDraftOp(null);
        activeDraftOpRef.current = null;
        setTextDraft(null);
        setCropDraft(null);
        setAppliedCrop(null);
        setZoom(1);
        setPan({ x: 0, y: 0 });
        resetOcrState();
      },
      { once: true },
    );
    img.src = attachment.previewUrl;
    return () => {
      cancelled = true;
      cleanupOcr();
      if (cacheCanvasRef.current) {
        cacheCanvasRef.current.width = 0;
        cacheCanvasRef.current.height = 0;
      }
    };
  }, [open, attachment.previewUrl, attachment.fileName, setTextDraft, resetOcrState, cleanupOcr]);

  // Layer 1: Rebuild offscreen cache only when committed ops, hiddenOpIndex, or image changes.
  useEffect(() => {
    const img = imageRef.current;
    if (!img || !imageSize) return;
    cacheCanvasRef.current ??= document.createElement("canvas");
    const visibleOps =
      hiddenOpIndex === null
        ? history.past
        : history.past.filter((_, idx) => idx !== hiddenOpIndex);
    renderAnnotatedCanvas(cacheCanvasRef.current, img, visibleOps, null);
  }, [history.past, hiddenOpIndex, imageSize]);

  // Layer 2: Composite cache with active draft, selection, and crop overlay via rAF.
  const flushComposite = useCallback(() => {
    rafIdRef.current = null;
    const display = canvasRef.current;
    const cache = cacheCanvasRef.current;
    if (!display || !cache || cache.width === 0) return;

    const selectedOp =
      selectedOpIndex !== null && hiddenOpIndex === null
        ? (history.past[selectedOpIndex] ?? null)
        : null;
    renderCompositeFrame(display, cache, {
      draftOp: activeDraftOpRef.current ?? draftOp,
      selectionBounds: selectedOp ? getOpBounds(selectedOp) : null,
      cropOverlay: cropDraft ?? appliedCrop,
    });
  }, [appliedCrop, cropDraft, draftOp, hiddenOpIndex, history.past, selectedOpIndex]);

  const scheduleComposite = useCallback(() => {
    if (rafIdRef.current !== null) return;
    rafIdRef.current = window.requestAnimationFrame(flushComposite);
  }, [flushComposite]);

  useEffect(() => {
    scheduleComposite();
    return () => {
      if (rafIdRef.current !== null) {
        window.cancelAnimationFrame(rafIdRef.current);
        rafIdRef.current = null;
      }
    };
  }, [scheduleComposite]);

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
    setHiddenOpIndex(null);

    const cleaned = current.value.replace(/\s+$/, "");
    if (current.editingIndex !== null) {
      if (cleaned.trim().length > 0) {
        setHistory((prev) =>
          updateOpAt(prev, current.editingIndex!, {
            kind: "text",
            position: current.position,
            text: cleaned,
            color: inkColor,
            fontSize,
          }),
        );
        setSelectedOpIndex(current.editingIndex);
      } else {
        setHistory((prev) => removeOpAt(prev, current.editingIndex!));
        setSelectedOpIndex(null);
      }
      return;
    }

    if (cleaned.trim().length > 0) {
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

  const resetView = useCallback(() => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
  }, []);

  const applyButtonZoom = useCallback((nextZoom: number) => {
    const clamped = clampZoom(nextZoom);
    setZoom(clamped);
    if (clamped <= 1) setPan({ x: 0, y: 0 });
  }, []);

  useAnnotationKeyboard({
    open,
    textDraftRef,
    appliedCrop,
    cropDraft,
    selectedOpIndex,
    tool,
    zoom,
    setSpacePressed,
    setTextDraft,
    setHiddenOpIndex,
    setCropDraft,
    setAppliedCrop,
    setSelectedOpIndex,
    setHistory,
    setTool,
    applyButtonZoom,
    resetView,
  });

  const pointer = useAnnotationPointer({
    canvasRef,
    viewportRef,
    activeDraftOpRef,
    textDraftRef,
    imageSize,
    tool,
    inkColor,
    strokeWidth,
    highlighterWidth,
    calloutSize,
    blurBlockSize,
    history,
    zoom,
    pan,
    spacePressed,
    setZoom,
    setPan,
    setIsPanning,
    setHistory,
    setSelectedOpIndex,
    setHiddenOpIndex,
    setDraftOp,
    setCropDraft,
    setInkColor,
    setFontSize,
    setTextDraft,
    commitTextDraft,
    scheduleComposite,
  });

  const inlineTextMetrics = computeInlineTextMetrics(
    textDraft,
    imageSize,
    canvasRef.current,
    viewportRef.current,
    cacheCanvasRef.current,
    fontSize,
  );

  const activeSizeControl: SizeControlConfig = (() => {
    switch (tool) {
      case "text":
        return {
          label: "Cỡ chữ",
          value: fontSize,
          min: MIN_FONT_SIZE,
          max: MAX_FONT_SIZE,
          presets: FONT_SIZE_PRESETS,
          onChange: setFontSize,
        };
      case "highlighter":
        return {
          label: "Độ rộng",
          value: highlighterWidth,
          min: MIN_HIGHLIGHTER_WIDTH,
          max: MAX_HIGHLIGHTER_WIDTH,
          presets: HIGHLIGHTER_WIDTH_PRESETS,
          onChange: setHighlighterWidth,
        };
      case "callout":
        return {
          label: "Cỡ số",
          value: calloutSize,
          min: MIN_CALLOUT_SIZE,
          max: MAX_CALLOUT_SIZE,
          presets: CALLOUT_SIZE_PRESETS,
          onChange: setCalloutSize,
        };
      case "blur":
        return {
          label: "Độ mờ",
          value: blurBlockSize,
          min: MIN_BLUR_BLOCK_SIZE,
          max: MAX_BLUR_BLOCK_SIZE,
          presets: [8, 12, 20],
          onChange: setBlurBlockSize,
        };
      default:
        return {
          label: "Độ dày",
          value: strokeWidth,
          min: MIN_STROKE_WIDTH,
          max: MAX_STROKE_WIDTH,
          presets: STROKE_WIDTH_PRESETS,
          onChange: setStrokeWidth,
        };
    }
  })();

  return (
    <Dialog open={open} onOpenChange={(next) => (!next ? onClose() : undefined)}>
      <DialogContent
        data-theme="dark"
        showCloseButton={false}
        className="inset-0 top-0 left-0 flex h-screen max-h-screen w-screen max-w-screen translate-x-0 translate-y-0 flex-col gap-0 overflow-hidden rounded-none border-0 bg-canvas/95 p-0 text-foreground ring-0 sm:max-w-screen"
      >
        <AnnotationTopBar
          fileNameDraft={fileNameDraft}
          resolvedFileName={resolvedFileName}
          imageSize={imageSize}
          appliedCrop={appliedCrop}
          zoom={zoom}
          pan={pan}
          ocrLoading={ocr.ocrLoading}
          exporting={exportActions.exporting}
          canAttachToChat={canAttachToChat}
          onFileNameDraftChange={setFileNameDraft}
          onClearCrop={() => setAppliedCrop(null)}
          onZoomChange={applyButtonZoom}
          onResetView={resetView}
          onRunOcr={() => void ocr.handleRunOcr()}
          onCopyPng={() => void exportActions.handleCopyPng()}
          onDownloadPng={() => void exportActions.handleDownloadPng()}
          onConfirm={() => void exportActions.handleConfirm()}
          onClose={onClose}
        />

        <div
          ref={viewportRef}
          onWheel={pointer.handleWheel}
          onPointerDown={pointer.handleViewportPointerDown}
          onPointerMove={pointer.handleViewportPointerMove}
          onPointerUp={pointer.handleViewportPointerUp}
          onPointerCancel={pointer.handleViewportPointerUp}
          className={cn(
            "relative flex flex-1 items-center justify-center overflow-hidden px-6 pt-16 pb-24 select-none",
            spacePressed ? (isPanning ? "cursor-grabbing" : "cursor-grab") : "",
          )}
        >
          <div
            style={{ transform: `translate3d(${pan.x}px, ${pan.y}px, 0) scale(${zoom})` }}
            className={cn(
              "relative inline-block max-h-full max-w-full origin-center",
              !isPanning && "transition-transform duration-75",
            )}
          >
            <canvas
              ref={canvasRef}
              onPointerDown={pointer.handlePointerDown}
              onPointerMove={pointer.handlePointerMove}
              onPointerUp={pointer.finishPointerDrag}
              onPointerCancel={pointer.finishPointerDrag}
              onDoubleClick={(e) =>
                pointer.handleCanvasDoubleClick(
                  e as unknown as ReactPointerEvent<HTMLCanvasElement>,
                )
              }
              className={cn(
                "block max-h-[calc(100vh-10rem)] max-w-[calc(100vw-3rem)] touch-none rounded shadow-2xl",
                spacePressed || tool === "select"
                  ? isPanning
                    ? "cursor-grabbing"
                    : "cursor-grab"
                  : tool === "text"
                    ? "cursor-text"
                    : "cursor-crosshair",
              )}
            />
            {ocr.ocrLines.length > 0 && imageSize ? (
              <AnnotationOcrCanvasLayer
                ocrLines={ocr.ocrLines}
                imageSize={imageSize}
                canvasRef={canvasRef}
                spacePressed={spacePressed}
              />
            ) : null}
          </div>

          <AnnotationCropBar
            tool={tool}
            cropDraft={cropDraft}
            appliedCrop={appliedCrop}
            onApplyCrop={(crop) => {
              setAppliedCrop(crop);
              setCropDraft(null);
              setTool("select");
            }}
            onCancelDraft={() => setCropDraft(null)}
            onClearCrop={() => setAppliedCrop(null)}
          />

          {textDraft && inlineTextMetrics ? (
            <AnnotationInlineTextEditor
              textDraft={textDraft}
              metrics={inlineTextMetrics}
              inkColor={inkColor}
              imageSize={imageSize}
              canvasRef={canvasRef}
              textInputRef={textInputRef}
              onUpdateDraft={setTextDraft}
              onCommit={commitTextDraft}
              onCancel={() => {
                setTextDraft(null);
                setHiddenOpIndex(null);
              }}
            />
          ) : null}
        </div>

        <AnnotationOcrPanels
          ocrLoading={ocr.ocrLoading}
          ocrProgress={ocr.ocrProgress}
          ocrText={ocr.ocrText}
          ocrLines={ocr.ocrLines}
          ocrEngine={ocr.ocrEngine}
          onCancelOcr={ocr.handleCancelOcr}
          onCopyOcrText={() => void ocr.handleCopyOcrText()}
          onInsertOcrText={onInsertOcrText}
          onCloseOcrResult={ocr.clearOcrResult}
        />

        <AnnotationToolDock
          tool={tool}
          inkColor={inkColor}
          activeSizeControl={activeSizeControl}
          selectedOpIndex={selectedOpIndex}
          history={history}
          onToolChange={setTool}
          onInkColorChange={setInkColor}
          onDeleteSelected={() => {
            if (selectedOpIndex === null) return;
            setHistory((prev) => removeOpAt(prev, selectedOpIndex));
            setSelectedOpIndex(null);
          }}
          onUndo={() => {
            setSelectedOpIndex(null);
            setHistory((prev) => undoOp(prev));
          }}
          onRedo={() => {
            setSelectedOpIndex(null);
            setHistory((prev) => redoOp(prev));
          }}
          onReset={() => {
            setSelectedOpIndex(null);
            setHistory((prev) => resetHistory(prev));
          }}
        />
      </DialogContent>
    </Dialog>
  );
}
