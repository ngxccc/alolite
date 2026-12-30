import { clampZoom } from "@/shared/lib/zoom";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { type OcrLineDto, type OcrProgressDto, getIpcClient } from "@/shared/api/ipc";
import { Dialog, DialogContent } from "@/shared/ui/dialog";
import {
  DEFAULT_BLUR_BLOCK_SIZE,
  DEFAULT_CALLOUT_SIZE,
  DEFAULT_HIGHLIGHTER_WIDTH,
  DEFAULT_INK_COLOR,
} from "@/features/chat/constants/annotation-palette";
import {
  appendPenPoint,
  clientToCanvasPoint,
  commitOp,
  createHistory,
  getOpBounds,
  hitTestOps,
  moveOp,
  nextCalloutNumber,
  normalizeRect,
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
import { type PendingAttachment } from "@/stores";
import { AnnotationEditorDock } from "./annotation-editor-dock";
import { useAnnotationActions } from "./use-annotation-actions";
import { useAnnotationShortcuts } from "./use-annotation-shortcuts";
import { useAnnotationViewport } from "./use-annotation-viewport";
import {
  AnnotationCropBar,
  AnnotationInlineTextEditor,
  computeInlineTextMetrics,
  type ActiveTextDraft,
} from "./annotation-editor-inline-text";
import { AnnotationOcrCanvasLayer, AnnotationOcrPanels } from "./annotation-editor-ocr-overlays";
import { AnnotationEditorTopbar } from "./annotation-editor-topbar";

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

  const dragStartRef = useRef<Point | null>(null);
  const activeDraftOpRef = useRef<AnnotationOp | null>(null);
  const rafIdRef = useRef<number | null>(null);
  const panDragRef = useRef<{
    clientX: number;
    clientY: number;
    startPan: Point;
  } | null>(null);
  const moveOpDragRef = useRef<{
    index: number;
    startPoint: Point;
    originalOp: AnnotationOp;
  } | null>(null);
  const textDragRef = useRef<{
    clientX: number;
    clientY: number;
    startPos: Point;
  } | null>(null);
  const textInputRef = useRef<HTMLTextAreaElement | null>(null);
  const textDraftRef = useRef<ActiveTextDraft | null>(null);
  const ocrRequestIdRef = useRef(0);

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
  const [exporting, setExporting] = useState<boolean>(false);
  const [ocrLoading, setOcrLoading] = useState<boolean>(false);
  const [ocrProgress, setOcrProgress] = useState<OcrProgressDto | null>(null);
  const [ocrText, setOcrText] = useState<string | null>(null);
  const [ocrLines, setOcrLines] = useState<OcrLineDto[]>([]);
  const [ocrEngine, setOcrEngine] = useState<string>("");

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

  // Load source image and reset state when opened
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
        setOcrText(null);
        setOcrLines([]);
        setOcrEngine("");
        setOcrProgress(null);
      },
      { once: true },
    );
    img.src = attachment.previewUrl;
    return () => {
      cancelled = true;
      ocrRequestIdRef.current += 1;
      void getIpcClient().cancelOcrExtraction();
      setOcrLoading(false);
      setOcrProgress(null);
      if (cacheCanvasRef.current) {
        cacheCanvasRef.current.width = 0;
        cacheCanvasRef.current.height = 0;
      }
    };
  }, [open, attachment.previewUrl, attachment.fileName, setTextDraft]);

  useEffect(() => {
    if (!open || !ocrLoading) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void getIpcClient()
      .listenOcrProgress((progress) => {
        if (active) setOcrProgress(progress);
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [open, ocrLoading]);

  // Layer 1: Rebuild offscreen cache ONLY when committed ops, hiddenOpIndex, or image changes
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

  // Layer 2: Composite cache + active draft / live text / selection / crop via rAF
  const flushComposite = useCallback(() => {
    rafIdRef.current = null;
    const display = canvasRef.current;
    const cache = cacheCanvasRef.current;
    if (!display || !cache || cache.width === 0) return;

    const liveDraft: AnnotationOp | null = activeDraftOpRef.current ?? draftOp;

    const selectedOp =
      selectedOpIndex !== null && hiddenOpIndex === null
        ? (history.past[selectedOpIndex] ?? null)
        : null;
    const selectionBounds = selectedOp ? getOpBounds(selectedOp) : null;
    const cropOverlay = cropDraft ?? appliedCrop;

    renderCompositeFrame(display, cache, {
      draftOp: liveDraft,
      selectionBounds,
      cropOverlay,
    });
  }, [
    appliedCrop,
    cropDraft,
    draftOp,
    fontSize,
    hiddenOpIndex,
    history.past,
    inkColor,
    selectedOpIndex,
    textDraft,
  ]);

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
        const nextOp: AnnotationOp = {
          kind: "text",
          position: current.position,
          text: cleaned,
          color: inkColor,
          fontSize,
        };
        setHistory((prev) => updateOpAt(prev, current.editingIndex!, nextOp));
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

  const resolveOpsWithActiveTextDraft = useCallback((): readonly AnnotationOp[] => {
    const current = textDraftRef.current;
    if (!current || current.value.trim().length === 0) {
      return history.past;
    }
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

  const resetView = useCallback(() => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
  }, []);

  const applyButtonZoom = useCallback((nextZoom: number) => {
    const clamped = clampZoom(nextZoom);
    setZoom(clamped);
    if (clamped <= 1) {
      setPan({ x: 0, y: 0 });
    }
  }, []);

  const hasTextDraft = useCallback(() => textDraftRef.current !== null, []);
  const clearTextDraft = useCallback(() => {
    setTextDraft(null);
    setHiddenOpIndex(null);
  }, [setTextDraft]);

  useAnnotationShortcuts({
    open,
    appliedCrop,
    cropDraft,
    selectedOpIndex,
    tool,
    zoom,
    hasTextDraft,
    clearTextDraft,
    setSpacePressed,
    setCropDraft,
    setAppliedCrop,
    setSelectedOpIndex,
    setHistory,
    setTool,
    applyButtonZoom,
    resetView,
  });

  const getPointFromPointer = (e: ReactPointerEvent<HTMLCanvasElement>): Point | null => {
    const canvas = canvasRef.current;
    if (!canvas || !imageSize) return null;
    const rect = canvas.getBoundingClientRect();
    return clientToCanvasPoint(e.clientX, e.clientY, rect, imageSize.width, imageSize.height);
  };

  const {
    handleWheel,
    handleViewportPointerDown,
    handleViewportPointerMove,
    handleViewportPointerUp,
  } = useAnnotationViewport({
    imageSize,
    viewportRef,
    panDragRef,
    zoom,
    pan,
    spacePressed,
    setZoom,
    setPan,
    setIsPanning,
  });

  const handleCanvasDoubleClick = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas || !imageSize) return;
    const rect = canvas.getBoundingClientRect();
    const pt = clientToCanvasPoint(e.clientX, e.clientY, rect, imageSize.width, imageSize.height);
    const hitIdx = hitTestOps(history.past, pt);
    if (hitIdx === null) return;
    const hitOp = history.past[hitIdx];
    if (hitOp?.kind === "text") {
      setInkColor(hitOp.color);
      setFontSize(hitOp.fontSize);
      setHiddenOpIndex(hitIdx);
      setSelectedOpIndex(null);
      setTextDraft({
        position: hitOp.position,
        value: hitOp.text,
        editingIndex: hitIdx,
      });
    }
  };

  const handlePointerDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (spacePressed || e.button === 1) return;
    if (e.button !== 0) return;

    const pt = getPointFromPointer(e);
    if (!pt || !imageSize) return;

    if (textDraftRef.current) {
      commitTextDraft();
    }

    if (tool === "select") {
      const hitIdx = hitTestOps(history.past, pt);
      setSelectedOpIndex(hitIdx);
      if (hitIdx !== null) {
        const op = history.past[hitIdx]!;
        e.currentTarget.setPointerCapture(e.pointerId);
        moveOpDragRef.current = {
          index: hitIdx,
          startPoint: pt,
          originalOp: op,
        };
        setHiddenOpIndex(hitIdx);
        activeDraftOpRef.current = op;
        scheduleComposite();
      } else {
        e.currentTarget.setPointerCapture(e.pointerId);
        setIsPanning(true);
        panDragRef.current = {
          clientX: e.clientX,
          clientY: e.clientY,
          startPan: pan,
        };
      }
      return;
    }

    setSelectedOpIndex(null);

    if (tool === "text") {
      const hitIdx = hitTestOps(history.past, pt);
      const hitOp = hitIdx !== null ? history.past[hitIdx] : null;
      if (hitOp?.kind === "text" && hitIdx !== null) {
        setInkColor(hitOp.color);
        setFontSize(hitOp.fontSize);
        setHiddenOpIndex(hitIdx);
        setTextDraft({ position: hitOp.position, value: hitOp.text, editingIndex: hitIdx });
      } else {
        setTextDraft({ position: pt, value: "", editingIndex: null });
      }
      return;
    }

    if (tool === "callout") {
      setHistory((prev) =>
        commitOp(prev, {
          kind: "callout",
          position: pt,
          number: nextCalloutNumber(prev.past),
          color: inkColor,
          size: calloutSize,
        }),
      );
      return;
    }

    e.currentTarget.setPointerCapture(e.pointerId);
    dragStartRef.current = pt;

    let initial: AnnotationOp | null = null;
    if (tool === "pen") {
      initial = { kind: "pen", points: [pt], color: inkColor, strokeWidth };
    } else if (tool === "highlighter") {
      initial = {
        kind: "highlighter",
        points: [pt],
        color: inkColor,
        strokeWidth: highlighterWidth,
      };
    } else if (tool === "rect") {
      initial = {
        kind: "rect",
        rect: normalizeRect(pt, pt, imageSize),
        color: inkColor,
        strokeWidth,
      };
    } else if (tool === "ellipse") {
      initial = {
        kind: "ellipse",
        rect: normalizeRect(pt, pt, imageSize),
        color: inkColor,
        strokeWidth,
      };
    } else if (tool === "arrow") {
      initial = { kind: "arrow", from: pt, to: pt, color: inkColor, strokeWidth };
    } else if (tool === "blur") {
      initial = {
        kind: "blur",
        rect: normalizeRect(pt, pt, imageSize),
        blockSize: blurBlockSize,
      };
    } else {
      setCropDraft(normalizeRect(pt, pt, imageSize));
      return;
    }

    activeDraftOpRef.current = initial;
    setDraftOp(initial);
    scheduleComposite();
  };

  const handlePointerMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (!imageSize) return;
    const pt = getPointFromPointer(e);
    if (!pt) return;

    if (moveOpDragRef.current) {
      const { startPoint, originalOp } = moveOpDragRef.current;
      const moved = moveOp(originalOp, pt.x - startPoint.x, pt.y - startPoint.y);
      activeDraftOpRef.current = moved;
      scheduleComposite();
      return;
    }

    const start = dragStartRef.current;
    if (!start) return;

    if (tool === "crop") {
      setCropDraft(normalizeRect(start, pt, imageSize));
      return;
    }

    const cur = activeDraftOpRef.current;
    let next: AnnotationOp | null = null;
    if (tool === "pen" && cur?.kind === "pen") {
      next = { ...cur, points: appendPenPoint(cur.points, pt) };
    } else if (tool === "highlighter" && cur?.kind === "highlighter") {
      next = { ...cur, points: appendPenPoint(cur.points, pt) };
    } else if (tool === "rect") {
      next = {
        kind: "rect",
        rect: normalizeRect(start, pt, imageSize),
        color: inkColor,
        strokeWidth,
      };
    } else if (tool === "ellipse") {
      next = {
        kind: "ellipse",
        rect: normalizeRect(start, pt, imageSize),
        color: inkColor,
        strokeWidth,
      };
    } else if (tool === "arrow") {
      next = { kind: "arrow", from: start, to: pt, color: inkColor, strokeWidth };
    } else if (tool === "blur") {
      next = {
        kind: "blur",
        rect: normalizeRect(start, pt, imageSize),
        blockSize: blurBlockSize,
      };
    }

    if (next) {
      activeDraftOpRef.current = next;
      scheduleComposite();
    }
  };

  const finishPointerDrag = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (moveOpDragRef.current) {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      const { index } = moveOpDragRef.current;
      const movedOp = activeDraftOpRef.current;
      moveOpDragRef.current = null;
      activeDraftOpRef.current = null;
      setHiddenOpIndex(null);
      if (movedOp) {
        setHistory((prev) => updateOpAt(prev, index, movedOp));
        setSelectedOpIndex(index);
      }
      return;
    }

    if (panDragRef.current) {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      panDragRef.current = null;
      setIsPanning(false);
      return;
    }

    if (!dragStartRef.current) return;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    dragStartRef.current = null;

    if (tool === "crop") {
      return;
    }

    const finalDraft = activeDraftOpRef.current;
    activeDraftOpRef.current = null;
    setDraftOp(null);
    if (finalDraft) {
      setHistory((prev) => commitOp(prev, finalDraft));
    }
  };

  const resolvedFileName = sanitizeFileName(fileNameDraft, attachment.fileName || "screenshot.png");

  const {
    handleCancelOcr,
    handleRunOcr,
    handleCopyOcrText,
    handleCopyPng,
    handleDownloadPng,
    handleConfirm,
  } = useAnnotationActions({
    attachment,
    resolvedFileName,
    appliedCrop,
    imageRef,
    ocrRequestIdRef,
    ocrLoading,
    ocrText,
    resolveOpsWithActiveTextDraft,
    setExporting,
    setOcrLoading,
    setOcrProgress,
    setOcrText,
    setOcrLines,
    setOcrEngine,
    onClose,
    onConfirm,
  });

  const inlineTextMetrics = computeInlineTextMetrics(
    textDraft,
    imageSize,
    canvasRef.current,
    viewportRef.current,
    cacheCanvasRef.current,
    fontSize,
  );

  return (
    <Dialog open={open} onOpenChange={(next) => (!next ? onClose() : undefined)}>
      <DialogContent
        data-theme="dark"
        showCloseButton={false}
        className="inset-0 top-0 left-0 flex h-screen max-h-screen w-screen max-w-screen translate-x-0 translate-y-0 flex-col gap-0 overflow-hidden rounded-none border-0 bg-canvas/95 p-0 text-foreground ring-0 sm:max-w-screen"
      >
        <AnnotationEditorTopbar
          fileNameDraft={fileNameDraft}
          resolvedFileName={resolvedFileName}
          onFileNameDraftChange={setFileNameDraft}
          imageSize={imageSize}
          appliedCrop={appliedCrop}
          onClearCrop={() => setAppliedCrop(null)}
          zoom={zoom}
          pan={pan}
          onZoomChange={applyButtonZoom}
          onResetView={resetView}
          ocrLoading={ocrLoading}
          exporting={exporting}
          canAttachToChat={canAttachToChat}
          onRunOcr={() => void handleRunOcr()}
          onCopyPng={() => void handleCopyPng()}
          onDownloadPng={() => void handleDownloadPng()}
          onConfirm={() => void handleConfirm()}
          onClose={onClose}
        />

        {/* Full-screen zoomable & pannable canvas viewport */}
        <div
          ref={viewportRef}
          onWheel={handleWheel}
          onPointerDown={handleViewportPointerDown}
          onPointerMove={handleViewportPointerMove}
          onPointerUp={handleViewportPointerUp}
          onPointerCancel={handleViewportPointerUp}
          className={cn(
            "relative flex flex-1 items-center justify-center overflow-hidden px-6 pt-16 pb-24 select-none",
            spacePressed ? (isPanning ? "cursor-grabbing" : "cursor-grab") : "",
          )}
        >
          <div
            style={{
              transform: `translate3d(${pan.x}px, ${pan.y}px, 0) scale(${zoom})`,
            }}
            className={cn(
              "relative inline-block max-h-full max-w-full origin-center",
              !isPanning && "transition-transform duration-75",
            )}
          >
            <canvas
              ref={canvasRef}
              onPointerDown={handlePointerDown}
              onPointerMove={handlePointerMove}
              onPointerUp={finishPointerDrag}
              onPointerCancel={finishPointerDrag}
              onDoubleClick={(e) =>
                handleCanvasDoubleClick(e as unknown as ReactPointerEvent<HTMLCanvasElement>)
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
            <AnnotationOcrCanvasLayer
              ocrLines={ocrLines}
              imageSize={imageSize}
              canvasRef={canvasRef}
              spacePressed={spacePressed}
            />
          </div>

          <AnnotationCropBar
            visible={tool === "crop"}
            cropDraft={cropDraft}
            appliedCrop={appliedCrop}
            onApplyCrop={(crop) => {
              setAppliedCrop(crop);
              setCropDraft(null);
              setTool("select");
            }}
            onCancelDraft={() => setCropDraft(null)}
            onClearAppliedCrop={() => setAppliedCrop(null)}
          />

          {textDraft && inlineTextMetrics ? (
            <AnnotationInlineTextEditor
              textDraft={textDraft}
              metrics={inlineTextMetrics}
              inkColor={inkColor}
              imageSize={imageSize}
              canvasRef={canvasRef}
              textInputRef={textInputRef}
              textDragRef={textDragRef}
              setTextDraft={setTextDraft}
              onCommit={commitTextDraft}
              onCancel={() => {
                setTextDraft(null);
                setHiddenOpIndex(null);
              }}
            />
          ) : null}
        </div>

        <AnnotationOcrPanels
          ocrLoading={ocrLoading}
          ocrProgress={ocrProgress}
          ocrText={ocrText}
          ocrLinesCount={ocrLines.length}
          ocrEngine={ocrEngine}
          onCancelOcr={handleCancelOcr}
          onCopyOcrText={() => void handleCopyOcrText()}
          onInsertOcrText={onInsertOcrText}
          onClearOcr={() => {
            setOcrText(null);
            setOcrLines([]);
          }}
        />

        <AnnotationEditorDock
          tool={tool}
          onSelectTool={setTool}
          inkColor={inkColor}
          onSelectInkColor={setInkColor}
          strokeWidth={strokeWidth}
          onStrokeWidthChange={setStrokeWidth}
          highlighterWidth={highlighterWidth}
          onHighlighterWidthChange={setHighlighterWidth}
          fontSize={fontSize}
          onFontSizeChange={setFontSize}
          calloutSize={calloutSize}
          onCalloutSizeChange={setCalloutSize}
          blurBlockSize={blurBlockSize}
          onBlurBlockSizeChange={setBlurBlockSize}
          selectedOpIndex={selectedOpIndex}
          history={history}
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
