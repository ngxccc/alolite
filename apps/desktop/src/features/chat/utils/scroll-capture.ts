/**
 * Pure scroll-capture state machine and stitching bounds helpers (#293).
 */

import { MAX_SCROLL_CAPTURE_FRAMES, MAX_SCROLL_STITCH_HEIGHT_PX } from "./scroll-capture.constants";

interface ScrollFrameMeta {
  width: number;
  height: number;
  overlapPx: number;
}

export function computeEffectiveFrameHeight(frame: ScrollFrameMeta): number {
  const safeHeight =
    Number.isFinite(frame.height) && frame.height > 0 ? Math.floor(frame.height) : 0;
  const safeOverlap =
    Number.isFinite(frame.overlapPx) && frame.overlapPx > 0 ? Math.floor(frame.overlapPx) : 0;
  return Math.max(0, safeHeight - safeOverlap);
}

export function computeStitchedHeight(frames: readonly ScrollFrameMeta[]): number {
  let total = 0;
  for (let i = 0; i < frames.length; i += 1) {
    const frame = frames[i];
    if (!frame) continue;
    if (i === 0) {
      total += Number.isFinite(frame.height) && frame.height > 0 ? Math.floor(frame.height) : 0;
    } else {
      total += computeEffectiveFrameHeight(frame);
    }
  }
  return total;
}

export function canAppendScrollFrame(
  existingFrames: readonly ScrollFrameMeta[],
  nextFrame: ScrollFrameMeta,
): { allowed: boolean; reason: "max_frames" | "max_height" | "no_progress" | null } {
  if (existingFrames.length >= MAX_SCROLL_CAPTURE_FRAMES) {
    return { allowed: false, reason: "max_frames" };
  }
  if (existingFrames.length > 0 && computeEffectiveFrameHeight(nextFrame) === 0) {
    return { allowed: false, reason: "no_progress" };
  }
  const projectedHeight = computeStitchedHeight([...existingFrames, nextFrame]);
  if (projectedHeight > MAX_SCROLL_STITCH_HEIGHT_PX) {
    return { allowed: false, reason: "max_height" };
  }
  return { allowed: true, reason: null };
}
