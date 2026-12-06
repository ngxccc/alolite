import { describe, expect, it } from "bun:test";
import {
  formatTypingLabel,
  pruneTypingEntries,
  TYPING_TTL_MS,
} from "@/features/chat/utils/typing-indicator";

describe("typing-indicator helpers (#335)", () => {
  it("formats 1-1 typing indicator concisely", () => {
    expect(formatTypingLabel([], false, () => "Alice")).toBeNull();
    expect(formatTypingLabel([{ senderId: "u1", expiresAt: 10_000 }], false, () => "Alice")).toBe(
      "Đang soạn tin...",
    );
  });

  it("formats group typing indicator cleanly for 1, 2, and 3+ senders without overflowing", () => {
    const resolve = (id: string) => ({ u1: "An", u2: "Bình", u3: "Chi", u4: "Dũng" })[id] ?? id;

    expect(formatTypingLabel([{ senderId: "u1", expiresAt: 10_000 }], true, resolve)).toBe(
      "An đang soạn tin...",
    );
    expect(
      formatTypingLabel(
        [
          { senderId: "u1", expiresAt: 10_000 },
          { senderId: "u2", expiresAt: 10_000 },
        ],
        true,
        resolve,
      ),
    ).toBe("An, Bình đang soạn tin...");
    expect(
      formatTypingLabel(
        [
          { senderId: "u1", expiresAt: 10_000 },
          { senderId: "u2", expiresAt: 10_000 },
          { senderId: "u3", expiresAt: 10_000 },
          { senderId: "u4", expiresAt: 10_000 },
        ],
        true,
        resolve,
      ),
    ).toBe("An, Bình và 2 người khác đang soạn tin...");
  });

  it("prunes expired typing entries using TTL", () => {
    expect(TYPING_TTL_MS).toBe(5000);
    const pruned = pruneTypingEntries(
      [
        { senderId: "u1", expiresAt: 1000 },
        { senderId: "u2", expiresAt: 5001 },
      ],
      5000,
    );
    expect(pruned).toEqual([{ senderId: "u2", expiresAt: 5001 }]);
  });
});
