import { useEffect, useMemo, useRef, useState } from "react";
import { cn } from "cn";
import { stickerThumbnailUrl } from "@/shared/domain/messages";
import {
  computeSpriteFrameStep,
  computeSpriteStripStyle,
  parseStickerSpriteMeta,
} from "@/shared/domain/sticker-sprite";
import type { StickerItem } from "@/shared/types/ipc.generated";

interface ClockEntry {
  startTime: number;
  timerId: number | null;
  listeners: Set<(frameIndex: number) => void>;
  totalFrames: number;
  durationMs: number;
  currentFrame: number;
}

const sharedClocks = new Map<string, ClockEntry>();

function subscribeSharedStickerClock(
  key: string,
  totalFrames: number,
  durationMs: number,
  onFrame: (frameIndex: number) => void,
): () => void {
  let entry = sharedClocks.get(key);
  if (!entry) {
    entry = {
      startTime: typeof performance !== "undefined" ? performance.now() : Date.now(),
      timerId: null,
      listeners: new Set(),
      totalFrames,
      durationMs,
      currentFrame: 0,
    };
    sharedClocks.set(key, entry);
  }

  entry.listeners.add(onFrame);
  onFrame(entry.currentFrame);

  if (entry.timerId === null && typeof window !== "undefined") {
    entry.timerId = window.setInterval(() => {
      const now = typeof performance !== "undefined" ? performance.now() : Date.now();
      const step = computeSpriteFrameStep({
        totalFrames: entry.totalFrames,
        durationMs: entry.durationMs,
        elapsedMs: now - entry.startTime,
      });
      if (step.frameIndex !== entry.currentFrame) {
        entry.currentFrame = step.frameIndex;
        for (const listener of entry.listeners) {
          listener(step.frameIndex);
        }
      }
    }, entry.durationMs);
  }

  return () => {
    const active = sharedClocks.get(key);
    if (!active) return;
    active.listeners.delete(onFrame);
    if (active.listeners.size === 0) {
      if (active.timerId !== null && typeof window !== "undefined") {
        window.clearInterval(active.timerId);
      }
      sharedClocks.delete(key);
    }
  };
}

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export interface AnimatedStickerProps {
  stickerId: number;
  cateId: number;
  item?: Partial<StickerItem> | null;
  alt: string;
  size: number;
  className?: string;
}

export function AnimatedSticker({
  stickerId,
  cateId,
  item,
  alt,
  size,
  className,
}: AnimatedStickerProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const meta = useMemo(() => parseStickerSpriteMeta(item), [item]);
  const fallbackUrl =
    meta.thumbUrl ?? stickerThumbnailUrl({ sticker_id: stickerId, cate_id: cateId });

  const [isVisible, setIsVisible] = useState(true);
  const [spriteReady, setSpriteReady] = useState(false);
  const [spriteError, setSpriteError] = useState(false);
  const [frameIndex, setFrameIndex] = useState(meta.fkey);

  useEffect(() => {
    setFrameIndex(meta.fkey);
  }, [meta.fkey]);

  useEffect(() => {
    const el = containerRef.current;
    if (!el || typeof IntersectionObserver === "undefined") {
      setIsVisible(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        const entry = entries[0];
        if (entry) {
          setIsVisible(entry.isIntersecting);
        }
      },
      { threshold: 0.05 },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!meta.isSpriteStrip || !meta.spriteUrl) {
      setSpriteReady(false);
      setSpriteError(false);
      return;
    }
    let cancelled = false;
    setSpriteReady(false);
    setSpriteError(false);

    const img = new Image();
    img.addEventListener(
      "load",
      () => {
        if (!cancelled) {
          setSpriteReady(true);
        }
      },
      { once: true },
    );
    img.addEventListener(
      "error",
      () => {
        if (!cancelled) {
          setSpriteError(true);
        }
      },
      { once: true },
    );
    img.src = meta.spriteUrl;

    return () => {
      cancelled = true;
    };
  }, [meta.isSpriteStrip, meta.spriteUrl]);

  const shouldStepSprite =
    meta.isSpriteStrip &&
    Boolean(meta.spriteUrl) &&
    spriteReady &&
    !spriteError &&
    isVisible &&
    !prefersReducedMotion();

  useEffect(() => {
    if (!shouldStepSprite) return;
    const clockKey = `${cateId}:${stickerId}:${meta.totalFrames}:${meta.durationMs}`;
    return subscribeSharedStickerClock(clockKey, meta.totalFrames, meta.durationMs, setFrameIndex);
  }, [shouldStepSprite, cateId, stickerId, meta.totalFrames, meta.durationMs]);

  const boxStyle = { width: `${size}px`, height: `${size}px` };

  if (meta.isNativeAnimatedWebp && meta.spriteUrl && !spriteError && !prefersReducedMotion()) {
    return (
      <div
        ref={containerRef}
        style={boxStyle}
        className={cn("inline-flex shrink-0 items-center justify-center select-none", className)}
      >
        <img
          src={meta.spriteUrl}
          alt={alt}
          loading="lazy"
          decoding="async"
          onError={() => setSpriteError(true)}
          className="h-full w-full object-contain select-none"
        />
      </div>
    );
  }

  if (meta.isSpriteStrip && meta.spriteUrl && spriteReady && !spriteError) {
    const stripStyle = computeSpriteStripStyle({
      frameIndex,
      totalFrames: meta.totalFrames,
      viewportSize: size,
      spriteUrl: meta.spriteUrl,
    });
    return (
      <div
        ref={containerRef}
        role="img"
        aria-label={alt}
        style={{ ...boxStyle, ...stripStyle }}
        className={cn("inline-block shrink-0 select-none", className)}
      />
    );
  }

  return (
    <div
      ref={containerRef}
      style={boxStyle}
      className={cn("inline-flex shrink-0 items-center justify-center select-none", className)}
    >
      <img
        src={fallbackUrl}
        alt={alt}
        loading="lazy"
        decoding="async"
        className="h-full w-full object-contain select-none"
      />
    </div>
  );
}
