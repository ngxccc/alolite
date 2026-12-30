import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check, Copy, Download, RotateCcw, X, ZoomIn, ZoomOut } from "lucide-react";
import { clampZoom } from "@/shared/lib/zoom";
import { jxlToJpgUrl } from "@/shared/utils/text";
import { cn } from "cn";
import { Button } from "./button";
import { Dialog, DialogContent, DialogTitle } from "./dialog";
import { Tooltip, TooltipContent, TooltipTrigger } from "./tooltip";
import { useMediaUrl, type ImageViewerState } from "@/stores";

export interface ImagePan {
  x: number;
  y: number;
}

export function formatImageTransform(pan: ImagePan, zoom: number): string {
  return `translate3d(${pan.x}px, ${pan.y}px, 0) scale(${zoom})`;
}

export function computeZoomedView(
  currentPan: ImagePan,
  nextZoom: number,
): { zoom: number; pan: ImagePan } {
  const clamped = clampZoom(nextZoom);
  return {
    zoom: clamped,
    pan: clamped <= 1 ? { x: 0, y: 0 } : currentPan,
  };
}

export function computeWheelZoom(currentZoom: number, deltaY: number): number {
  const delta = deltaY < 0 ? 0.15 : -0.15;
  return clampZoom(currentZoom * (1 + delta));
}

export function computeDoubleClickZoom(currentZoom: number): number {
  return currentZoom !== 1 ? 1 : 2;
}

interface ImageViewerModalProps {
  viewer: ImageViewerState | null;
  downloadDir: string;
  onDownload: (url: string, fileName: string, downloadDir: string) => void;
  onCopyImage?: (url: string) => Promise<void>;
  onClose: () => void;
}

export function ImageViewerModal({
  viewer,
  downloadDir,
  onDownload,
  onCopyImage,
  onClose,
}: ImageViewerModalProps) {
  if (!viewer) return null;

  return (
    <ImageViewerModalBody
      viewer={viewer}
      downloadDir={downloadDir}
      onDownload={onDownload}
      onCopyImage={onCopyImage}
      onClose={onClose}
    />
  );
}

interface ImageViewerModalBodyProps {
  viewer: ImageViewerState;
  downloadDir: string;
  onDownload: (url: string, fileName: string, downloadDir: string) => void;
  onCopyImage?: (url: string) => Promise<void>;
  onClose: () => void;
}

