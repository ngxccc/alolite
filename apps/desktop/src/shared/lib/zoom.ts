export const DEFAULT_MIN_ZOOM = 0.25;
export const DEFAULT_MAX_ZOOM = 5;

export function clampZoom(val: number, min = DEFAULT_MIN_ZOOM, max = DEFAULT_MAX_ZOOM): number {
  return Math.min(max, Math.max(min, Number(val.toFixed(2))));
}
