import { describe, expect, it } from "bun:test";
import { buildMuteDurationOptions, computeMuteUntilSec, secondsUntilNext8Am } from "./mute-presets";

describe("mute-presets", () => {
  it("computes seconds until 08:00 same day when before 08:00", () => {
    const now = new Date(2026, 11, 4, 6, 30, 0);
    expect(secondsUntilNext8Am(now)).toBe(90 * 60);
  });

  it("computes seconds until 08:00 next day when at or after 08:00", () => {
    const at8 = new Date(2026, 11, 4, 8, 0, 0);
    expect(secondsUntilNext8Am(at8)).toBe(24 * 3600);

    const evening = new Date(2026, 11, 4, 22, 0, 0);
    expect(secondsUntilNext8Am(evening)).toBe(10 * 3600);
  });

  it("returns 5 standard mute presets including 15m, 1h, 4h, until 8am, and indefinite", () => {
    const now = new Date(2026, 11, 4, 7, 0, 0);
    const opts = buildMuteDurationOptions(now);
    expect(opts.map((o) => o.id)).toEqual(["15m", "1h", "4h", "until_8am", "indefinite"]);
    expect(opts.map((o) => o.durationSec)).toEqual([900, 3600, 14400, 3600, -1]);
  });

  it("computes mute-until timestamp for finite vs indefinite durations", () => {
    expect(computeMuteUntilSec(900, 1000)).toBe(1900);
    expect(computeMuteUntilSec(-1, 1000)).toBe(-1);
  });
});
