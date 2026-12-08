import { DEFAULT_MIN_ZOOM, DEFAULT_MAX_ZOOM } from "./zoom.constants";
export { DEFAULT_MIN_ZOOM, DEFAULT_MAX_ZOOM } from "./zoom.constants";
export function clampZoom(val: number, min = DEFAULT_MIN_ZOOM, max = DEFAULT_MAX_ZOOM): number {
  return Math.min(max, Math.max(min, Number(val.toFixed(2))));
}
