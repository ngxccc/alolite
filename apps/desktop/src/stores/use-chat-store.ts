import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import {
  advanceUnreadSeenFromMessages,
  mergeThreadInto,
  reconcileSentMessage,
  sortThreads,
  threadUnreadCount,
} from "@/shared/domain/threads";
import { normalizeTsMs } from "@/shared/utils/text";
import type {
  AppSettings,
  ChatMessage,
  CoreEventDto,
  PinnedPackMeta,
  Thread,
} from "@/shared/types/ipc.generated";

type MuteEventItem = Extract<
  CoreEventDto,
  { type: "MuteEventsReceived" }
>["payload"]["events"][number];

export interface ChatStoreState {
  threads: Thread[];
  settingsSnapshot: AppSettings | null;
  threadsById: Record<string, Thread>;
  selectedThreadId: string | null;
  threadFilter: "all" | "direct" | "groups";
  searchQuery: string;
  historyReachedStart: Record<string, boolean | undefined>;
  localHistoryPageByThread: Record<
    string,
    { hasMore: boolean; beforeTs: number | null; beforeMsgId: string | null } | undefined
  >;
  renderLimitByThread: Record<string, number | undefined>;

  replyingTo: ChatMessage | null;
  forwardMsg: ChatMessage | null;
  filterStarredOnly: boolean;
  quoteHighlightId: string | null;
  infoDrawerOpen: boolean;

  pinnedPacks: PinnedPackMeta[];

  isSyncing: boolean;
  phoneSyncRunning: boolean;
  phoneSyncProgress: { current: number; total: number; stage?: string } | null;

  setThreads: (threads: Thread[]) => void;
  selectThread: (threadId: string | null) => void;
  setThreadFilter: (filter: "all" | "direct" | "groups") => void;
  setSearchQuery: (query: string) => void;

  setReplyingTo: (msg: ChatMessage | null) => void;
  setForwardMsg: (msg: ChatMessage | null) => void;
  toggleFilterStarredOnly: () => void;
  setQuoteHighlightId: (id: string | null) => void;
  setInfoDrawerOpen: (open: boolean) => void;
  toggleInfoDrawer: () => void;

  markThreadRead: (threadId: string) => void;
  setRenderLimit: (threadId: string, limit: number) => void;
  expandRenderLimit: (threadId: string, step?: number) => void;
  setHistoryReachedStart: (threadId: string, reached: boolean) => void;
  setLocalHistoryPage: (
    threadId: string,
    page: { hasMore: boolean; beforeTs: number | null; beforeMsgId: string | null },
  ) => void;
  toggleLocalStar: (threadId: string, msgId: string) => void;

  mergeThreadsUpdate: (updates: Thread[]) => void;
  reconcileSentMessageInThread: (threadId: string, msg: ChatMessage) => void;
  reactToMessage: (
    threadId: string,
    msgId: string | null | undefined,
    ts: number,
    reaction: string,
    revert?: boolean,
  ) => void;
  removeThreadLocal: (threadId: string, aliases?: string[]) => void;
  deleteMessageLocal: (threadId: string, msgId: string | null | undefined, ts: number) => void;
  recallMessageLocal: (threadId: string, msgId: string | null | undefined, ts: number) => void;
  clearAllMessagesLocal: () => void;
  applyMuteEvents: (events: MuteEventItem[]) => void;
  setSettingsSnapshot: (settings: AppSettings | null) => void;
  applySettingsSync: (settings: AppSettings) => void;
  resetChatSession: () => void;

  setPinnedPacks: (packs: PinnedPackMeta[]) => void;

  setIsSyncing: (isSyncing: boolean) => void;
  setPhoneSyncRunning: (running: boolean) => void;
  setPhoneSyncProgress: (
    progress: { current: number; total: number; stage?: string } | null,
  ) => void;
}

