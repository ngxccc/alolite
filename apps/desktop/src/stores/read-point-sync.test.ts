import { afterEach, beforeEach, describe, expect, it } from "bun:test";
import { getIpcClient, setIpcClient } from "@/shared/api/ipc";
import type { AppSettings, Thread } from "@/shared/types/ipc.generated";
import { isSeenStatusBlocked, markAllThreadsRead, syncThreadReadPoint } from "./read-point-sync";
import { useChatStore } from "./use-chat-store";
import { useSettingsStore } from "./use-settings-store";

function makeThread(overrides: Partial<Thread> = {}): Thread {
  return {
    id: "t-1",
    name: "Alice",
    is_group: false,
    preview: "hello",
    time: "10:00",
    last_ts: 1_700_000_000_000,
    unread: {
      unread_ids: ["1001"],
      mention_ids: [],
      marked_unread: false,
      last_seen_id: "999",
    },
    messages: [
      {
        id: "1001",
        sender: "t-1",
        text: "hello",
        time: "10:00",
        is_outgoing: false,
        ts: 1_700_000_000_000,
      },
    ],
    pinned_messages: [],
    presentation: {
      pinned: false,
      muted: false,
      hidden: false,
      archived: false,
      members: [],
    },
    ...overrides,
  } as Thread;
}

function makeSettings(patch: Partial<AppSettings> = {}): AppSettings {
  return {
    block_seen: false,
    show_seen_status: true,
    pinned_threads: [],
    hidden_threads: [],
    archived_threads: [],
    muted_threads: {},
    preserve_recalled_messages: true,
    ...patch,
  } as AppSettings;
}

describe("read-point-sync", () => {
  const originalClient = getIpcClient();
  let markLocalCalls: string[] = [];
  let sendSeenCalls: { id: string; isGroup: boolean; msgId: string }[] = [];

  beforeEach(() => {
    markLocalCalls = [];
    sendSeenCalls = [];
    setIpcClient({
      ...originalClient,
      markThreadReadLocal: (id: string) => {
        markLocalCalls.push(id);
        return Promise.resolve();
      },
      sendSeen: (id: string, isGroup: boolean, msgId: string) => {
        sendSeenCalls.push({ id, isGroup, msgId });
        return Promise.resolve();
      },
    });
    useSettingsStore.getState().setSettings(makeSettings());
    useChatStore.getState().resetChatSession();
  });

  afterEach(() => {
    setIpcClient(originalClient);
    useChatStore.getState().resetChatSession();
  });

  it("evaluates block_seen and show_seen_status consistently", () => {
    expect(isSeenStatusBlocked(null)).toBe(false);
    expect(isSeenStatusBlocked(makeSettings({ block_seen: false, show_seen_status: true }))).toBe(
      false,
    );
    expect(isSeenStatusBlocked(makeSettings({ block_seen: true, show_seen_status: true }))).toBe(
      true,
    );
    expect(isSeenStatusBlocked(makeSettings({ block_seen: false, show_seen_status: false }))).toBe(
      true,
    );
  });

  it("suppresses sendSeen while still marking thread read locally when block_seen is enabled", () => {
    useSettingsStore.getState().setSettings(makeSettings({ block_seen: true }));
    const thread = makeThread({ id: "u-blocked" });
    useChatStore.getState().setThreads([thread]);

    syncThreadReadPoint(thread, { clearLocalStore: true });

    expect(markLocalCalls).toEqual(["u-blocked"]);
    expect(sendSeenCalls).toEqual([]);
    expect(useChatStore.getState().threadsById["u-blocked"]?.unread.unread_ids).toEqual([]);
  });

  it("marks all unread threads read locally and obeys show_seen_status=false", () => {
    useSettingsStore.getState().setSettings(makeSettings({ show_seen_status: false }));
    const t1 = makeThread({ id: "t-unread" });
    const t2 = makeThread({
      id: "t-clean",
      unread: { ...t1.unread, unread_ids: [], marked_unread: false, last_seen_id: "1001" },
    });
    useChatStore.getState().setThreads([t1, t2]);

    markAllThreadsRead();

    expect(markLocalCalls).toEqual(["t-unread"]);
    expect(sendSeenCalls).toEqual([]);
    expect(useChatStore.getState().threadsById["t-unread"]?.unread.unread_ids).toEqual([]);
  });

  it("dispatches sendSeen with newest numeric message id when privacy allows", () => {
    const thread = makeThread({ id: "g-42", is_group: true });
    syncThreadReadPoint(thread);

    expect(markLocalCalls).toEqual(["g-42"]);
    expect(sendSeenCalls).toEqual([{ id: "g-42", isGroup: true, msgId: "1001" }]);
  });
});
