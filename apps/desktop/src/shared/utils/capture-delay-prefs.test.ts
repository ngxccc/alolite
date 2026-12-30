import { describe, expect, it } from "bun:test";
import {
  DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS,
  DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS,
  MAX_CAPTURE_DELAY_MS,
  MIN_CAPTURE_DELAY_MS,
} from "./capture-delay-prefs.constants";
import { clampCaptureDelayMs, waitForCaptureDelay } from "./capture-delay-prefs";

describe("capture-delay-prefs (#340)", () => {
  it("clamps negative, oversized, decimal, and invalid values safely", () => {
    expect(clampCaptureDelayMs(-250, 100)).toBe(MIN_CAPTURE_DELAY_MS);
    expect(clampCaptureDelayMs(25_000, 100)).toBe(MAX_CAPTURE_DELAY_MS);
    expect(clampCaptureDelayMs(349.6, 100)).toBe(350);
    expect(clampCaptureDelayMs("450", 100)).toBe(450);
    expect(clampCaptureDelayMs(Number.NaN, 100)).toBe(100);
    expect(clampCaptureDelayMs(Number.POSITIVE_INFINITY, 500)).toBe(500);
    expect(clampCaptureDelayMs("invalid", 500)).toBe(500);
  });

  it("exposes expected default presets", () => {
    expect(DEFAULT_CAPTURE_DELAY_WITH_WINDOW_MS).toBe(100);
    expect(DEFAULT_CAPTURE_DELAY_HIDE_WINDOW_MS).toBe(500);
  });

  it("waits for configured delay and resolves immediately for 0 ms", async () => {
    expect(await waitForCaptureDelay(0)).toBe(true);
    const start = Date.now();
    expect(await waitForCaptureDelay(25)).toBe(true);
    expect(Date.now() - start).toBeGreaterThanOrEqual(20);
  });

  it("aborts cleanly during delay without waiting full duration", async () => {
    const controller = new AbortController();
    const start = Date.now();
    const promise = waitForCaptureDelay(5_000, controller.signal);
    setTimeout(() => controller.abort(), 15);
    expect(await promise).toBe(false);
    expect(Date.now() - start).toBeLessThan(1_000);
  });

  it("returns false immediately if signal is already aborted", async () => {
    const controller = new AbortController();
    controller.abort();
    expect(await waitForCaptureDelay(500, controller.signal)).toBe(false);
  });
});
