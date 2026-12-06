import { afterEach, describe, expect, it } from "bun:test";
import { hasVisibleDraftIndicator, resolveDraftReplyTarget } from "@/shared/domain/thread-drafts";
import {
  readThreadDrafts,
  threadDraftsStorageKey,
  writeThreadDrafts,
} from "@/shared/lib/thread-drafts-storage";

function installMemoryLocalStorage() {
  const store = new Map<string, string>();
  const mockStorage = {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => {
      store.set(key, value);
    },
    removeItem: (key: string) => {
      store.delete(key);
    },
    clear: () => {
      store.clear();
    },
  };
  (globalThis as unknown as { window?: { localStorage: typeof mockStorage } }).window = {
    localStorage: mockStorage,
  };
  return store;
}

describe("thread-drafts storage and domain rules", () => {
  afterEach(() => {
    delete (globalThis as unknown as { window?: unknown }).window;
  });

  it("persists and isolates drafts per uin (QC-1, QC-3)", () => {
    installMemoryLocalStorage();
    writeThreadDrafts("1001", {
      t1: {
        text: "Chào @An",
        replyToId: "m1",
        replyTo: {
          id: "m1",
          sender: "An",
          text: "Hi",
          time: "10:00",
          is_outgoing: false,
          ts: 100,
        },
        pendingMentions: [{ uid: "u2", label: "An", start: 5, end: 8, type: 0 }],
        updatedAt: 1234,
      },
    });
    writeThreadDrafts("2002", {
      t1: {
        text: "Khác tài khoản",
        replyToId: null,
        replyTo: null,
        pendingMentions: [],
        updatedAt: 5678,
      },
    });

    expect(readThreadDrafts("1001").t1?.text).toBe("Chào @An");
    expect(readThreadDrafts("1001").t1?.pendingMentions).toHaveLength(1);
    expect(readThreadDrafts("2002").t1?.text).toBe("Khác tài khoản");
    expect(readThreadDrafts("")).toEqual({});
  });

  it("drops whitespace-only drafts without replyTo and hides [Nháp] indicator (QC-2)", () => {
    const store = installMemoryLocalStorage();
    writeThreadDrafts("1001", {
      t_ws: {
        text: "   \n\t  ",
        replyToId: null,
        replyTo: null,
        pendingMentions: [],
        updatedAt: 100,
      },
    });
    expect(store.has(threadDraftsStorageKey("1001"))).toBe(false);
    expect(readThreadDrafts("1001")).toEqual({});

    expect(
      hasVisibleDraftIndicator({
        text: "   \t ",
        replyToId: "m1",
        replyTo: {
          id: "m1",
          sender: "An",
          text: "Hi",
          time: "10:00",
          is_outgoing: false,
          ts: 100,
        },
        pendingMentions: [],
        updatedAt: 100,
      }),
    ).toBe(false);
    expect(
      hasVisibleDraftIndicator({
        text: "  hello ",
        replyToId: null,
        replyTo: null,
        pendingMentions: [],
        updatedAt: 100,
      }),
    ).toBe(true);
  });

  it("falls back cleanly on corrupted JSON or malformed entries without throwing (QC-4)", () => {
    const store = installMemoryLocalStorage();
    store.set(threadDraftsStorageKey("1001"), "{not valid json!!!");
    expect(readThreadDrafts("1001")).toEqual({});

    store.set(
      threadDraftsStorageKey("1001"),
      JSON.stringify({
        bad_num: 42,
        bad_text: { text: 123 },
        good: {
          text: "ok",
          replyToId: null,
          replyTo: null,
          pendingMentions: [{ uid: "u1", label: "A", start: 0, end: 2, type: 0 }, { bad: true }],
          updatedAt: 99,
        },
      }),
    );
    const loaded = readThreadDrafts("1001");
    expect(Object.keys(loaded)).toEqual(["good"]);
    expect(loaded.good?.pendingMentions).toHaveLength(1);
  });

  it("resolves live reply target, falls back to cached replyTo, and drops recalled targets", () => {
    const cached = {
      id: "m1",
      sender: "An",
      text: "Old",
      time: "10:00",
      is_outgoing: false,
      ts: 100,
    };
    const draft = {
      text: "reply",
      replyToId: "m1",
      replyTo: cached,
      pendingMentions: [],
      updatedAt: 100,
    };
    const recalledLive = { ...cached, is_recalled: true };
    expect(resolveDraftReplyTarget({ messages: [recalledLive] }, draft)).toBeNull();
    expect(resolveDraftReplyTarget({ messages: [] }, draft)?.id).toBe("m1");
  });
});
