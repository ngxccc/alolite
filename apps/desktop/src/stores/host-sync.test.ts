import { afterEach, beforeEach, describe, expect, it } from "bun:test";
import { getIpcClient, resetIpcClient, setIpcClient } from "@/shared/api/ipc";
import type { Thread } from "@/shared/types/ipc.generated";
import { initStoreHostSync } from "./host-sync";
import { useChatStore } from "./use-chat-store";
import { useUIStore } from "./use-ui-store";

function makeThread(
  id: string,
  options: { unreadIds?: string[]; markedUnread?: boolean } = {},
): Thread {
  return {
    id,
    name: `Thread ${id}`,
    preview: "Hello",
    time: "10:00",
    avatar: null,
    phone: null,
    is_group: false,
    messages: [],
    pinned_messages: [],
    presentation: {
      members: [],
      member_count: null,
      last_message_ts: 1000,
      last_message_id: "",
      last_sender: "",
      last_sender_id: "",
      last_outgoing: false,
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
    },
    unread: {
      last_seen_id: null,
      unread_ids: options.unreadIds ?? [],
      mention_ids: [],
      marked_unread: options.markedUnread ?? false,
      muted: false,
      muted_until: null,
      last_seen_react_id: null,
      unread_reaction: null,
    },
  };
}

describe("initStoreHostSync", () => {
  beforeEach(() => {
    useChatStore.getState().resetChatSession();
    useUIStore.getState().setActiveSection("chat");
  });

  afterEach(() => {
    resetIpcClient();
    useChatStore.getState().resetChatSession();
    useUIStore.getState().setActiveSection("chat");
  });

  it("syncs derived activeThreadId on selectThread, setActiveSection, removeThreadLocal, and resetChatSession", () => {
    const activeCalls: (string | null)[] = [];
    setIpcClient({
      ...getIpcClient(),
      setActiveThread: (threadId) => {
        activeCalls.push(threadId);
        return Promise.resolve();
      },
    });

    const dispose = initStoreHostSync();
    try {
      useChatStore.getState().setThreads([makeThread("t-1"), makeThread("t-2")]);

      useChatStore.getState().selectThread("t-1");
      // Selecting the already-selected thread does not emit duplicate IPC calls.
      useChatStore.getState().selectThread("t-1");
      useUIStore.getState().setActiveSection("contacts");
      // Changing selectedThreadId while in contacts keeps activeThreadId as null.
      useChatStore.getState().selectThread("t-2");
      useUIStore.getState().setActiveSection("chat");
      useChatStore.getState().removeThreadLocal("t-2");
      useChatStore.getState().selectThread("t-1");
      useChatStore.getState().resetChatSession();

      expect(activeCalls).toEqual(["t-1", null, "t-2", null, "t-1", null]);
    } finally {
      dispose();
    }
  });

  it("calls markThreadReadLocal only when opening a thread with unread items or marked_unread", () => {
    const readCalls: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      setActiveThread: () => Promise.resolve(),
      markThreadReadLocal: (threadId) => {
        readCalls.push(threadId);
        return Promise.resolve();
      },
    });

    const dispose = initStoreHostSync();
    try {
      useChatStore
        .getState()
        .setThreads([
          makeThread("t-clean"),
          makeThread("t-unread-ids", { unreadIds: ["m-1"] }),
          makeThread("t-marked", { markedUnread: true }),
        ]);

      useChatStore.getState().selectThread("t-clean");
      useChatStore.getState().selectThread("t-unread-ids");
      useChatStore.getState().selectThread("t-marked");
      // Re-selecting a now-read thread does not re-trigger markThreadReadLocal.
      useChatStore.getState().selectThread("t-unread-ids");

      expect(readCalls).toEqual(["t-unread-ids", "t-marked"]);
    } finally {
      dispose();
    }
  });

  it("stops emitting IPC calls after cleanup is invoked", () => {
    const activeCalls: (string | null)[] = [];
    const readCalls: string[] = [];
    setIpcClient({
      ...getIpcClient(),
      setActiveThread: (threadId) => {
        activeCalls.push(threadId);
        return Promise.resolve();
      },
      markThreadReadLocal: (threadId) => {
        readCalls.push(threadId);
        return Promise.resolve();
      },
    });

    const dispose = initStoreHostSync();
    useChatStore.getState().setThreads([makeThread("t-1", { unreadIds: ["m-1"] })]);
    dispose();

    useChatStore.getState().selectThread("t-1");
    useUIStore.getState().setActiveSection("contacts");

    expect(activeCalls).toEqual([]);
    expect(readCalls).toEqual([]);
  });
});
