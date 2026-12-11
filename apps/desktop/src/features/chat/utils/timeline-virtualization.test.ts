import { describe, expect, it } from "bun:test";
import type { ChatMessage } from "@/shared/types/ipc.generated";
import type { ChatTimelineEntry } from "./photo-albums";
import {
  estimateTimelineEntrySize,
  findTimelineEntryIndex,
  getTimelineEntryKey,
} from "./timeline-virtualization";

function makeMsg(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: "m1",
    client_message_id: "cli_1",
    sender: "u1",
    text: "hello",
    time: "09:36",
    ts: 1_700_000_000_000,
    is_outgoing: false,
    ...overrides,
  };
}

describe("timeline-virtualization", () => {
  const textEntry: ChatTimelineEntry = {
    kind: "single",
    msg: makeMsg({ id: "m1", client_message_id: "cli_1" }),
    msgKey: "k_m1",
    showDivider: false,
    isGroupedWithPrev: false,
  };

  const photoWithDividerEntry: ChatTimelineEntry = {
    kind: "single",
    msg: makeMsg({
      id: "m2",
      client_message_id: "cli_2",
      text: "[Hình ảnh]",
      link_url: "https://cdn.example/m2.jpg",
      link_src: "Hình ảnh Zalo",
    }),
    msgKey: "k_m2",
    showDivider: true,
    isGroupedWithPrev: false,
  };

  const albumEntry: ChatTimelineEntry = {
    kind: "album",
    key: "album_1",
    showDivider: false,
    isGroupedWithPrev: false,
    items: [
      {
        msg: makeMsg({
          id: "m3",
          client_message_id: "cli_3",
          text: "[Hình ảnh]",
          link_url: "https://cdn.example/m3.jpg",
          link_src: "Hình ảnh Zalo",
        }),
        msgKey: "k_m3",
      },
      {
        msg: makeMsg({
          id: "m4",
          client_message_id: "cli_4",
          text: "[Hình ảnh]",
          link_url: "https://cdn.example/m4.jpg",
          link_src: "Hình ảnh Zalo",
        }),
        msgKey: "k_m4",
      },
    ],
  };

  const entries: ChatTimelineEntry[] = [textEntry, photoWithDividerEntry, albumEntry];

  it("extracts stable virtual keys for single and grouped entries", () => {
    expect(getTimelineEntryKey(textEntry)).toBe("k_m1");
    expect(getTimelineEntryKey(albumEntry)).toBe("album_1");
  });

  it("estimates taller heights for media, albums, and date dividers", () => {
    expect(estimateTimelineEntrySize(textEntry)).toBe(64);
    expect(estimateTimelineEntrySize(photoWithDividerEntry)).toBe(236);
    expect(estimateTimelineEntrySize(albumEntry)).toBe(220);
  });

  it("finds timeline entry index by primary key, message id, client_message_id, or album item", () => {
    expect(findTimelineEntryIndex(entries, "k_m1")).toBe(0);
    expect(findTimelineEntryIndex(entries, "missing", ["m2"])).toBe(1);
    expect(findTimelineEntryIndex(entries, "missing", ["cli_4"])).toBe(2);
    expect(findTimelineEntryIndex(entries, "k_m3")).toBe(2);
    expect(findTimelineEntryIndex(entries, "nonexistent", ["other"])).toBe(-1);
  });
});
