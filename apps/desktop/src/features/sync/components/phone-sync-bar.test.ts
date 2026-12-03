import { describe, expect, test } from "bun:test";
import { formatPhoneSyncPercent, shouldShowPhoneSyncBar } from "./phone-sync-bar";

describe("formatPhoneSyncPercent", () => {
  test("clamps ratio between 5% and 100%", () => {
    expect(formatPhoneSyncPercent(undefined)).toBe(5);
    expect(formatPhoneSyncPercent(0)).toBe(5);
    expect(formatPhoneSyncPercent(0.42)).toBe(42);
    expect(formatPhoneSyncPercent(1.5)).toBe(100);
  });
});

describe("shouldShowPhoneSyncBar", () => {
  test("shows only when logged in, syncing, and modal is closed", () => {
    expect(
      shouldShowPhoneSyncBar({ loggedIn: false, phoneSyncRunning: true, phoneSyncOpen: false }),
    ).toBe(false);
    expect(
      shouldShowPhoneSyncBar({ loggedIn: true, phoneSyncRunning: false, phoneSyncOpen: false }),
    ).toBe(false);
    expect(
      shouldShowPhoneSyncBar({ loggedIn: true, phoneSyncRunning: true, phoneSyncOpen: true }),
    ).toBe(false);
    expect(
      shouldShowPhoneSyncBar({ loggedIn: true, phoneSyncRunning: true, phoneSyncOpen: false }),
    ).toBe(true);
  });
});
