import { describe, expect, it } from "bun:test";
import {
  computeStorageSegments,
  computeStorageTotalBytes,
  formatBytes,
} from "./storage-usage-format";

describe("storage-usage-format", () => {
  it("formats zero, negative, and scaled byte values", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-42)).toBe("0 B");
    expect(formatBytes(Number.NaN)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1024)).toBe("1.00 KB");
    expect(formatBytes(15 * 1024)).toBe("15.0 KB");
    expect(formatBytes(2.5 * 1024 * 1024)).toBe("2.50 MB");
    expect(formatBytes(3 * 1024 * 1024 * 1024)).toBe("3.00 GB");
  });

  it("computes total bytes safely from breakdown", () => {
    expect(
      computeStorageTotalBytes({
        database_bytes: 1000,
        media_cache_bytes: 2000,
        rendered_cache_bytes: 500,
        logs_bytes: 250,
      }),
    ).toBe(3750);

    expect(
      computeStorageTotalBytes({
        database_bytes: -10,
        media_cache_bytes: Number.NaN,
        rendered_cache_bytes: 100,
        logs_bytes: 0,
      }),
    ).toBe(100);
  });

  it("returns ordered segments with percentages summing to 100 when non-empty", () => {
    const segments = computeStorageSegments({
      database_bytes: 50,
      media_cache_bytes: 25,
      rendered_cache_bytes: 15,
      logs_bytes: 10,
    });

    expect(segments.map((s) => s.key)).toEqual([
      "database",
      "media_cache",
      "rendered_cache",
      "logs",
    ]);
    expect(segments[0].percent).toBeCloseTo(50, 4);
    expect(segments[1].percent).toBeCloseTo(25, 4);
    expect(segments[2].percent).toBeCloseTo(15, 4);
    expect(segments[3].percent).toBeCloseTo(10, 4);

    const totalPct = segments.reduce((sum, s) => sum + s.percent, 0);
    expect(totalPct).toBeCloseTo(100, 4);
  });

  it("handles all-zero storage without NaN percentages", () => {
    const segments = computeStorageSegments({
      database_bytes: 0,
      media_cache_bytes: 0,
      rendered_cache_bytes: 0,
      logs_bytes: 0,
    });
    for (const seg of segments) {
      expect(seg.percent).toBe(0);
    }
  });

  it("sanitizes NaN and negative values inside segment bytes and uses defined color tokens", () => {
    const segments = computeStorageSegments({
      database_bytes: Number.NaN,
      media_cache_bytes: -50,
      rendered_cache_bytes: 100,
      logs_bytes: 0,
    });
    expect(segments[0].bytes).toBe(0);
    expect(segments[1].bytes).toBe(0);
    expect(segments[2].bytes).toBe(100);
    expect(segments[2].percent).toBeCloseTo(100, 4);
    expect(segments.map((s) => s.barClassName)).not.toContain("bg-chart-2");
    expect(segments.map((s) => s.barClassName)).not.toContain("bg-chart-3");
  });
});