function ImageViewerModalBody({
  viewer,
  downloadDir,
  onDownload,
  onCopyImage,
  onClose,
}: ImageViewerModalBodyProps) {
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [dragging, setDragging] = useState(false);
  const [copied, setCopied] = useState(false);
  const [copying, setCopying] = useState(false);
  const dragOriginRef = useRef<{ x: number; y: number; startX: number; startY: number } | null>(
    null,
  );
  const didDragRef = useRef(false);
  const imgRef = useRef<HTMLImageElement | null>(null);
  const panRef = useRef<ImagePan>({ x: 0, y: 0 });
  const zoomRef = useRef(1);
  const syncedZoomRef = useRef(1);
  const rafRef = useRef<number | null>(null);

  const applyDomTransform = useCallback(() => {
    if (imgRef.current) {
      imgRef.current.style.transform = formatImageTransform(panRef.current, zoomRef.current);
    }
  }, []);

  const cancelPendingFrame = useCallback(() => {
    if (rafRef.current !== null) {
      window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
  }, []);

  const flushTransform = useCallback(() => {
    rafRef.current = null;
    applyDomTransform();
    if (syncedZoomRef.current !== zoomRef.current) {
      syncedZoomRef.current = zoomRef.current;
      setZoom(zoomRef.current);
      if (zoomRef.current <= 1) {
        setPan({ x: 0, y: 0 });
      }
    }
  }, [applyDomTransform]);

  const scheduleTransform = useCallback(() => {
    if (rafRef.current === null) {
      rafRef.current = window.requestAnimationFrame(flushTransform);
    }
  }, [flushTransform]);

  const resetView = useCallback(() => {
    cancelPendingFrame();
    zoomRef.current = 1;
    syncedZoomRef.current = 1;
    panRef.current = { x: 0, y: 0 };
    applyDomTransform();
    setZoom(1);
    setPan({ x: 0, y: 0 });
  }, [applyDomTransform, cancelPendingFrame]);

  const hdSrc = useMediaUrl(`hd_${viewer.texKey}`);
  const thumbSrc = useMediaUrl(viewer.texKey);
  const src = hdSrc || thumbSrc || jxlToJpgUrl(viewer.fullUrl);
  const copySourceUrl = src || jxlToJpgUrl(viewer.fullUrl);

  useLayoutEffect(() => {
    applyDomTransform();
  }, [src, applyDomTransform]);

  useEffect(() => {
    resetView();
    setDragging(false);
    setCopied(false);
    setCopying(false);
    dragOriginRef.current = null;
    didDragRef.current = false;
    return () => {
      cancelPendingFrame();
    };
  }, [viewer.texKey, viewer.fullUrl, resetView, cancelPendingFrame]);

  const handleCopy = async () => {
    if (!onCopyImage || !copySourceUrl || copying) return;
    setCopying(true);
    try {
      await onCopyImage(copySourceUrl);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } finally {
      setCopying(false);
    }
  };

  const applyZoom = (nextZoom: number, syncImmediately = true) => {
    const next = computeZoomedView(panRef.current, nextZoom);
    zoomRef.current = next.zoom;
    panRef.current = next.pan;
    if (syncImmediately) {
      cancelPendingFrame();
      applyDomTransform();
      syncedZoomRef.current = next.zoom;
      setZoom(next.zoom);
      if (next.zoom <= 1) {
        setPan({ x: 0, y: 0 });
      }
    } else {
      scheduleTransform();
    }
  };

  const handleWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    if (!src) return;
    e.preventDefault();
    applyZoom(computeWheelZoom(zoomRef.current, e.deltaY), false);
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!src || e.button !== 0) return;
    didDragRef.current = false;
    e.currentTarget.setPointerCapture(e.pointerId);
    setDragging(true);
    dragOriginRef.current = {
      x: e.clientX,
      y: e.clientY,
      startX: panRef.current.x,
      startY: panRef.current.y,
    };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragging || !dragOriginRef.current) return;
    const dx = e.clientX - dragOriginRef.current.x;
    const dy = e.clientY - dragOriginRef.current.y;
    if (Math.hypot(dx, dy) > 4) {
      didDragRef.current = true;
    }
    panRef.current = {
      x: dragOriginRef.current.startX + dx,
      y: dragOriginRef.current.startY + dy,
    };
    scheduleTransform();
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragging) return;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    cancelPendingFrame();
    applyDomTransform();
    setDragging(false);
    dragOriginRef.current = null;
    setPan({ ...panRef.current });
  };

  const handleDoubleClick = () => {
    if (!src) return;
    const nextZoom = computeDoubleClickZoom(zoomRef.current);
    if (nextZoom === 1) {
      resetView();
    } else {
      applyZoom(nextZoom);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        data-theme="dark"
        showCloseButton={false}
        className="inset-0 top-0 left-0 flex h-screen max-h-screen w-screen max-w-screen translate-x-0 translate-y-0 flex-col gap-0 overflow-hidden rounded-none border-0 bg-canvas p-0 text-foreground ring-0 sm:max-w-screen"
      >
        <div className="pointer-events-none fixed inset-x-0 top-0 z-20 flex h-14 items-center justify-between bg-linear-to-b from-canvas/80 to-transparent px-5">
          <div className="pointer-events-auto min-w-0">
            <DialogTitle className="truncate text-sm font-medium text-foreground">
              {viewer.sender || viewer.title || "Hình ảnh"}
            </DialogTitle>
            {viewer.time ? (
              <div className="truncate text-xs text-muted-foreground">{viewer.time}</div>
            ) : null}
          </div>

          <div className="pointer-events-auto flex items-center gap-1">
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Thu nhỏ"
                    className="text-muted-foreground hover:bg-accent hover:text-foreground"
                    onClick={() => applyZoom(zoomRef.current - 0.25)}
                  >
                    <ZoomOut className="h-4 w-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Thu nhỏ</TooltipContent>
            </Tooltip>
            {zoom !== 1 ? (
              <span className="min-w-11 text-center text-xs text-muted-foreground tabular-nums">
                {Math.round(zoom * 100)}%
              </span>
            ) : null}
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Phóng to"
                    className="text-muted-foreground hover:bg-accent hover:text-foreground"
                    onClick={() => applyZoom(zoomRef.current + 0.25)}
                  >
                    <ZoomIn className="h-4 w-4" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Phóng to</TooltipContent>
            </Tooltip>
            {zoom !== 1 || pan.x !== 0 || pan.y !== 0 ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Đặt lại"
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={resetView}
                    >
                      <RotateCcw className="h-4 w-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Đặt lại</TooltipContent>
              </Tooltip>
            ) : null}
            {onCopyImage && copySourceUrl ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Sao chép ảnh"
                      disabled={copying}
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={() => void handleCopy()}
                    >
                      {copied ? (
                        <Check className="h-4 w-4 text-online" aria-hidden="true" />
                      ) : (
                        <Copy className="h-4 w-4" aria-hidden="true" />
                      )}
                    </Button>
                  }
                />
                <TooltipContent>{copied ? "Đã sao chép" : "Sao chép ảnh"}</TooltipContent>
              </Tooltip>
            ) : null}
            {viewer.fullUrl ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Tải xuống"
                      className="text-muted-foreground hover:bg-accent hover:text-foreground"
                      onClick={() =>
                        onDownload(viewer.fullUrl, viewer.title || "zalo_image.jpg", downloadDir)
                      }
                    >
                      <Download className="h-4 w-4" aria-hidden="true" />
                    </Button>
                  }
                />
                <TooltipContent>Tải xuống</TooltipContent>
              </Tooltip>
            ) : null}
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    onClick={onClose}
                    aria-label="Đóng"
                    className="text-muted-foreground hover:bg-accent hover:text-foreground"
                  >
                    <X className="h-4.5 w-4.5" aria-hidden="true" />
                  </Button>
                }
              />
              <TooltipContent>Đóng (Esc)</TooltipContent>
            </Tooltip>
          </div>
        </div>

        <div
          onWheel={handleWheel}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerUp}
          onDoubleClick={handleDoubleClick}
          onClick={(e) => {
            if (e.target === e.currentTarget && !didDragRef.current) {
              onClose();
            }
          }}
          className={cn(
            "flex flex-1 items-center justify-center overflow-hidden px-10 py-14 select-none",
            src ? (dragging ? "cursor-grabbing" : "cursor-grab") : "cursor-default",
          )}
        >
          {src ? (
            <img
              ref={imgRef}
              src={src}
              alt={viewer.title || "Hình ảnh"}
              draggable={false}
              decoding="async"
              style={{
                backfaceVisibility: "hidden",
              }}
              className="max-h-full max-w-full origin-center object-contain will-change-transform"
            />
          ) : (
            <span className="text-xs text-muted-foreground">Đang tải ảnh độ phân giải cao…</span>
          )}
        </div>

        {viewer.title ? (
          <div className="pointer-events-none fixed inset-x-0 bottom-0 z-20 flex justify-center bg-linear-to-t from-canvas/85 to-transparent px-6 py-4">
            <p className="max-w-2xl truncate text-center text-sm text-foreground/90">
              {viewer.title}
            </p>
          </div>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}
