import { clampZoom } from "@/shared/lib/zoom";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
  type WheelEvent as ReactWheelEvent,
} from "react";
import {
  formatIpcError,
  type OcrLineDto,
  type OcrProgressDto,
  getIpcClient,
} from "@/shared/api/ipc";
import { Dialog, DialogContent } from "@/shared/ui/dialog";
import {
  DEFAULT_BLUR_BLOCK_SIZE,
  DEFAULT_CALLOUT_SIZE,
  DEFAULT_HIGHLIGHTER_WIDTH,
  DEFAULT_INK_COLOR,
  ZOOM_STEP,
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
  uint8ArrayToBase64,
  undoOp,
  updateOpAt,
  zoomAtPoint,
  type AnnotationHistory,
  type AnnotationOp,
  type AnnotationTool,
  type NormalizedRect,
  type Point,
} from "@/features/chat/utils/annotation-model";
import {
  exportAnnotatedPng,
  exportAnnotatedPngBlob,
  renderAnnotatedCanvas,
  renderCompositeFrame,
} from "@/features/chat/utils/annotation-renderer";
import { cn } from "cn";
import { useUIStore, type PendingAttachment } from "@/stores";
import { AnnotationEditorDock } from "./annotation-editor-dock";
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

  // Global keyboard shortcuts inside modal
  useEffect(() => {
    if (!open) return;

    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput = target?.tagName === "INPUT" || target?.tagName === "TEXTAREA";

      if (e.code === "Space" && !inInput) {
        e.preventDefault();
        setSpacePressed(true);
        return;
      }

      if (e.key === "Escape") {
        if (textDraftRef.current) {
          e.preventDefault();
          e.stopPropagation();
          setTextDraft(null);
          setHiddenOpIndex(null);
          return;
        }
        if (cropDraft) {
          e.preventDefault();
          e.stopPropagation();
          setCropDraft(null);
          return;
        }
        if (selectedOpIndex !== null) {
          e.preventDefault();
          e.stopPropagation();
          setSelectedOpIndex(null);
          return;
        }
        return;
      }

      if (inInput) return;

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
        e.preventDefault();
        setSelectedOpIndex(null);
        if (e.shiftKey) {
          setHistory((prev) => redoOp(prev));
        } else {
          setHistory((prev) => undoOp(prev));
        }
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
        e.preventDefault();
        setSelectedOpIndex(null);
        setHistory((prev) => redoOp(prev));
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
        e.preventDefault();
        if (appliedCrop || cropDraft) {
          setAppliedCrop(null);
          setCropDraft(null);
          useUIStore.getState().showToast("Đã khôi phục toàn bộ ảnh gốc.", "info");
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        applyButtonZoom(zoom + ZOOM_STEP);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === "-") {
        e.preventDefault();
        applyButtonZoom(zoom - ZOOM_STEP);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === "0") {
        e.preventDefault();
        resetView();
        return;
      }

      if ((e.key === "Delete" || e.key === "Backspace") && selectedOpIndex !== null) {
        e.preventDefault();
        setHistory((prev) => removeOpAt(prev, selectedOpIndex));
        setSelectedOpIndex(null);
        return;
      }

      if (e.key === "Enter" && cropDraft && tool === "crop") {
        e.preventDefault();
        if (cropDraft.width >= 8 && cropDraft.height >= 8) {
          setAppliedCrop(cropDraft);
        }
        setCropDraft(null);
        setTool("select");
        return;
      }

      if (!e.ctrlKey && !e.metaKey && !e.altKey) {
        const keyMap: Record<string, AnnotationTool> = {
          v: "select",
          p: "pen",
          h: "highlighter",
          r: "rect",
          o: "ellipse",
          a: "arrow",
          b: "blur",
          t: "text",
          n: "callout",
          c: "crop",
        };
        const matched = keyMap[e.key.toLowerCase()];
        if (matched) {
          e.preventDefault();
          setTool(matched);
        }
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (e.code === "Space") {
        setSpacePressed(false);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [
    open,
    appliedCrop,
    cropDraft,
    selectedOpIndex,
    tool,
    zoom,
    applyButtonZoom,
    resetView,
    setTextDraft,
  ]);

  const getPointFromPointer = (e: ReactPointerEvent<HTMLCanvasElement>): Point | null => {
    const canvas = canvasRef.current;
    if (!canvas || !imageSize) return null;
    const rect = canvas.getBoundingClientRect();
    return clientToCanvasPoint(e.clientX, e.clientY, rect, imageSize.width, imageSize.height);
  };

  const handleWheel = (e: ReactWheelEvent<HTMLDivElement>) => {
    if (!imageSize || !viewportRef.current) return;
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const vpRect = viewportRef.current.getBoundingClientRect();
      const factor = e.deltaY < 0 ? 1.15 : 0.87;
      const next = zoomAtPoint({
        zoom,
        pan,
        nextZoom: zoom * factor,
        cursorX: e.clientX,
        cursorY: e.clientY,
        viewportCenterX: vpRect.left + vpRect.width / 2,
        viewportCenterY: vpRect.top + vpRect.height / 2,
      });
      setZoom(next.zoom);
      setPan(next.pan);
    }
  };

  const handleViewportPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button === 1 || (e.button === 0 && spacePressed)) {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      setIsPanning(true);
      panDragRef.current = {
        clientX: e.clientX,
        clientY: e.clientY,
        startPan: pan,
      };
    }
  };

  const handleViewportPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!panDragRef.current) return;
    const dx = e.clientX - panDragRef.current.clientX;
    const dy = e.clientY - panDragRef.current.clientY;
    setPan({
      x: panDragRef.current.startPan.x + dx,
      y: panDragRef.current.startPan.y + dy,
    });
  };

  const handleViewportPointerUp = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!panDragRef.current) return;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    panDragRef.current = null;
    setIsPanning(false);
  };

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

  const handleCancelOcr = () => {
    if (!ocrLoading) return;
    ocrRequestIdRef.current += 1;
    setOcrLoading(false);
    setOcrProgress(null);
    void getIpcClient().cancelOcrExtraction();
    useUIStore.getState().showToast("Đã hủy nhận diện văn bản.", "info");
  };

  const handleRunOcr = async () => {
    const img = imageRef.current;
    if (!img || ocrLoading) return;
    const reqId = ocrRequestIdRef.current + 1;
    ocrRequestIdRef.current = reqId;
    setOcrLoading(true);
    setOcrProgress(null);
    try {
      const opsToExport = resolveOpsWithActiveTextDraft();
      const { bytes } = await exportAnnotatedPngBlob(img, opsToExport, appliedCrop);
      const result = await getIpcClient().extractTextFromImage(uint8ArrayToBase64(bytes));
      if (ocrRequestIdRef.current !== reqId) return;
      const extracted = result.text.trim();
      if (!extracted) {
        setOcrText(null);
        setOcrLines([]);
        useUIStore.getState().showToast("Không tìm thấy văn bản trong ảnh.", "info");
        return;
      }
      const offsetX = appliedCrop?.x ?? 0;
      const offsetY = appliedCrop?.y ?? 0;
      setOcrText(extracted);
      setOcrLines(
        result.lines.map((line) => ({
          ...line,
          x: line.x + offsetX,
          y: line.y + offsetY,
        })),
      );
      setOcrEngine(result.engine);
    } catch (err) {
      if (ocrRequestIdRef.current !== reqId) return;
      useUIStore.getState().showToast(formatIpcError(err), "error");
    } finally {
      if (ocrRequestIdRef.current === reqId) {
        setOcrLoading(false);
        setOcrProgress(null);
      }
    }
  };

  const handleCopyOcrText = async () => {
    if (!ocrText) return;
    try {
      await navigator.clipboard.writeText(ocrText);
      useUIStore.getState().showToast("Đã sao chép văn bản.", "info");
    } catch {
      useUIStore.getState().showToast("Không thể sao chép văn bản vào bộ nhớ tạm.", "error");
    }
  };

  const handleCopyPng = async () => {
    const img = imageRef.current;
    if (!img) return;
    setExporting(true);
    try {
      const opsToExport = resolveOpsWithActiveTextDraft();
      const { blob } = await exportAnnotatedPngBlob(img, opsToExport, appliedCrop);
      if (typeof ClipboardItem !== "undefined") {
        await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
        useUIStore.getState().showToast("Đã sao chép ảnh vào bộ nhớ tạm.", "success");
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
      const { previewUrl } = await exportAnnotatedPng(img, opsToExport, appliedCrop);
      const link = document.createElement("a");
      link.href = previewUrl;
      link.download = resolvedFileName;
      link.click();
      window.setTimeout(() => URL.revokeObjectURL(previewUrl), 2000);
      useUIStore.getState().showToast(`Đã tải xuống ${resolvedFileName}.`, "success");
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
    const fileNameChanged = resolvedFileName !== attachment.fileName;
    if (opsToExport.length === 0 && !appliedCrop && !fileNameChanged) {
      onClose();
      return;
    }
    if (opsToExport.length === 0 && !appliedCrop && fileNameChanged) {
      onConfirm({
        ...attachment,
        fileName: resolvedFileName,
      });
      return;
    }
    setExporting(true);
    try {
      const { bytes, previewUrl } = await exportAnnotatedPng(img, opsToExport, appliedCrop);
      onConfirm({
        fileName: resolvedFileName,
        bytes,
        previewUrl,
      });
    } catch {
      useUIStore.getState().showToast("Không thể lưu ảnh đã chỉnh sửa.", "error");
    } finally {
      setExporting(false);
    }
  };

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
