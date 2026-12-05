import type { StickerItem } from "@/shared/types/ipc.generated";

export const DEFAULT_STICKER_FRAME_DURATION_MS = 250;
export const MIN_STICKER_FRAME_DURATION_MS = 16;
export const STICKER_EXT_WEBP = 2;

export interface StickerSpriteInput {
  sprite_url?: string | null;
  thumb_url?: string | null;
  total_frames?: number | string | null;
  duration_ms?: number | string | null;
  fkey?: number | string | null;
  ext?: number | string | null;
  stickerSpriteUrl?: string | null;
  stickerWebpUrl?: string | null;
  stickerUrl?: string | null;
  totalFrames?: number | string | null;
  duration?: number | string | null;
}

export interface StickerSpriteMetadata {
  spriteUrl: string | null;
  thumbUrl: string | null;
  totalFrames: number;
  durationMs: number;
  fps: number;
  fkey: number;
  ext: number;
  isAnimated: boolean;
  isNativeAnimatedWebp: boolean;
  isSpriteStrip: boolean;
}

export interface SpriteFrameStepResult {
  frameIndex: number;
  completedLoops: number;
  stopped: boolean;
}

export interface SpriteStripBackgroundStyle {
  backgroundImage: string;
  backgroundSize: string;
  backgroundPosition: string;
  backgroundRepeat: "no-repeat";
}

function normalizeUrl(raw: string | null | undefined): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  return trimmed.replace(/^http:\/\//i, "https://");
}

function toNonNegInt(raw: number | string | null | undefined): number {
  if (typeof raw === "number") {
    return Number.isFinite(raw) && raw > 0 ? Math.floor(raw) : 0;
  }
  if (typeof raw === "string") {
    const parsed = Number.parseInt(raw.trim(), 10);
    return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
  }
  return 0;
}

export function parseStickerSpriteMeta(
  input: Partial<StickerItem> | StickerSpriteInput | null | undefined,
): StickerSpriteMetadata {
  const wire = (input ?? {}) as StickerSpriteInput;
  const spriteUrl = normalizeUrl(wire.sprite_url ?? wire.stickerSpriteUrl);
  const thumbUrl = normalizeUrl(wire.thumb_url ?? wire.stickerWebpUrl ?? wire.stickerUrl);
  const rawFrames = toNonNegInt(wire.total_frames ?? wire.totalFrames);
  const totalFrames = Math.max(1, rawFrames);
  const rawDuration = toNonNegInt(wire.duration_ms ?? wire.duration);
  const durationMs =
    rawDuration > 0
      ? Math.max(MIN_STICKER_FRAME_DURATION_MS, rawDuration)
      : DEFAULT_STICKER_FRAME_DURATION_MS;
  const ext = toNonNegInt(wire.ext);
  const rawFkey = toNonNegInt(wire.fkey);
  const fkey = Math.min(rawFkey, totalFrames - 1);

  const isNativeAnimatedWebp = Boolean(spriteUrl) && ext === STICKER_EXT_WEBP;
  const isSpriteStrip = Boolean(spriteUrl) && rawFrames >= 2 && ext !== STICKER_EXT_WEBP;
  const isAnimated = isNativeAnimatedWebp || isSpriteStrip;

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

export function computeSpriteStripStyle(params: {
  frameIndex: number;
  totalFrames: number;
  viewportSize: number;
  spriteUrl: string;
}): SpriteStripBackgroundStyle {
  const frameCount = Math.max(1, Math.floor(params.totalFrames));
  const clampedFrame = Math.min(Math.max(0, Math.floor(params.frameIndex)), frameCount - 1);
  const size = Math.max(1, params.viewportSize);
  const offsetX = -(clampedFrame * size);
  return {
    backgroundImage: `url("${params.spriteUrl}")`,
    backgroundSize: `${size * frameCount}px ${size}px`,
    backgroundPosition: `${offsetX}px 0px`,
    backgroundRepeat: "no-repeat",
  };
}
