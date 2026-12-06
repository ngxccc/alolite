import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import {
  advanceUnreadSeenFromMessages,
  compareThreadOrder,
  createThreadProjectionContext,
  deleteMessageFromThread,
  mergeThreadInto,
  projectThreadWithContext,
  projectThreadsWithSettings,
  reconcileSentMessage,
  sortThreadsWithPinnedSet,
  type InboxTab,
  type ThreadPresentationSettings,
  threadUnreadCount,
} from "@/shared/domain/threads";
import type {
  ChatMessage,
  ConversationLabel,
  ConversationLabelsSnapshot,
  CoreEventDto,
  PinnedPackMeta,
  Thread,
} from "@/shared/types/ipc.generated";

type MuteEventItem = Extract<
  CoreEventDto,
  { type: "MuteEventsReceived" }
>["payload"]["events"][number];

export interface PendingAttachment {
  fileName: string;
  bytes: Uint8Array;
  previewUrl: string;
}

function revokeBlobUrl(url: string | undefined): void {
  if (url?.startsWith("blob:")) {
    URL.revokeObjectURL(url);
  }
}

export interface ChatBootstrapPayload {
  threads: Thread[];
  infoDrawerOpen: boolean;
  pinnedPacks: PinnedPackMeta[];
  isSyncing: boolean;
  phoneSyncRunning: boolean;
}

export interface ChatStoreState {
  threads: Thread[];
  threadSettings: ThreadPresentationSettings | null;
  threadsById: Record<string, Thread>;
  selectedThreadId: string | null;
  threadFilter: "all" | "direct" | "groups";
  inboxTab: InboxTab;
  searchQuery: string;
  historyReachedStart: Record<string, boolean | undefined>;
  localHistoryPageByThread: Record<
    string,
    { hasMore: boolean; beforeTs: number | null; beforeMsgId: string | null } | undefined
  >;
  renderLimitByThread: Record<string, number | undefined>;

  replyingTo: ChatMessage | null;
  forwardMsg: ChatMessage | null;
  pendingAttachment: PendingAttachment | null;
  screenshotCapturing: boolean;
  annotationEditorOpen: boolean;
  filterStarredOnly: boolean;
  quoteHighlightId: string | null;
  infoDrawerOpen: boolean;

  pinnedPacks: PinnedPackMeta[];
  conversationLabels: ConversationLabel[];
  conversationLabelsVersion: number;
  selectedLabelId: number | null;

  isSyncing: boolean;
  phoneSyncRunning: boolean;
  phoneSyncProgress: { current: number; total: number; stage?: string } | null;

  hydrateBootstrap: (payload: ChatBootstrapPayload) => void;
  setThreads: (threads: Thread[]) => void;
  selectThread: (threadId: string | null) => void;
  setThreadFilter: (filter: "all" | "direct" | "groups") => void;
  setInboxTab: (tab: InboxTab) => void;
  setSearchQuery: (query: string) => void;

  setReplyingTo: (msg: ChatMessage | null) => void;
  setForwardMsg: (msg: ChatMessage | null) => void;
  setPendingAttachment: (attachment: PendingAttachment | null) => void;
  clearPendingAttachment: () => void;
  setScreenshotCapturing: (capturing: boolean) => void;
  setAnnotationEditorOpen: (open: boolean) => void;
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
  applyThreadSettings: (settings: ThreadPresentationSettings | null) => void;
  setConversationLabels: (snapshot: ConversationLabelsSnapshot) => void;
  setSelectedLabelId: (labelId: number | null) => void;
  resetChatSession: () => void;

  setPinnedPacks: (packs: PinnedPackMeta[]) => void;

  setIsSyncing: (isSyncing: boolean) => void;
  setPhoneSyncRunning: (running: boolean) => void;
  setPhoneSyncProgress: (
    progress: { current: number; total: number; stage?: string } | null,
  ) => void;
}

function buildThreadsIndex(threads: readonly Thread[]): Record<string, Thread> {
  const next: Record<string, Thread> = {};
  for (const thread of threads) {
    next[thread.id] = thread;
  }
  return next;
}

function syncThreadsIndex(state: Pick<ChatStoreState, "threads" | "threadsById">): void {
  state.threadsById = buildThreadsIndex(state.threads);
}

export function selectTotalUnreadCount(state: ChatStoreState): number {
  let total = 0;
  for (const thread of state.threads) {
    total += threadUnreadCount(thread);
  }
  return total;
}

