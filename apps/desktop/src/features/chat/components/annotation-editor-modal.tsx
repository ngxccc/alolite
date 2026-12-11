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
  Check,
  Circle,
  Copy,
  CornerDownLeft,
  Crop,
  Download,
  Grid2x2,
  GripHorizontal,
  Hash,
  Highlighter,
  Loader2,
  MousePointer2,
  MoveUpRight,
  Pencil,
  Redo2,
  RotateCcw,
  ScanText,
  Square,
  Trash2,
  Type,
  Undo2,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import {
  formatIpcError,
  type OcrLineDto,
  type OcrProgressDto,
  getIpcClient,
} from "@/shared/api/ipc";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogTitle } from "@/shared/ui/dialog";
import { Input } from "@/shared/ui/input";
import { Separator } from "@/shared/ui/separator";
import { Slider } from "@/shared/ui/slider";
import { Textarea } from "@/shared/ui/textarea";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/shared/ui/tooltip";
import {
  ANNOTATION_INK_SWATCHES,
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
  ZOOM_STEP,
} from "@/features/chat/constants/annotation-palette";
import {
  appendPenPoint,
  canRedo,
  canUndo,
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

interface AnnotationEditorModalProps {
  open: boolean;
  attachment: PendingAttachment;
  canAttachToChat?: boolean;
  onConfirm: (next: PendingAttachment) => void;
  onInsertOcrText?: (text: string) => void;
  onClose: () => void;
}

interface ActiveTextDraft {
  position: Point;
  value: string;
  editingIndex: number | null;
}

const TOOL_ITEMS: readonly {
  id: AnnotationTool;
  label: string;
  shortcut: string;
  Icon: typeof Pencil;
}[] = [
  { id: "select", label: "Chọn / Di chuyển", shortcut: "V", Icon: MousePointer2 },
  { id: "pen", label: "Vẽ tự do", shortcut: "P", Icon: Pencil },
  { id: "highlighter", label: "Bút dạ quang", shortcut: "H", Icon: Highlighter },
  { id: "rect", label: "Khung chữ nhật", shortcut: "R", Icon: Square },
  { id: "ellipse", label: "Hình elip / tròn", shortcut: "O", Icon: Circle },
  { id: "arrow", label: "Mũi tên", shortcut: "A", Icon: MoveUpRight },
  { id: "blur", label: "Làm mờ vùng nhạy cảm", shortcut: "B", Icon: Grid2x2 },
  { id: "text", label: "Chèn chữ", shortcut: "T", Icon: Type },
  { id: "callout", label: "Đánh số thứ tự", shortcut: "N", Icon: Hash },
  { id: "crop", label: "Cắt ảnh", shortcut: "C", Icon: Crop },
];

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

  // Screen-space anchor and exact metrics for inline text editing directly on the canvas
  const inlineTextMetrics = (() => {
    if (!textDraft || !imageSize || !canvasRef.current || !viewportRef.current) {
      return undefined;
    }
    const cRect = canvasRef.current.getBoundingClientRect();
    const vRect = viewportRef.current.getBoundingClientRect();
    if (cRect.width <= 0 || cRect.height <= 0) return undefined;
    const scaleX = cRect.width / imageSize.width;
    const scaleY = cRect.height / imageSize.height;
    const scaledFontSize = Math.max(1, fontSize * scaleY);
    const lineHeightPx = scaledFontSize * 1.25;
    const displayText = textDraft.value.length > 0 ? textDraft.value : "Nhập chữ…";
    const lines = displayText.split("\n");

    let maxLineWidth = Math.max(72, scaledFontSize * 2.5);
    const measureCtx = cacheCanvasRef.current?.getContext("2d");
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
  })();

  const activeSizeControl = (() => {
    switch (tool) {
      case "text":
        return {
          label: "Cỡ chữ",
          value: fontSize,
          min: MIN_FONT_SIZE,
          max: MAX_FONT_SIZE,
          presets: FONT_SIZE_PRESETS as readonly number[],
          onChange: setFontSize,
        };
      case "highlighter":
        return {
          label: "Độ rộng",
          value: highlighterWidth,
          min: MIN_HIGHLIGHTER_WIDTH,
          max: MAX_HIGHLIGHTER_WIDTH,
          presets: HIGHLIGHTER_WIDTH_PRESETS as readonly number[],
          onChange: setHighlighterWidth,
        };
      case "callout":
        return {
          label: "Cỡ số",
          value: calloutSize,
          min: MIN_CALLOUT_SIZE,
          max: MAX_CALLOUT_SIZE,
          presets: CALLOUT_SIZE_PRESETS as readonly number[],
          onChange: setCalloutSize,
        };
      case "blur":
        return {
          label: "Độ mờ",
          value: blurBlockSize,
          min: MIN_BLUR_BLOCK_SIZE,
          max: MAX_BLUR_BLOCK_SIZE,
          presets: [8, 12, 20] as readonly number[],
          onChange: setBlurBlockSize,
        };
      default:
        return {
          label: "Độ dày",
          value: strokeWidth,
          min: MIN_STROKE_WIDTH,
          max: MAX_STROKE_WIDTH,
          presets: STROKE_WIDTH_PRESETS as readonly number[],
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
        {/* Top bar matching ImageViewerModal */}
        <div className="fixed inset-x-0 top-0 z-20 flex h-14 items-center justify-between gap-3 bg-linear-to-b from-canvas/90 via-canvas/70 to-transparent px-4">
          <div className="flex min-w-0 items-center gap-2.5">
            <DialogTitle className="sr-only">Chỉnh sửa ảnh chụp màn hình</DialogTitle>
            <Input
              value={fileNameDraft}
              onChange={(e) => setFileNameDraft(e.target.value)}
              onBlur={() => setFileNameDraft(resolvedFileName)}
              aria-label="Đổi tên tệp ảnh"
              className="h-8 w-52 border-border/60 bg-background/50 px-2.5 text-xs font-medium text-foreground backdrop-blur-sm focus-visible:ring-1"
            />
            {imageSize ? (
              <span className="hidden text-xs text-muted-foreground tabular-nums sm:inline">
                {imageSize.width} × {imageSize.height}
              </span>
            ) : null}
            {appliedCrop ? (
              <Button
                type="button"
                variant="secondary"
                size="xs"
                title="Khôi phục ảnh gốc (Ctrl+A)"
                onClick={() => setAppliedCrop(null)}
              >
                Bỏ cắt ({Math.round(appliedCrop.width)}×{Math.round(appliedCrop.height)})
              </Button>
            ) : null}
          </div>

          <div className="flex items-center gap-1">
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Thu nhỏ (Ctrl+-)"
                    className="text-muted-foreground hover:bg-accent hover:text-foreground"
                    onClick={() => applyButtonZoom(zoom - ZOOM_STEP)}
                  >
                    <ZoomOut className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Thu nhỏ (Ctrl + -)</TooltipContent>
            </Tooltip>

            <Button
              type="button"
              variant="ghost"
              size="xs"
              onClick={resetView}
              title="Đặt lại 100% (Ctrl+0)"
              className="min-w-12 px-1.5 text-xs text-muted-foreground tabular-nums"
            >
              {Math.round(zoom * 100)}%
            </Button>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Phóng to (Ctrl++)"
                    className="text-muted-foreground hover:bg-accent hover:text-foreground"
                    onClick={() => applyButtonZoom(zoom + ZOOM_STEP)}
                  >
                    <ZoomIn className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Phóng to (Ctrl + + / Ctrl + Cuộn)</TooltipContent>
            </Tooltip>

            {zoom !== 1 || pan.x !== 0 || pan.y !== 0 ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Đặt lại góc nhìn"
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={resetView}
                    >
                      <RotateCcw className="size-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Đặt lại góc nhìn (Ctrl + 0)</TooltipContent>
              </Tooltip>
            ) : null}

            <Separator orientation="vertical" className="mx-1 h-5" />

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    aria-label="Quét chữ (OCR)"
                    disabled={ocrLoading || exporting}
                    onClick={() => void handleRunOcr()}
                  >
                    {ocrLoading ? (
                      <Loader2 className="mr-1.5 size-3.5 animate-spin" aria-hidden="true" />
                    ) : (
                      <ScanText className="mr-1.5 size-3.5" aria-hidden="true" />
                    )}
                    OCR
                  </Button>
                }
              />
              <TooltipContent>Trích xuất văn bản từ ảnh</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Sao chép ảnh"
                    disabled={exporting}
                    className="text-muted-foreground hover:bg-accent hover:text-foreground"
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
                    variant={canAttachToChat ? "ghost" : "default"}
                    size={canAttachToChat ? "icon-sm" : "sm"}
                    aria-label="Lưu ảnh PNG"
                    disabled={exporting}
                    className={
                      canAttachToChat
                        ? "text-muted-foreground hover:bg-accent hover:text-foreground"
                        : undefined
                    }
                    onClick={() => void handleDownloadPng()}
                  >
                    <Download className="size-4" aria-hidden="true" />
                    {!canAttachToChat ? <span className="ml-1.5">Lưu ảnh</span> : null}
                  </Button>
                }
              />
              <TooltipContent>Lưu ảnh PNG</TooltipContent>
            </Tooltip>

            {canAttachToChat ? (
              <>
                <Button type="button" variant="ghost" size="sm" onClick={onClose}>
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
              </>
            ) : (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Đóng"
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={onClose}
                    >
                      <X className="size-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Đóng (Esc)</TooltipContent>
              </Tooltip>
            )}
          </div>
        </div>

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
            {ocrLines.length > 0 && imageSize ? (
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
            ) : null}
          </div>

          {/* Crop action bar */}
          {tool === "crop" && cropDraft && cropDraft.width >= 8 && cropDraft.height >= 8 ? (
            <div className="fixed top-16 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-lg border border-border bg-popover/95 px-3 py-1.5 shadow-xl backdrop-blur-md">
              <span className="text-xs text-muted-foreground tabular-nums">
                {Math.round(cropDraft.width)} × {Math.round(cropDraft.height)} px
              </span>
              <Button
                type="button"
                size="xs"
                variant="default"
                onClick={() => {
                  setAppliedCrop(cropDraft);
                  setCropDraft(null);
                  setTool("select");
                }}
              >
                Áp dụng cắt (Enter)
              </Button>
              <Button type="button" size="xs" variant="ghost" onClick={() => setCropDraft(null)}>
                Hủy
              </Button>
            </div>
          ) : tool === "crop" && appliedCrop ? (
            <div className="fixed top-16 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-lg border border-border bg-popover/95 px-3 py-1.5 shadow-xl backdrop-blur-md">
              <span className="text-xs text-muted-foreground tabular-nums">
                Đang cắt: {Math.round(appliedCrop.width)} × {Math.round(appliedCrop.height)} px
              </span>
              <Button
                type="button"
                size="xs"
                variant="secondary"
                onClick={() => setAppliedCrop(null)}
              >
                Bỏ cắt (Ctrl+A)
              </Button>
            </div>
          ) : null}

          {/* Inline on-canvas text editor */}
          {textDraft && inlineTextMetrics ? (
            <div
              className="absolute z-30"
              style={{ left: inlineTextMetrics.left, top: inlineTextMetrics.top }}
            >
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
                    x: Math.min(
                      Math.max(textDragRef.current.startPos.x + dx, 0),
                      imageSize.width - 10,
                    ),
                    y: Math.min(
                      Math.max(textDragRef.current.startPos.y + dy, 0),
                      imageSize.height - 10,
                    ),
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
                onChange={(e) =>
                  setTextDraft((prev) => (prev ? { ...prev, value: e.target.value } : null))
                }
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    e.stopPropagation();
                    commitTextDraft();
                  } else if (e.key === "Escape") {
                    e.preventDefault();
                    e.stopPropagation();
                    setTextDraft(null);
                    setHiddenOpIndex(null);
                  }
                }}
                style={{
                  width: inlineTextMetrics.width,
                  height: inlineTextMetrics.height,
                  fontSize: inlineTextMetrics.fontSize,
                  lineHeight: inlineTextMetrics.lineHeight,
                  color: inkColor,
                  fontFamily: "Inter, system-ui, sans-serif",
                  fontWeight: 600,
                  textShadow: "0 1px 2px rgba(0, 0, 0, 0.65), 0 0 2px rgba(0, 0, 0, 0.55)",
                }}
                className="min-h-0 resize-none overflow-hidden rounded border border-dashed border-primary/85 bg-transparent px-0.5 py-0 whitespace-pre shadow-none placeholder:text-muted-foreground/70 focus-visible:ring-1 focus-visible:ring-primary/70"
              />
            </div>
          ) : null}
        </div>

        {/* Floating OCR progress & cancel banner */}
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
            <Button type="button" variant="outline" size="xs" onClick={handleCancelOcr}>
              Hủy
            </Button>
          </div>
        ) : null}

        {/* Floating OCR result bar / fallback panel */}
        {ocrText !== null && ocrLines.length > 0 ? (
          <div className="fixed top-16 right-4 z-30 flex flex-wrap items-center gap-2 rounded-xl border border-border bg-popover/95 px-3 py-2 shadow-2xl backdrop-blur-md">
            <span className="text-xs font-medium text-foreground tabular-nums">
              Đã nhận diện {ocrLines.length} dòng — kéo chuột trên ảnh để bôi đen
            </span>
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={() => void handleCopyOcrText()}
            >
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
              onClick={() => {
                setOcrText(null);
                setOcrLines([]);
              }}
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
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => void handleCopyOcrText()}
                >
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
                  onClick={() => {
                    setOcrText(null);
                    setOcrLines([]);
                  }}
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

        {/* Floating bottom tool dock */}
        <div className="fixed bottom-4 left-1/2 z-20 flex max-w-[96vw] -translate-x-1/2 flex-wrap items-center gap-1.5 rounded-xl border border-border/80 bg-popover/90 px-3 py-1.5 shadow-2xl backdrop-blur-md">
          <div className="flex items-center gap-0.5">
            {TOOL_ITEMS.map(({ id, label, shortcut, Icon }) => (
              <Tooltip key={id}>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant={tool === id ? "default" : "ghost"}
                      size="icon-sm"
                      aria-label={`${label} (${shortcut})`}
                      onClick={() => setTool(id)}
                    >
                      <Icon className="size-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>
                  {label} ({shortcut})
                </TooltipContent>
              </Tooltip>
            ))}
          </div>

          <Separator orientation="vertical" className="mx-0.5 h-5" />

          {/* Color swatches + custom color picker */}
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
            <Input
              type="color"
              title="Chọn màu tùy ý"
              aria-label="Chọn màu tùy ý"
              value={inkColor}
              onChange={(e) => setInkColor(e.target.value)}
              className="h-6 w-7 cursor-pointer rounded-full border border-border bg-background/60 p-0.5"
            />
          </div>

          <Separator orientation="vertical" className="mx-0.5 h-5" />

          {/* Dynamic size slider & numeric input */}
          <div className="flex items-center gap-2">
            <span className="text-xs whitespace-nowrap text-muted-foreground">
              {activeSizeControl.label}
            </span>
            <Slider
              aria-label={activeSizeControl.label}
              min={activeSizeControl.min}
              max={activeSizeControl.max}
              value={[activeSizeControl.value]}
              onValueChange={(nextVal) => {
                const v: unknown = Array.isArray(nextVal) ? nextVal[0] : nextVal;
                if (typeof v === "number" && Number.isFinite(v)) {
                  activeSizeControl.onChange(v);
                }
              }}
              className="w-24"
            />
            <div className="flex items-center gap-1">
              <Input
                type="number"
                aria-label={`${activeSizeControl.label} (px)`}
                min={activeSizeControl.min}
                max={activeSizeControl.max}
                value={activeSizeControl.value}
                onChange={(e) => {
                  const n = Number(e.target.value);
                  if (Number.isFinite(n)) {
                    activeSizeControl.onChange(
                      Math.min(
                        Math.max(Math.round(n), activeSizeControl.min),
                        activeSizeControl.max,
                      ),
                    );
                  }
                }}
                className="h-6 w-11 [appearance:textfield] border-border/60 bg-muted/60 px-1 text-center text-xs text-foreground tabular-nums [&::-webkit-inner-spin-button]:appearance-none [&::-webkit-outer-spin-button]:appearance-none"
              />
              <span className="text-[11px] text-muted-foreground">px</span>
            </div>
          </div>

          <Separator orientation="vertical" className="mx-0.5 h-5" />

          <div className="flex items-center gap-0.5">
            {selectedOpIndex !== null ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Xóa đối tượng đã chọn (Delete)"
                      className="text-destructive hover:bg-destructive/15"
                      onClick={() => {
                        setHistory((prev) => removeOpAt(prev, selectedOpIndex));
                        setSelectedOpIndex(null);
                      }}
                    >
                      <Trash2 className="size-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Xóa đối tượng đã chọn (Delete)</TooltipContent>
              </Tooltip>
            ) : null}

            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Hoàn tác (Ctrl+Z)"
                    disabled={!canUndo(history)}
                    onClick={() => {
                      setSelectedOpIndex(null);
                      setHistory((prev) => undoOp(prev));
                    }}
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
                    onClick={() => {
                      setSelectedOpIndex(null);
                      setHistory((prev) => redoOp(prev));
                    }}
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
                    onClick={() => {
                      setSelectedOpIndex(null);
                      setHistory((prev) => resetHistory(prev));
                    }}
                  >
                    <RotateCcw className="size-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Đặt lại nét vẽ</TooltipContent>
            </Tooltip>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
