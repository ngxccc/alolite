import type {
  StickerSpriteMetadata,
  SpriteFrameStepResult,
  SpriteStripBackgroundStyle,
} from "./sticker-sprite.types";
export type {
  StickerSpriteMetadata,
  SpriteFrameStepResult,
  SpriteStripBackgroundStyle,
} from "./sticker-sprite.types";
import {
  DEFAULT_STICKER_FRAME_DURATION_MS,
  MIN_STICKER_FRAME_DURATION_MS,
  STICKER_EXT_WEBP,
} from "./sticker-sprite.constants";
export {
  DEFAULT_STICKER_FRAME_DURATION_MS,
  MIN_STICKER_FRAME_DURATION_MS,
  STICKER_EXT_WEBP,
} from "./sticker-sprite.constants";
import type { StickerItem } from "@/shared/types/ipc.generated";

function hasUnsafeCssUrlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x22 || code === 0x27 || code === 0x29 || code === 0x5c) {
      return true;
    }
  }
  return false;
}

function normalizeSafeHttpsUrl(raw: string | null | undefined): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || hasUnsafeCssUrlChar(trimmed)) return null;
  const upgraded = trimmed.replace(/^http:\/\//i, "https://");
  try {
    const parsed = new URL(upgraded);
    if (parsed.protocol !== "https:") return null;
    const href = parsed.href;
    if (hasUnsafeCssUrlChar(href)) return null;
    return href;
  } catch {
    return null;
  }
}

function toNonNegInt(raw: number | null | undefined): number {
  return typeof raw === "number" && Number.isFinite(raw) && raw > 0 ? Math.floor(raw) : 0;
}

export function hasStickerSpriteMetadata(item: Partial<StickerItem> | null | undefined): boolean {
  if (!item) return false;
  return Boolean(item.sprite_url || (item.total_frames ?? 0) >= 2 || item.ext === STICKER_EXT_WEBP);
}

export function parseStickerSpriteMeta(
  input: Partial<StickerItem> | null | undefined,
): StickerSpriteMetadata {
  const spriteUrl = normalizeSafeHttpsUrl(input?.sprite_url);
  const thumbUrl = normalizeSafeHttpsUrl(input?.thumb_url);
  const rawFrames = toNonNegInt(input?.total_frames);
  const totalFrames = Math.max(1, rawFrames);
  const rawDuration = toNonNegInt(input?.duration_ms);
  const durationMs =
    rawDuration > 0
      ? Math.max(MIN_STICKER_FRAME_DURATION_MS, rawDuration)
      : DEFAULT_STICKER_FRAME_DURATION_MS;
  const ext = toNonNegInt(input?.ext);
  const rawFkey = toNonNegInt(input?.fkey);
  const fkey = Math.min(rawFkey, totalFrames - 1);

  const isSpriteStrip = Boolean(spriteUrl) && rawFrames >= 2;
  const isNativeAnimatedWebp = Boolean(spriteUrl) && ext === STICKER_EXT_WEBP && rawFrames <= 1;
  const isAnimated = isSpriteStrip || isNativeAnimatedWebp;

  return {
    spriteUrl,
    thumbUrl,
    totalFrames,
    durationMs,
    fps: Number((1000 / durationMs).toFixed(2)),
    fkey,
    ext,
    isAnimated,
    isNativeAnimatedWebp,
    isSpriteStrip,
  };
}

export function computeSpriteFrameStep(params: {
  totalFrames: number;
  durationMs: number;
  elapsedMs: number;
  fkey?: number;
  maxLoops?: number;
}): SpriteFrameStepResult {
  const frameCount = Math.max(1, Math.floor(params.totalFrames));
  const resting = Math.min(Math.max(0, Math.floor(params.fkey ?? 0)), frameCount - 1);
  if (frameCount <= 1) {
    return { frameIndex: resting, completedLoops: 0, stopped: true };
  }

  const interval =
    params.durationMs > 0
      ? Math.max(MIN_STICKER_FRAME_DURATION_MS, params.durationMs)
      : DEFAULT_STICKER_FRAME_DURATION_MS;
  const elapsed = Math.max(0, params.elapsedMs);
  const totalTicks = Math.floor(elapsed / interval);
  const completedLoops = Math.floor(totalTicks / frameCount);

  if (
    typeof params.maxLoops === "number" &&
    params.maxLoops > 0 &&
    completedLoops >= params.maxLoops
  ) {
    return {
      frameIndex: resting,
      completedLoops: params.maxLoops,
      stopped: true,
    };
  }

  return {
    frameIndex: totalTicks % frameCount,
    completedLoops,
    stopped: false,
  };
}

function resolveSpriteGrid(
  frameCount: number,
  naturalWidth?: number,
  naturalHeight?: number,
): { cols: number; rows: number } {
  if (!naturalWidth || !naturalHeight || naturalWidth <= 0 || naturalHeight <= 0) {
    return { cols: frameCount, rows: 1 };
  }
  const aspect = naturalWidth / naturalHeight;
  // Single horizontal strip when sheet width is near frameCount * height.
  if (aspect >= frameCount * 0.6) {
    return { cols: frameCount, rows: 1 };
  }
  let bestCols = frameCount;
  let bestRows = 1;
  let bestScore = Number.POSITIVE_INFINITY;
  for (let rows = 1; rows <= frameCount; rows += 1) {
    const cols = Math.ceil(frameCount / rows);
    const frameAspect = naturalWidth / cols / (naturalHeight / rows);
    const score = Math.abs(Math.log(frameAspect));
    if (score < bestScore) {
      bestScore = score;
      bestCols = cols;
      bestRows = rows;
    }
  }
  return { cols: bestCols, rows: bestRows };
}

export function computeSpriteStripStyle(params: {
  frameIndex: number;
  totalFrames: number;
  viewportSize: number;
  spriteUrl: string;
  naturalWidth?: number;
  naturalHeight?: number;
}): SpriteStripBackgroundStyle {
  const safeUrl = normalizeSafeHttpsUrl(params.spriteUrl);
  const frameCount = Math.max(1, Math.floor(params.totalFrames));
  const clampedFrame = Math.min(Math.max(0, Math.floor(params.frameIndex)), frameCount - 1);
  const size = Math.max(1, params.viewportSize);
  const { cols, rows } = resolveSpriteGrid(frameCount, params.naturalWidth, params.naturalHeight);

  let frameWidth = size;
  let frameHeight = size;
  if (
    params.naturalWidth &&
    params.naturalHeight &&
    params.naturalWidth > 0 &&
    params.naturalHeight > 0
  ) {
    const rawFrameW = params.naturalWidth / cols;
    const rawFrameH = params.naturalHeight / rows;
    const scale = Math.min(size / rawFrameW, size / rawFrameH);
    frameWidth = rawFrameW * scale;
    frameHeight = rawFrameH * scale;
  }

  const col = clampedFrame % cols;
  const row = Math.floor(clampedFrame / cols);
  const padX = (size - frameWidth) / 2;
  const padY = (size - frameHeight) / 2;
  const offsetX = padX - col * frameWidth;
  const offsetY = padY - row * frameHeight;

  return {
    backgroundImage: safeUrl ? `url("${safeUrl}")` : "none",
    backgroundSize: `${Number((frameWidth * cols).toFixed(2))}px ${Number((frameHeight * rows).toFixed(2))}px`,
    backgroundPosition: `${Number(offsetX.toFixed(2))}px ${Number(offsetY.toFixed(2))}px`,
    backgroundRepeat: "no-repeat",
  };
}
