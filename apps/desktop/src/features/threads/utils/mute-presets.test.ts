import { describe, expect, it } from "bun:test";
import {
  MUTE_DURATION_PRESETS,
  computeMuteUntilSec,
  resolveMuteDurationSec,
  secondsUntilNext8Am,
} from "./mute-presets";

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

  it("resolves all 5 static presets dynamically at call time", () => {
    const morning = new Date(2026, 11, 4, 7, 0, 0);
    const later = new Date(2026, 11, 4, 9, 0, 0);
    expect(MUTE_DURATION_PRESETS.map((o) => o.id)).toEqual([
      "15m",
      "1h",
      "4h",
      "until_8am",
      "indefinite",
    ]);
    expect(MUTE_DURATION_PRESETS.map((o) => resolveMuteDurationSec(o.id, morning))).toEqual([
      900, 3600, 14400, 3600, -1,
    ]);
    expect(resolveMuteDurationSec("until_8am", later)).toBe(23 * 3600);
  });

  it("computes mute-until timestamp for finite vs indefinite durations", () => {
    expect(computeMuteUntilSec(900, 1000)).toBe(1900);
    expect(computeMuteUntilSec(-1, 1000)).toBe(-1);
  });
});
