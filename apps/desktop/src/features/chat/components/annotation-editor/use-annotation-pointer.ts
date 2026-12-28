import {
  useRef,
  type Dispatch,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
  type SetStateAction,
  type WheelEvent as ReactWheelEvent,
} from "react";
import {
  appendPenPoint,
  clientToCanvasPoint,
  commitOp,
  hitTestOps,
  moveOp,
  nextCalloutNumber,
  normalizeRect,
  updateOpAt,
  zoomAtPoint,
  type AnnotationHistory,
  type AnnotationOp,
  type AnnotationTool,
  type NormalizedRect,
  type Point,
} from "@/features/chat/utils/annotation-model";
import type { ActiveTextDraft } from "./types";

interface UseAnnotationPointerOptions {
  canvasRef: RefObject<HTMLCanvasElement | null>;
  viewportRef: RefObject<HTMLDivElement | null>;
  activeDraftOpRef: RefObject<AnnotationOp | null>;
  textDraftRef: RefObject<ActiveTextDraft | null>;
  imageSize: { width: number; height: number } | null;
  tool: AnnotationTool;
  inkColor: string;
  strokeWidth: number;
  highlighterWidth: number;
  calloutSize: number;
  blurBlockSize: number;
  history: AnnotationHistory;
  zoom: number;
  pan: Point;
  spacePressed: boolean;
  setZoom: Dispatch<SetStateAction<number>>;
  setPan: Dispatch<SetStateAction<Point>>;
  setIsPanning: Dispatch<SetStateAction<boolean>>;
  setHistory: Dispatch<SetStateAction<AnnotationHistory>>;
  setSelectedOpIndex: Dispatch<SetStateAction<number | null>>;
  setHiddenOpIndex: Dispatch<SetStateAction<number | null>>;
  setDraftOp: Dispatch<SetStateAction<AnnotationOp | null>>;
  setCropDraft: Dispatch<SetStateAction<NormalizedRect | null>>;
  setInkColor: Dispatch<SetStateAction<string>>;
  setFontSize: Dispatch<SetStateAction<number>>;
  setTextDraft: (
    next: ActiveTextDraft | null | ((prev: ActiveTextDraft | null) => ActiveTextDraft | null),
  ) => void;
  commitTextDraft: () => void;
  scheduleComposite: () => void;
}

export function useAnnotationPointer({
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
}: UseAnnotationPointerOptions) {
  const dragStartRef = useRef<Point | null>(null);
  const panDragRef = useRef<{ clientX: number; clientY: number; startPan: Point } | null>(null);
  const moveOpDragRef = useRef<{
    index: number;
    startPoint: Point;
    originalOp: AnnotationOp;
  } | null>(null);

  const getPointFromPointer = (e: ReactPointerEvent<HTMLCanvasElement>): Point | null => {
    const canvas = canvasRef.current;
    if (!canvas || !imageSize) return null;
    return clientToCanvasPoint(
      e.clientX,
      e.clientY,
      canvas.getBoundingClientRect(),
      imageSize.width,
      imageSize.height,
    );
  };

  const handleWheel = (e: ReactWheelEvent<HTMLDivElement>) => {
    if (!imageSize || !viewportRef.current) return;
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      const vpRect = viewportRef.current.getBoundingClientRect();
      const next = zoomAtPoint({
        zoom,
        pan,
        nextZoom: zoom * (e.deltaY < 0 ? 1.15 : 0.87),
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
      panDragRef.current = { clientX: e.clientX, clientY: e.clientY, startPan: pan };
    }
  };

  const handleViewportPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!panDragRef.current) return;
    setPan({
      x: panDragRef.current.startPan.x + (e.clientX - panDragRef.current.clientX),
      y: panDragRef.current.startPan.y + (e.clientY - panDragRef.current.clientY),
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
    const pt = getPointFromPointer(e);
    if (!pt) return;
    const hitIdx = hitTestOps(history.past, pt);
    if (hitIdx === null) return;
    const hitOp = history.past[hitIdx];
    if (hitOp?.kind === "text") {
      setInkColor(hitOp.color);
      setFontSize(hitOp.fontSize);
      setHiddenOpIndex(hitIdx);
      setSelectedOpIndex(null);
      setTextDraft({ position: hitOp.position, value: hitOp.text, editingIndex: hitIdx });
    }
  };

  const handlePointerDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (spacePressed || e.button !== 0) return;
    const pt = getPointFromPointer(e);
    if (!pt || !imageSize) return;
    if (textDraftRef.current) commitTextDraft();

    if (tool === "select") {
      const hitIdx = hitTestOps(history.past, pt);
      setSelectedOpIndex(hitIdx);
      e.currentTarget.setPointerCapture(e.pointerId);
      if (hitIdx !== null) {
        const op = history.past[hitIdx]!;
        moveOpDragRef.current = { index: hitIdx, startPoint: pt, originalOp: op };
        setHiddenOpIndex(hitIdx);
        activeDraftOpRef.current = op;
        scheduleComposite();
      } else {
        setIsPanning(true);
        panDragRef.current = { clientX: e.clientX, clientY: e.clientY, startPan: pan };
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

    let initial: AnnotationOp;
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
      initial = { kind: "blur", rect: normalizeRect(pt, pt, imageSize), blockSize: blurBlockSize };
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
      activeDraftOpRef.current = moveOp(originalOp, pt.x - startPoint.x, pt.y - startPoint.y);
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
    if (tool === "crop") return;

    const finalDraft = activeDraftOpRef.current;
    activeDraftOpRef.current = null;
    setDraftOp(null);
    if (finalDraft) setHistory((prev) => commitOp(prev, finalDraft));
  };

  return {
    handleWheel,
    handleViewportPointerDown,
    handleViewportPointerMove,
    handleViewportPointerUp,
    handleCanvasDoubleClick,
    handlePointerDown,
    handlePointerMove,
    finishPointerDrag,
  };
}
