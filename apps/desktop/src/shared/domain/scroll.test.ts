import { describe, expect, it } from "bun:test";
import {
  computeScrollAction,
  countAppendedMessages,
  isNearBottom,
  shouldAutoStickOnResize,
} from "./scroll";

const BASE = {
  threadChanged: false,
  quoteHighlightActive: false,
  wasAtBottom: true,
  prevCount: 20,
  nextCount: 20,
  prevFirstKey: "m1",
  nextFirstKey: "m1",
  prevLastKey: "m20",
  nextLastKey: "m20",
  lastMessageIsOutgoing: false,
};

describe("computeScrollAction", () => {
  it("scrolls to bottom on thread switch unless quote highlight is active", () => {
    expect(computeScrollAction({ ...BASE, threadChanged: true })).toBe("to-bottom");
    expect(computeScrollAction({ ...BASE, threadChanged: true, quoteHighlightActive: true })).toBe(
      "none",
    );
  });

  it("scrolls to bottom on incoming message when user is at bottom", () => {
    expect(
      computeScrollAction({
        ...BASE,
        wasAtBottom: true,
        nextCount: 21,
        nextLastKey: "m21",
      }),
    ).toBe("to-bottom");
  });

  it("does not yank scroll on incoming message when user is reading old messages", () => {
    expect(
      computeScrollAction({
        ...BASE,
        wasAtBottom: false,
        nextCount: 21,
        nextLastKey: "m21",
        lastMessageIsOutgoing: false,
      }),
    ).toBe("none");
  });

  it("scrolls to bottom on outgoing message even when user was scrolled up", () => {
    expect(
      computeScrollAction({
        ...BASE,
        wasAtBottom: false,
        nextCount: 21,
        nextLastKey: "m21",
        lastMessageIsOutgoing: true,
      }),
    ).toBe("to-bottom");
  });

  it("preserves scroll position when older messages are prepended", () => {
    expect(
      computeScrollAction({
        ...BASE,
        wasAtBottom: false,
        nextCount: 40,
        nextFirstKey: "m0",
        nextLastKey: "m20",
      }),
    ).toBe("preserve-prepend");
  });
});

describe("isNearBottom", () => {
  it("treats offsets within threshold as at-bottom", () => {
    expect(isNearBottom(1000, 520, 480)).toBe(true);
    expect(isNearBottom(1000, 460, 480)).toBe(true);
    expect(isNearBottom(1000, 400, 480)).toBe(false);
  });
});

describe("countAppendedMessages", () => {
  it("counts newly appended messages after prevLastKey", () => {
    const msgs = [{ k: "m1" }, { k: "m2" }, { k: "m3" }, { k: "m4" }];
    expect(countAppendedMessages(msgs, (m) => m.k, "m2")).toBe(2);
    expect(countAppendedMessages(msgs, (m) => m.k, "m4")).toBe(0);
    expect(countAppendedMessages(msgs, (m) => m.k, "unknown")).toBe(1);
  });
});

describe("shouldAutoStickOnResize", () => {
  it("sticks to bottom only when at bottom and not suspended by a programmatic jump", () => {
    expect(shouldAutoStickOnResize({ isAtBottom: true, suspendAutoStick: false })).toBe(true);
    expect(shouldAutoStickOnResize({ isAtBottom: true, suspendAutoStick: true })).toBe(false);
    expect(shouldAutoStickOnResize({ isAtBottom: false, suspendAutoStick: false })).toBe(false);
  });
});
