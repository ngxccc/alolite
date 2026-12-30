import {
  type Dispatch,
  type MutableRefObject,
  type PointerEvent as ReactPointerEvent,
  type SetStateAction,
  type WheelEvent as ReactWheelEvent,
} from "react";
import { zoomAtPoint, type Point } from "@/features/chat/utils/annotation-model";

interface PanDragState {
  clientX: number;
  clientY: number;
  startPan: Point;
}

interface UseAnnotationViewportOptions {
  imageSize: { width: number; height: number } | null;
  viewportRef: MutableRefObject<HTMLDivElement | null>;
  panDragRef: MutableRefObject<PanDragState | null>;
  zoom: number;
  pan: Point;
  spacePressed: boolean;
  setZoom: Dispatch<SetStateAction<number>>;
  setPan: Dispatch<SetStateAction<Point>>;
  setIsPanning: Dispatch<SetStateAction<boolean>>;
}

export function useAnnotationViewport({
  imageSize,
  viewportRef,
  panDragRef,
  zoom,
  pan,
  spacePressed,
  setZoom,
  setPan,
  setIsPanning,
}: UseAnnotationViewportOptions) {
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

  return {
    handleWheel,
    handleViewportPointerDown,
    handleViewportPointerMove,
    handleViewportPointerUp,
  };
}
