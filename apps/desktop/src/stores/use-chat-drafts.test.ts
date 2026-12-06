import { afterEach, beforeEach, describe, expect, it } from "bun:test";
import { hasVisibleDraftIndicator } from "@/shared/domain/thread-drafts";
import { threadDraftsStorageKey } from "@/shared/lib/thread-drafts-storage";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { dispatchCoreEvent } from "./core-event-router";
import { resetAccountSession } from "./session-reset";
import { useChatStore } from "./use-chat-store";

function makeMessage(id: string, text: string): ChatMessage {
  return {
    id,
    sender: "An",
    text,
    time: "10:00",
    is_outgoing: false,
    ts: 1000,
  };
}

function makeThread(id: string, messages: ChatMessage[] = []): Thread {
  return {
    id,
    name: `Thread ${id}`,
    avatar: "",
    phone: null,
    is_group: true,
    preview: "last",
    time: "10:00",
    messages,
    pinned_messages: [],
    unread: {
      unread_ids: [],
      marked_unread: false,
      muted: false,
      muted_until: null,
      last_seen_id: null,
      last_seen_react_id: null,
      unread_reaction: null,
      mention_ids: [],
    },
    presentation: {
      members: [],
      member_count: null,
      last_message_ts: 1000,
      last_message_id: "",
      last_sender: "An",
      last_sender_id: "",
      last_outgoing: false,
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
    },
  };
}

describe("useChatStore & CoreEvent thread draft lifecycle (QC-1..QC-4)", () => {
  let memStorage: Map<string, string>;

  beforeEach(() => {
    memStorage = new Map();
    (globalThis as unknown as { window?: { localStorage: unknown } }).window = {
      localStorage: {
        getItem: (key: string) => memStorage.get(key) ?? null,
        setItem: (key: string, value: string) => {
          memStorage.set(key, value);
        },
        removeItem: (key: string) => {
          memStorage.delete(key);
        },
      },
    };
    resetAccountSession();
  });

  afterEach(() => {
    resetAccountSession();
    delete (globalThis as unknown as { window?: unknown }).window;
  });

  it("restores text, pendingMentions, and reply target across thread switches and clears on send (QC-1)", () => {
    const msg1 = makeMessage("m1", "Xin chào");
    const t1 = makeThread("t1", [msg1]);
    const t2 = makeThread("t2", []);

    const chat = useChatStore.getState();
    chat.hydrateDrafts("uin-1");
    chat.setThreads([t1, t2]);
    chat.selectThread("t1");
    chat.setReplyingTo(msg1);
    chat.upsertThreadDraft("t1", {
      text: "Trả lời @An",
      replyToId: msg1.id,
      replyTo: msg1,
      pendingMentions: [{ uid: "u2", label: "An", start: 8, end: 11, type: 0 }],
    });

    chat.selectThread("t2");
    expect(useChatStore.getState().replyingTo).toBeNull();

    chat.selectThread("t1");
    const state = useChatStore.getState();
    expect(state.replyingTo?.id).toBe("m1");
    expect(state.draftsByThread.t1?.text).toBe("Trả lời @An");
    expect(state.draftsByThread.t1?.pendingMentions).toHaveLength(1);

    chat.clearThreadDraft("t1");
    expect(useChatStore.getState().draftsByThread.t1).toBeUndefined();
    expect(memStorage.has(threadDraftsStorageKey("uin-1"))).toBe(false);
  });

  it("ignores whitespace-only text without persisting or showing [Nháp] (QC-2)", () => {
    const chat = useChatStore.getState();
    chat.hydrateDrafts("uin-1");
    chat.upsertThreadDraft("t1", {
      text: "   \n\t ",
      replyToId: null,
      replyTo: null,
      pendingMentions: [],
    });

    expect(useChatStore.getState().draftsByThread.t1).toBeUndefined();
    expect(hasVisibleDraftIndicator(useChatStore.getState().draftsByThread.t1)).toBe(false);
    expect(memStorage.has(threadDraftsStorageKey("uin-1"))).toBe(false);
  });

  it("isolates per-account drafts across AccountSwitched and LoggedOut (QC-3)", () => {
    const chat = useChatStore.getState();
    chat.hydrateDrafts("uin-A");
    chat.upsertThreadDraft("t1", {
      text: "Nháp tài khoản A",
      replyToId: null,
      replyTo: null,
      pendingMentions: [],
    });

    dispatchCoreEvent({
      type: "AccountSwitched",
      payload: {
        uin: "uin-B",
        name: "User B",
        avatar: "",
        threads: [makeThread("t1")],
        contact_aliases: {},
      },
    });
    expect(useChatStore.getState().draftsByThread.t1).toBeUndefined();
    expect(memStorage.has(threadDraftsStorageKey("uin-A"))).toBe(true);

    dispatchCoreEvent({ type: "LoggedOut" });
    expect(useChatStore.getState().draftsByThread).toEqual({});
    expect(useChatStore.getState().activeDraftUin).toBeNull();
    expect(memStorage.has(threadDraftsStorageKey("uin-A"))).toBe(true);
  });

  it("recovers cleanly when persisted draft JSON is corrupted (QC-4)", () => {
    memStorage.set(threadDraftsStorageKey("uin-corrupt"), "{corrupt-json");
    useChatStore.getState().hydrateDrafts("uin-corrupt");
    expect(useChatStore.getState().draftsByThread).toEqual({});
  });

  it("clears stale reply target in active and background drafts when target is deleted or recalled", () => {
    const m1 = makeMessage("m1", "Tin 1");
    const m2 = makeMessage("m2", "Tin 2");
    const t1 = makeThread("t1", [m1]);
    const t2 = makeThread("t2", [m2]);

    const chat = useChatStore.getState();
    chat.hydrateDrafts("uin-1");
    chat.setThreads([t1, t2]);
    chat.upsertThreadDraft("t1", {
      text: "Nháp t1",
      replyToId: "m1",
      replyTo: m1,
      pendingMentions: [],
    });
    chat.upsertThreadDraft("t2", {
      text: "Nháp t2",
      replyToId: "m2",
      replyTo: m2,
      pendingMentions: [],
    });
    chat.selectThread("t2");
    expect(useChatStore.getState().replyingTo?.id).toBe("m2");

    chat.recallMessageLocal("t2", "m2", m2.ts);
    expect(useChatStore.getState().replyingTo).toBeNull();
    expect(useChatStore.getState().draftsByThread.t2?.replyToId).toBeNull();
    expect(useChatStore.getState().draftsByThread.t2?.text).toBe("Nháp t2");

    chat.deleteMessageLocal("t1", "m1", m1.ts);
    chat.selectThread("t1");
    expect(useChatStore.getState().replyingTo).toBeNull();
    expect(useChatStore.getState().draftsByThread.t1?.replyToId).toBeNull();
    expect(useChatStore.getState().draftsByThread.t1?.text).toBe("Nháp t1");
  });
});
