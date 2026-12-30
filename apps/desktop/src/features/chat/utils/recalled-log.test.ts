import { describe, expect, it } from "bun:test";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { collectRecalledMessages, mergeClearedKeys, resolveRecalledMediaUrl } from "./recalled-log";

function makeMsg(overrides: Partial<ChatMessage>): ChatMessage {
  return {
    id: "m1",
    client_message_id: null,
    sender: "Alice",
    sender_id: "u1",
    text: "hello",
    ts: 1000,
    is_outgoing: false,
    kind: "text",
    is_recalled: false,
    ...overrides,
  } as ChatMessage;
}

function makeThread(id: string, name: string, messages: ChatMessage[]): Thread {
  return {
    id,
    name,
    is_group: false,
    messages,
  } as Thread;
}

describe("recalled-log (#368)", () => {
  const threads: Thread[] = [
    makeThread("t1", "Alice", [
      makeMsg({ id: "1", text: "normal", ts: 100, is_recalled: false }),
      makeMsg({ id: "2", text: "recalled old", ts: 200, is_recalled: true }),
      makeMsg({
        id: "3",
        text: "recalled photo",
        ts: 400,
        is_recalled: true,
        link_url: "https://example.com/photo.jpg",
      }),
    ]),
    makeThread("t2", "Bob", [
      makeMsg({ id: "4", sender: "Bob", text: "recalled mid", ts: 300, is_recalled: true }),
      makeMsg({ id: "5", sender: "Bob", text: "kind recall", ts: 500, kind: "recall" }),
    ]),
  ];

  it("collects recalled messages globally sorted newest-first", () => {
    const all = collectRecalledMessages(threads);
    expect(all.map((e) => e.msg.id)).toEqual(["5", "3", "4", "2"]);
    expect(all[0]?.threadName).toBe("Bob");
  });

  it("filters recalled messages to a single conversation", () => {
    const single = collectRecalledMessages(threads, { threadId: "t1" });
    expect(single.map((e) => e.msg.id)).toEqual(["3", "2"]);
  });

  it("supports per-thread and global clear via dismissed keys", () => {
    const threadEntries = collectRecalledMessages(threads, { threadId: "t1" });
    const afterThreadClear = mergeClearedKeys(
      new Set(),
      threadEntries.map((e) => e.key),
    );
    expect(
      collectRecalledMessages(threads, { threadId: "t1", dismissedKeys: afterThreadClear }),
    ).toEqual([]);
    expect(
      collectRecalledMessages(threads, { dismissedKeys: afterThreadClear }).map((e) => e.msg.id),
    ).toEqual(["5", "4"]);

    const remaining = collectRecalledMessages(threads, { dismissedKeys: afterThreadClear });
    const afterGlobalClear = mergeClearedKeys(
      afterThreadClear,
      remaining.map((e) => e.key),
    );
    expect(collectRecalledMessages(threads, { dismissedKeys: afterGlobalClear })).toEqual([]);
  });

  it("resolves preserved media URL from link_thumb or image link_url", () => {
    expect(resolveRecalledMediaUrl(makeMsg({ link_thumb: "https://cdn/t.png" }))).toBe(
      "https://cdn/t.png",
    );
    expect(resolveRecalledMediaUrl(makeMsg({ link_url: "https://cdn/a.jpg?w=200" }))).toBe(
      "https://cdn/a.jpg?w=200",
    );
    expect(
      resolveRecalledMediaUrl(makeMsg({ link_url: "https://cdn/article", link_thumb: null })),
    ).toBeNull();
    expect(resolveRecalledMediaUrl(makeMsg({ link_thumb: "javascript:alert(1)" }))).toBeNull();
    expect(
      resolveRecalledMediaUrl(makeMsg({ link_url: "file:///etc/passwd.png", link_thumb: null })),
    ).toBeNull();
    expect(resolveRecalledMediaUrl(makeMsg({ link_url: "   ", link_thumb: null }))).toBeNull();
  });
});
