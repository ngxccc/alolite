import { describe, expect, it } from "bun:test";
import {
  isForwardableMessage,
  orderSelectedMessages,
  resolveDownloadableMedia,
  summarizeSelection,
} from "@/features/chat/utils/multi-select";
import type { ChatMessage } from "@/shared/types/ipc.generated";

function msg(overrides: Partial<ChatMessage>): ChatMessage {
  return {
    id: "m1",
    sender: "Alice",
    sender_id: "u1",
    text: "hello",
    time: "10:00",
    ts: 1700000000000,
    is_outgoing: false,
    kind: "text",
    ...overrides,
  };
}

describe("multi-select message helpers (#331)", () => {
  it("orders selected messages chronologically and excludes recalled/OA/call items from forwarding", () => {
    const list = [
      msg({ id: "m1", ts: 1, text: "first" }),
      msg({ id: "m2", ts: 2, kind: "recall", text: "Tin nhắn đã được thu hồi" }),
      msg({ id: "m3", ts: 3, kind: "call", text: "Cuộc gọi thoại" }),
      msg({
        id: "m4",
        ts: 4,
        kind: "photo",
        link_url: "https://cdn.example/a.jpg",
        link_title: "a.jpg",
      }),
    ];

    const selected = orderSelectedMessages(list, ["m4", "m1", "m2", "m3"], (m) => m.id);
    expect(selected.map((m) => m.id)).toEqual(["m1", "m2", "m3", "m4"]);

    const summary = summarizeSelection(selected);
    expect(summary.total).toBe(4);
    expect(summary.forwardable.map((m) => m.id)).toEqual(["m1", "m4"]);
    expect(summary.downloadable.map((d) => d.fileName)).toEqual(["a.jpg"]);
    expect(summary.deletable.map((m) => m.id)).toEqual(["m1", "m2", "m3", "m4"]);
  });

  it("rejects recalled messages from downloadable media and checks OA messages", () => {
    const recalledPhoto = msg({
      id: "r1",
      kind: "recall",
      link_url: "https://cdn.example/r.jpg",
    });
    expect(resolveDownloadableMedia(recalledPhoto)).toBeNull();
    expect(isForwardableMessage(recalledPhoto)).toBe(false);

    const oa = msg({ id: "oa1", kind: "oa" });
    expect(isForwardableMessage(oa)).toBe(false);
  });
});