function syncThreadsIndex(state: Pick<ChatStoreState, "threads" | "threadsById">): void {
  const next: Record<string, Thread> = {};
  for (const thread of state.threads) {
    next[thread.id] = thread;
  }
  state.threadsById = next;
}

export function selectTotalUnreadCount(state: ChatStoreState): number {
  let total = 0;
  for (const thread of state.threads) {
    total += threadUnreadCount(thread);
  }
  return total;
}

export const useChatStore = create<ChatStoreState>()(
  immer((set) => ({
    threads: [],
    settingsSnapshot: null,
    threadsById: {},
    selectedThreadId: null,
    threadFilter: "all",
    searchQuery: "",
    historyReachedStart: {},
    localHistoryPageByThread: {},
    renderLimitByThread: {},

    replyingTo: null,
    forwardMsg: null,
    filterStarredOnly: false,
    quoteHighlightId: null,
    infoDrawerOpen: false,

    pinnedPacks: [],

    isSyncing: false,
    phoneSyncRunning: false,
    phoneSyncProgress: null,

    setThreads: (threads) =>
      set((state) => {
        state.threads = threads;
        syncThreadsIndex(state);
      }),

    selectThread: (threadId) =>
      set((state) => {
        state.selectedThreadId = threadId;
        state.replyingTo = null;
        state.quoteHighlightId = null;
        if (threadId) {
          const target = state.threads.find((t) => t.id === threadId);
          if (target) {
            advanceUnreadSeenFromMessages(target);
            syncThreadsIndex(state);
          }
        }
      }),

    setThreadFilter: (filter) =>
      set((state) => {
        state.threadFilter = filter;
      }),

    setSearchQuery: (query) =>
      set((state) => {
        state.searchQuery = query;
      }),

    setReplyingTo: (msg) =>
      set((state) => {
        state.replyingTo = msg;
      }),

    setForwardMsg: (msg) =>
      set((state) => {
        state.forwardMsg = msg;
      }),

    toggleFilterStarredOnly: () =>
      set((state) => {
        state.filterStarredOnly = !state.filterStarredOnly;
      }),

    setQuoteHighlightId: (id) =>
      set((state) => {
        state.quoteHighlightId = id;
      }),

    setInfoDrawerOpen: (open) =>
      set((state) => {
        state.infoDrawerOpen = open;
      }),

    toggleInfoDrawer: () =>
      set((state) => {
        state.infoDrawerOpen = !state.infoDrawerOpen;
      }),

    markThreadRead: (threadId) =>
      set((state) => {
        const target = state.threads.find((t) => t.id === threadId);
        if (target) {
          advanceUnreadSeenFromMessages(target);
          syncThreadsIndex(state);
        }
      }),

    setRenderLimit: (threadId, limit) =>
      set((state) => {
        state.renderLimitByThread[threadId] = limit;
      }),

    expandRenderLimit: (threadId, step = 150) =>
      set((state) => {
        const cur = state.renderLimitByThread[threadId] ?? 150;
        state.renderLimitByThread[threadId] = cur + step;
      }),

    setHistoryReachedStart: (threadId, reached) =>
      set((state) => {
        state.historyReachedStart[threadId] = reached;
      }),

    setLocalHistoryPage: (threadId, page) =>
      set((state) => {
        state.localHistoryPageByThread[threadId] = page;
      }),

    toggleLocalStar: (threadId, msgId) =>
      set((state) => {
        const thread = state.threads.find((t) => t.id === threadId);
        if (!thread) return;
        const msg = thread.messages.find((m) => m.id === msgId);
        if (msg) {
          msg.is_starred = !msg.is_starred;
          syncThreadsIndex(state);
        }
      }),

    mergeThreadsUpdate: (updates) =>
      set((state) => {
        if (updates.length === 0) return;
        const currentSettings = state.settingsSnapshot;
        const pinnedSet = currentSettings ? new Set(currentSettings.pinned_threads) : null;
        const byId = new Map(state.threads.map((t) => [t.id, t]));
        for (const incoming of updates) {
          if (!incoming.id || incoming.id === "0") continue;
          const existing = byId.get(incoming.id);
          if (existing) {
            const merged = mergeThreadInto(existing, incoming);
            if (pinnedSet) {
              merged.presentation.pinned = pinnedSet.has(merged.id);
            }
            if (incoming.id === state.selectedThreadId) {
              merged.unread.unread_ids = [];
              merged.unread.mention_ids = [];
              merged.unread.marked_unread = false;
            }
            byId.set(incoming.id, merged);
          } else {
            const nextThread = pinnedSet
              ? {
                  ...incoming,
                  presentation: {
                    ...incoming.presentation,
                    pinned: pinnedSet.has(incoming.id),
                  },
                }
              : incoming;
            if (nextThread.id === state.selectedThreadId) {
              nextThread.unread.unread_ids = [];
              nextThread.unread.mention_ids = [];
              nextThread.unread.marked_unread = false;
            }
            byId.set(nextThread.id, nextThread);
          }
        }
        const rawList = Array.from(byId.values());
        const sorted = currentSettings ? sortThreads(rawList, currentSettings) : rawList;
        state.threads = sorted;
        syncThreadsIndex(state);
        state.selectedThreadId =
          state.selectedThreadId && sorted.some((t) => t.id === state.selectedThreadId)
            ? state.selectedThreadId
            : null;
      }),

    reconcileSentMessageInThread: (threadId, msg) =>
      set((state) => {
        const idx = state.threads.findIndex((t) => t.id === threadId);
        if (idx === -1) return;
        const existing = state.threads[idx];
        if (existing) {
          state.threads[idx] = reconcileSentMessage(existing, msg);
          syncThreadsIndex(state);
        }
      }),

    reactToMessage: (threadId, msgId, ts, reaction, revert = false) =>
      set((state) => {
        const thread = state.threads.find((t) => t.id === threadId);
        if (!thread) return;
        for (const m of thread.messages) {
          const matches = (msgId && m.id === msgId) || (!msgId && m.ts === ts);
          if (!matches) continue;
          const current = m.reactions ?? [];
          if (revert) {
            m.reactions = current.filter((r) => r !== reaction);
          } else if (!current.includes(reaction)) {
            m.reactions = [...current, reaction];
          }
        }
        syncThreadsIndex(state);
      }),

    removeThreadLocal: (threadId, aliases = []) => {
      const targets = new Set([threadId, ...aliases]);
      set((state) => {
        state.threads = state.threads.filter((t) => !targets.has(t.id));
        syncThreadsIndex(state);
        if (state.selectedThreadId && targets.has(state.selectedThreadId)) {
          state.selectedThreadId = null;
          state.infoDrawerOpen = false;
          state.replyingTo = null;
          state.forwardMsg = null;
        }
      });
    },

    deleteMessageLocal: (threadId, msgId, ts) =>
      set((state) => {
        const thread = state.threads.find((t) => t.id === threadId);
        if (!thread) return;
        const before = thread.messages.length;
        thread.messages = thread.messages.filter(
          (m) => !((msgId && m.id === msgId) || (!msgId && m.ts === ts)),
        );
        if (msgId) {
          thread.unread.unread_ids = thread.unread.unread_ids.filter((id) => id !== msgId);
          thread.unread.mention_ids = thread.unread.mention_ids.filter((id) => id !== msgId);
        }
        const removed = thread.messages.length !== before;
        let newest: ChatMessage | undefined;
        let newestTs = -1;
        for (const m of thread.messages) {
          const tsMs = normalizeTsMs(m.ts);
          if (!newest || tsMs >= newestTs) {
            newest = m;
            newestTs = tsMs;
          }
        }
        const summaryStale =
          (Boolean(msgId) && thread.presentation.last_message_id === msgId) ||
          (removed &&
            (!newest ||
              newest.id !== thread.presentation.last_message_id ||
              newest.ts !== thread.presentation.last_message_ts));
        if (summaryStale) {
          if (newest) {
            thread.preview = newest.text.replace(/\n/g, " ");
            thread.time = newest.time;
            thread.presentation.last_message_ts = newest.ts;
            thread.presentation.last_message_id = newest.id;
            thread.presentation.last_sender = newest.sender;
            thread.presentation.last_sender_id = newest.sender_id ?? "";
            thread.presentation.last_outgoing = newest.is_outgoing;
          } else {
            thread.preview = "";
            thread.time = "";
            thread.presentation.last_message_ts = 0;
            thread.presentation.last_message_id = "";
            thread.presentation.last_sender = "";
            thread.presentation.last_sender_id = "";
            thread.presentation.last_outgoing = false;
          }
        }
        syncThreadsIndex(state);
      }),

    recallMessageLocal: (threadId, msgId, ts) =>
      set((state) => {
        const thread = state.threads.find((t) => t.id === threadId);
        if (!thread) return;
        for (const m of thread.messages) {
          const matches = (msgId && m.id === msgId) || (!msgId && m.ts === ts);
          if (!matches) continue;
          m.text = "[Tin nhắn đã thu hồi]";
          m.sticker_id = undefined;
          m.link_url = undefined;
          m.link_thumb = undefined;
        }
        syncThreadsIndex(state);
      }),

    clearAllMessagesLocal: () =>
      set((state) => {
        for (const t of state.threads) {
          t.messages = [];
        }
        syncThreadsIndex(state);
      }),

    applyMuteEvents: (events) =>
      set((state) => {
        for (const ev of events) {
          const thread = state.threads.find((t) => t.id === ev.thread_id);
          if (thread) {
            thread.presentation.muted = ev.muted;
            thread.unread.muted = ev.muted;
            thread.unread.muted_until = ev.muted_until;
          }
        }
        syncThreadsIndex(state);
      }),

    setSettingsSnapshot: (settings) =>
      set((state) => {
        state.settingsSnapshot = settings;
      }),

    applySettingsSync: (settings) =>
      set((state) => {
        state.settingsSnapshot = settings;
        const pinnedSet = new Set(settings.pinned_threads);
        const hiddenSet = new Set(settings.hidden_threads);
        const nowUnix = Math.floor(Date.now() / 1000);
        for (const t of state.threads) {
          t.presentation.pinned = pinnedSet.has(t.id);
          t.presentation.hidden = hiddenSet.has(t.id);
          const until = settings.muted_threads[t.id];
          if (until === -1 || (typeof until === "number" && until > nowUnix)) {
            t.presentation.muted = true;
            t.unread.muted = true;
            t.unread.muted_until = until > 0 ? until : null;
          } else {
            t.presentation.muted = false;
            t.unread.muted = false;
            t.unread.muted_until = null;
          }
        }
        state.threads = sortThreads(state.threads, settings);
        syncThreadsIndex(state);
      }),

    resetChatSession: () =>
      set((state) => {
        state.threads = [];
        syncThreadsIndex(state);
        state.selectedThreadId = null;
        state.historyReachedStart = {};
        state.localHistoryPageByThread = {};
        state.renderLimitByThread = {};
        state.replyingTo = null;
        state.forwardMsg = null;
        state.quoteHighlightId = null;
      }),

    setPinnedPacks: (packs) =>
      set((state) => {
        state.pinnedPacks = packs;
      }),

    setIsSyncing: (isSyncing) =>
      set((state) => {
        state.isSyncing = isSyncing;
      }),

    setPhoneSyncRunning: (running) =>
      set((state) => {
        state.phoneSyncRunning = running;
      }),

    setPhoneSyncProgress: (progress) =>
      set((state) => {
        state.phoneSyncProgress = progress;
      }),
  })),
);