export const useChatStore = create<ChatStoreState>()(
  immer((set, get) => ({
    threads: [],
    threadSettings: null,
    threadsById: {},
    selectedThreadId: null,
    threadFilter: "all",
    inboxTab: "priority",
    searchQuery: "",
    historyReachedStart: {},
    localHistoryPageByThread: {},
    renderLimitByThread: {},

    replyingTo: null,
    forwardMsg: null,
    pendingAttachment: null,
    screenshotCapturing: false,
    annotationEditorOpen: false,
    filterStarredOnly: false,
    quoteHighlightId: null,
    infoDrawerOpen: false,

    pinnedPacks: [],
    conversationLabels: [],
    conversationLabelsVersion: 0,
    selectedLabelId: null,

    isSyncing: false,
    phoneSyncRunning: false,
    phoneSyncProgress: null,

    hydrateBootstrap: (payload) => {
      const currentSettings = get().threadSettings;
      const nextThreads = currentSettings
        ? projectThreadsWithSettings(payload.threads, currentSettings)
        : payload.threads;
      // Bypass Immer draft proxy traversal on bulk thread hydration.
      set({
        threads: nextThreads,
        threadsById: buildThreadsIndex(nextThreads),
        selectedThreadId: null,
        replyingTo: null,
        quoteHighlightId: null,
        infoDrawerOpen: payload.infoDrawerOpen,
        pinnedPacks: payload.pinnedPacks,
        isSyncing: payload.isSyncing,
        phoneSyncRunning: payload.phoneSyncRunning,
      });
    },

    setThreads: (threads) => {
      const currentSettings = get().threadSettings;
      const nextThreads = currentSettings
        ? projectThreadsWithSettings(threads, currentSettings)
        : threads;
      set({
        threads: nextThreads,
        threadsById: buildThreadsIndex(nextThreads),
      });
    },

    selectThread: (threadId) => {
      const prevState = get();
      if (prevState.selectedThreadId !== threadId && prevState.pendingAttachment) {
        revokeBlobUrl(prevState.pendingAttachment.previewUrl);
      }
      set((state) => {
        const changed = state.selectedThreadId !== threadId;
        state.selectedThreadId = threadId;
        state.replyingTo = null;
        state.quoteHighlightId = null;
        if (changed) {
          state.pendingAttachment = null;
          state.annotationEditorOpen = false;
        }
        if (threadId) {
          const target = state.threads.find((t) => t.id === threadId);
          if (target) {
            advanceUnreadSeenFromMessages(target);
            syncThreadsIndex(state);
          }
        }
      });
    },

    setThreadFilter: (filter) =>
      set((state) => {
        state.threadFilter = filter;
      }),

    setInboxTab: (tab) =>
      set((state) => {
        state.inboxTab = tab;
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

    setPendingAttachment: (attachment) => {
      const prev = get().pendingAttachment;
      if (prev && prev.previewUrl !== attachment?.previewUrl) {
        revokeBlobUrl(prev.previewUrl);
      }
      set({ pendingAttachment: attachment });
    },

    clearPendingAttachment: () => {
      const prev = get().pendingAttachment;
      if (prev) {
        revokeBlobUrl(prev.previewUrl);
      }
      set({ pendingAttachment: null, annotationEditorOpen: false });
    },

    setScreenshotCapturing: (capturing) =>
      set((state) => {
        state.screenshotCapturing = capturing;
      }),

    setAnnotationEditorOpen: (open) =>
      set((state) => {
        state.annotationEditorOpen = open;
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

    mergeThreadsUpdate: (updates) => {
      if (updates.length === 0) return;
      const state = get();
      const currentSettings = state.threadSettings;
      const projectionCtx = currentSettings ? createThreadProjectionContext(currentSettings) : null;
      const updatedById = new Map<string, Thread>();

      for (const incoming of updates) {
        if (!incoming.id || incoming.id === "0") continue;
        const existing = updatedById.get(incoming.id) ?? state.threadsById[incoming.id];
        let merged = existing ? mergeThreadInto(existing, incoming) : incoming;
        if (
          merged.id === state.selectedThreadId &&
          (merged.unread.unread_ids.length > 0 ||
            merged.unread.mention_ids.length > 0 ||
            merged.unread.marked_unread)
        ) {
          merged = {
            ...merged,
            unread: {
              ...merged.unread,
              unread_ids: [],
              mention_ids: [],
              marked_unread: false,
            },
          };
        }
        if (projectionCtx) {
          merged = projectThreadWithContext(merged, projectionCtx);
        }
        updatedById.set(incoming.id, merged);
      }

      if (updatedById.size === 0) return;

      let nextThreads = state.threads.slice();
      const nextById: Record<string, Thread> = { ...state.threadsById };
      const touchedIndices: number[] = [];
      let matchedExisting = 0;

      for (let i = 0; i < nextThreads.length; i += 1) {
        const current = nextThreads[i]!;
        const replacement = updatedById.get(current.id);
        if (replacement) {
          nextThreads[i] = replacement;
          nextById[current.id] = replacement;
          touchedIndices.push(i);
          matchedExisting += 1;
          if (matchedExisting === updatedById.size) break;
        }
      }

      if (matchedExisting < updatedById.size) {
        for (const [id, merged] of updatedById) {
          if (!Object.hasOwn(state.threadsById, id)) {
            touchedIndices.push(nextThreads.length);
            nextThreads.push(merged);
            nextById[id] = merged;
          }
        }
      }

      if (projectionCtx && nextThreads.length > 1) {
        let needsSort = false;
        for (const idx of touchedIndices) {
          const item = nextThreads[idx]!;
          if (
            idx > 0 &&
            compareThreadOrder(nextThreads[idx - 1]!, item, projectionCtx.pinnedSet) > 0
          ) {
            needsSort = true;
            break;
          }
          if (
            idx + 1 < nextThreads.length &&
            compareThreadOrder(item, nextThreads[idx + 1]!, projectionCtx.pinnedSet) > 0
          ) {
            needsSort = true;
            break;
          }
        }
        if (needsSort) {
          nextThreads = sortThreadsWithPinnedSet(nextThreads, projectionCtx.pinnedSet);
        }
      }

      const nextSelectedThreadId =
        state.selectedThreadId && Object.hasOwn(nextById, state.selectedThreadId)
          ? state.selectedThreadId
          : null;

      set({
        threads: nextThreads,
        threadsById: nextById,
        selectedThreadId: nextSelectedThreadId,
      });
    },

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
      const prevState = get();
      if (
        prevState.selectedThreadId &&
        targets.has(prevState.selectedThreadId) &&
        prevState.pendingAttachment
      ) {
        revokeBlobUrl(prevState.pendingAttachment.previewUrl);
      }
      set((state) => {
        state.threads = state.threads.filter((t) => !targets.has(t.id));
        syncThreadsIndex(state);
        if (state.selectedThreadId && targets.has(state.selectedThreadId)) {
          state.selectedThreadId = null;
          state.infoDrawerOpen = false;
          state.replyingTo = null;
          state.forwardMsg = null;
          state.pendingAttachment = null;
          state.annotationEditorOpen = false;
        }
      });
    },

    deleteMessageLocal: (threadId, msgId, ts) =>
      set((state) => {
        const idx = state.threads.findIndex((t) => t.id === threadId);
        if (idx === -1) return;
        const existing = state.threads[idx];
        if (!existing) return;
        state.threads[idx] = deleteMessageFromThread(existing, msgId, ts);
        if (msgId) {
          if (state.replyingTo?.id === msgId) state.replyingTo = null;
          if (state.forwardMsg?.id === msgId) state.forwardMsg = null;
          if (state.quoteHighlightId === msgId) state.quoteHighlightId = null;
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

    applyThreadSettings: (settings) => {
      const prevThreads = get().threads;
      if (!settings || prevThreads.length === 0) {
        set({ threadSettings: settings });
        return;
      }
      const nextThreads = projectThreadsWithSettings(prevThreads, settings);
      set({
        threadSettings: settings,
        threads: nextThreads,
        threadsById: buildThreadsIndex(nextThreads),
      });
    },

    resetChatSession: () => {
      const prev = get().pendingAttachment;
      if (prev) {
        revokeBlobUrl(prev.previewUrl);
      }
      set({
        threads: [],
        threadSettings: null,
        threadsById: {},
        selectedThreadId: null,
        threadFilter: "all",
        inboxTab: "priority",
        searchQuery: "",
        historyReachedStart: {},
        localHistoryPageByThread: {},
        renderLimitByThread: {},
        replyingTo: null,
        forwardMsg: null,
        pendingAttachment: null,
        screenshotCapturing: false,
        annotationEditorOpen: false,
        filterStarredOnly: false,
        quoteHighlightId: null,
        infoDrawerOpen: false,
        pinnedPacks: [],
        conversationLabels: [],
        conversationLabelsVersion: 0,
        selectedLabelId: null,
        isSyncing: false,
        phoneSyncRunning: false,
        phoneSyncProgress: null,
      });
    },

    setPinnedPacks: (packs) =>
      set((state) => {
        state.pinnedPacks = packs;
      }),

    setConversationLabels: (snapshot) =>
      set((state) => {
        state.conversationLabels = snapshot.labels;
        state.conversationLabelsVersion = snapshot.version;
        if (
          state.selectedLabelId !== null &&
          !snapshot.labels.some((l) => l.id === state.selectedLabelId)
        ) {
          state.selectedLabelId = null;
        }
      }),

    setSelectedLabelId: (labelId) =>
      set((state) => {
        state.selectedLabelId = labelId;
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
