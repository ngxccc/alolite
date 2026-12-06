import { describe, expect, it } from "bun:test";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import { buildChatTimelineEntries } from "./photo-albums";

function photoMsg(id: string, ts: number, patch: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id,
    sender: "u-1",
    text: "[Hình ảnh]",
    time: "09:36",
    is_outgoing: false,
    ts,
    link_url: `https://cdn.example/${id}.jpg`,
    link_src: "Hình ảnh Zalo",
    ...patch,
  };
}

const dayKey = (ts: number) => new Date(ts).toISOString().slice(0, 10);
const resolveKey = (m: ChatMessage, i: number) => m.id || `idx_${i}`;

describe("buildChatTimelineEntries", () => {
  it("groups consecutive caption-free photos from the same sender within 2 minutes", () => {
    const base = 1_700_000_000_000;
    const entries = buildChatTimelineEntries(
      [photoMsg("p1", base), photoMsg("p2", base + 5_000), photoMsg("p3", base + 12_000)],
      new Set(),
      resolveKey,
      dayKey,
    );

    expect(entries).toHaveLength(1);
    expect(entries[0]?.kind).toBe("album");
    if (entries[0]?.kind === "album") {
      expect(entries[0].items.map((i) => i.msg.id)).toEqual(["p1", "p2", "p3"]);
    }
  });

  it("splits albums on captions, replies, sender changes, time gaps > 2m, and 9-photo cap", () => {
    const base = 1_700_000_000_000;
    const msgs: ChatMessage[] = [
      photoMsg("p1", base),
      photoMsg("p2", base + 1_000, { text: "Chú thích ảnh" }),
      photoMsg("p3", base + 2_000),
      photoMsg("p4", base + 3_000, { reply_to_text: "Trả lời" }),
      photoMsg("p5", base + 4_000),
      photoMsg("p6", base + 5_000, { sender: "u-2" }),
      photoMsg("p7", base + 200_000, { sender: "u-2" }),
    ];

    const entries = buildChatTimelineEntries(msgs, new Set(), resolveKey, dayKey);
    expect(entries.every((e) => e.kind === "single")).toBe(true);
    expect(entries).toHaveLength(7);

    const eleven = Array.from({ length: 11 }, (_, i) => photoMsg(`b${i}`, base + i * 1_000));
    const capped = buildChatTimelineEntries(eleven, new Set(), resolveKey, dayKey);
    expect(capped).toHaveLength(2);
    expect(capped[0]?.kind).toBe("album");
    expect(capped[1]?.kind).toBe("album");
    if (capped[0]?.kind === "album" && capped[1]?.kind === "album") {
      expect(capped[0].items).toHaveLength(9);
      expect(capped[1].items).toHaveLength(2);
    }
  });
});
