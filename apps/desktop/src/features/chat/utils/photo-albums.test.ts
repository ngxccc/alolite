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

  it("groups consecutive stickers from the same sender with max 3 per row", () => {
    const base = 1_700_000_000_000;
    const stickerMsg = (id: string, ts: number, patch: Partial<ChatMessage> = {}): ChatMessage => ({
      id,
      sender: "u-1",
      text: "[Nhãn dán]",
      time: "09:36",
      is_outgoing: false,
      ts,
      sticker_id: 1001,
      sticker_cate_id: 10,
      sticker_type: 1,
      ...patch,
    });

    const five = Array.from({ length: 5 }, (_, i) => stickerMsg(`s${i}`, base + i * 1_000));
    const entries = buildChatTimelineEntries(five, new Set(), resolveKey, dayKey);
    expect(entries).toHaveLength(2);
    expect(entries[0]?.kind).toBe("sticker_group");
    expect(entries[1]?.kind).toBe("sticker_group");
    if (entries[0]?.kind === "sticker_group" && entries[1]?.kind === "sticker_group") {
      expect(entries[0].items).toHaveLength(3);
      expect(entries[1].items).toHaveLength(2);
    }

    const withReply = [
      stickerMsg("s1", base),
      stickerMsg("s2", base + 1_000, { reply_to_text: "Trả lời" }),
      stickerMsg("s3", base + 2_000),
    ];
    const splitEntries = buildChatTimelineEntries(withReply, new Set(), resolveKey, dayKey);
    expect(splitEntries.every((e) => e.kind === "single")).toBe(true);
    expect(splitEntries).toHaveLength(3);
  });
});
