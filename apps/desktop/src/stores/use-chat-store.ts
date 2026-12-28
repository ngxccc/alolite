import type { ChatStoreState } from "./types";
export type {
  ChatBootstrapPayload,
  ChatStoreState,
  MemberDeliveryWatermark,
  PendingAttachment,
  ThreadSeenState,
} from "./types";
import { normalizeThreadDraft, resolveDraftReplyTarget } from "@/shared/domain/thread-drafts";
import { readThreadDrafts, writeThreadDrafts } from "@/shared/lib/thread-drafts-storage";
import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import {
  advanceUnreadSeenFromMessages,
  isThreadHidden,
  projectThreadsWithSettings,
  reconcileSentMessage,
  threadUnreadCount,
  trimThreadMessagesToBudget,
} from "@/shared/domain/threads";
import { pruneTypingEntries, TYPING_TTL_MS } from "@/shared/domain/typing";
import {
  buildThreadsIndex,
  clearTypingPruneTimer,
  hasActiveTypingTimer,
  revokeBlobUrl,
  syncThreadsIndex,
  syncTypingPruneTimer,
} from "./chat-store/helpers";
import { computeMergedThreadsUpdate } from "./chat-store/merge-threads";
import {
  applyClearUnreadReactionLocal,
  applyDeleteMessageLocal,
  applyReactToMessage,
  applyRecallMessageLocal,
  applyUpdateMessageDelivery,
} from "./chat-store/message-mutations";

export { hasActiveTypingTimer };

export function selectTotalUnreadCount(state: ChatStoreState): number {
  let total = 0;
  for (const thread of state.threads) {
    if (isThreadHidden(thread, state.threadSettings)) continue;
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
    threadGeneration: 0,
    threadFilter: "all",
    inboxTab: "priority",
    searchQuery: "",
    historyReachedStart: {},
    localHistoryPageByThread: {},
    renderLimitByThread: {},

    draftsByThread: {},
    activeDraftUin: null,
    replyingTo: null,
    forwardMsg: null,
    forwardBatch: [],
    selectionMode: false,
    selectedMsgKeys: [],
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

    typingByThread: {},
    seenByThread: {},
    memberDeliveryByThread: {},
    isSyncing: false,
    phoneSyncRunning: false,
    phoneSyncProgress: null,

    hydrateBootstrap: (payload) => {
      const currentSettings = get().threadSettings;
      const nextThreads = currentSettings
        ? projectThreadsWithSettings(payload.threads, currentSettings)
        : payload.threads;
      clearTypingPruneTimer();
      // Bypass Immer draft proxy traversal on bulk thread hydration.
      set({
        threads: nextThreads,
        threadsById: buildThreadsIndex(nextThreads),
        typingByThread: {},
        seenByThread: {},
        memberDeliveryByThread: {},
        selectedThreadId: null,
        threadGeneration: 0,
        replyingTo: null,
        forwardMsg: null,
        forwardBatch: [],
        selectionMode: false,
        selectedMsgKeys: [],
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
      clearTypingPruneTimer();
      const prevState = get();
      if (prevState.selectedThreadId !== threadId && prevState.pendingAttachment) {
        revokeBlobUrl(prevState.pendingAttachment.previewUrl);
      }
      set((state) => {
        const prevThreadId = state.selectedThreadId;
        const changed = prevThreadId !== threadId;
        state.selectedThreadId = threadId;
        state.typingByThread = {};
        state.quoteHighlightId = null;
        state.selectionMode = false;
        state.selectedMsgKeys = [];
        state.forwardBatch = [];
        if (changed) {
          state.threadGeneration += 1;
          state.pendingAttachment = null;
          state.annotationEditorOpen = false;
          if (prevThreadId) {
            const prevThread = state.threads.find((t) => t.id === prevThreadId);
            if (prevThread && prevThread.messages.length > 0) {
              prevThread.messages = [];
            }
            delete state.localHistoryPageByThread[prevThreadId];
            delete state.historyReachedStart[prevThreadId];
            delete state.renderLimitByThread[prevThreadId];
          }
        }
        const target = threadId ? state.threads.find((t) => t.id === threadId) : undefined;
        const draft = threadId ? state.draftsByThread[threadId] : undefined;
        state.replyingTo = resolveDraftReplyTarget(target, draft);
        if (target) {
          if (target.messages.length > 0) {
            target.messages = trimThreadMessagesToBudget(target.messages);
          }
          advanceUnreadSeenFromMessages(target);
          syncThreadsIndex(state);
        } else if (changed && prevThreadId) {
          syncThreadsIndex(state);
        }
      });
    },

    hydrateDrafts: (uin) => {
      const cleanUin = uin?.trim() || null;
      const loaded = cleanUin ? readThreadDrafts(cleanUin) : {};
      set((state) => {
        state.activeDraftUin = cleanUin;
        state.draftsByThread = loaded;
        if (state.selectedThreadId && !state.replyingTo) {
          const target = state.threadsById[state.selectedThreadId];
          state.replyingTo = resolveDraftReplyTarget(target, loaded[state.selectedThreadId]);
        }
      });
    },

    upsertThreadDraft: (threadId, draft) => {
      if (!threadId) return;
      const normalized = normalizeThreadDraft(draft);
      if (!normalized) {
        get().clearThreadDraft(threadId);
        return;
      }
      const existing = get().draftsByThread[threadId];
      if (
        existing &&
        existing.text === normalized.text &&
        existing.replyToId === normalized.replyToId &&
        existing.pendingMentions.length === normalized.pendingMentions.length &&
        existing.pendingMentions.every((m, idx) => {
          const other = normalized.pendingMentions[idx];
          if (!other) return false;
          return (
            m.uid === other.uid &&
            m.start === other.start &&
            m.end === other.end &&
            m.type === other.type &&
            m.label === other.label
          );
        })
      ) {
        return;
      }
      set((state) => {
        state.draftsByThread[threadId] = normalized;
        writeThreadDrafts(state.activeDraftUin, state.draftsByThread);
      });
    },

    clearThreadDraft: (threadId) => {
      if (!threadId || !get().draftsByThread[threadId]) return;
      set((state) => {
        delete state.draftsByThread[threadId];
        writeThreadDrafts(state.activeDraftUin, state.draftsByThread);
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
        if (msg) {
          state.forwardBatch = [];
        }
      }),

    setForwardBatch: (msgs) =>
      set((state) => {
        state.forwardBatch = msgs;
        if (msgs.length > 0) {
          state.forwardMsg = null;
        }
      }),

    enterSelectionMode: (initialMsgKey) =>
      set((state) => {
        state.selectionMode = true;
        state.selectedMsgKeys = initialMsgKey ? [initialMsgKey] : [];
      }),

    toggleMsgSelection: (msgKey) =>
      set((state) => {
        const idx = state.selectedMsgKeys.indexOf(msgKey);
        if (idx >= 0) {
          state.selectedMsgKeys.splice(idx, 1);
        } else {
          state.selectedMsgKeys.push(msgKey);
        }
      }),

    toggleMsgKeys: (msgKeys) =>
      set((state) => {
        if (msgKeys.length === 0) return;
        const selectedSet = new Set(state.selectedMsgKeys);
        const allSelected = msgKeys.every((key) => selectedSet.has(key));
        if (allSelected) {
          const removeSet = new Set(msgKeys);
          state.selectedMsgKeys = state.selectedMsgKeys.filter((key) => !removeSet.has(key));
        } else {
          for (const key of msgKeys) {
            if (!selectedSet.has(key)) {
              state.selectedMsgKeys.push(key);
              selectedSet.add(key);
            }
          }
        }
      }),

    selectAllMsgKeys: (msgKeys) =>
      set((state) => {
        state.selectionMode = true;
        state.selectedMsgKeys = [...msgKeys];
      }),

    clearSelectionMode: () =>
      set((state) => {
        state.selectionMode = false;
        state.selectedMsgKeys = [];
        state.forwardBatch = [];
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

    clearUnreadReactionLocal: (threadId, reactionId) =>
      set((state) => applyClearUnreadReactionLocal(state, threadId, reactionId)),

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
      const merged = computeMergedThreadsUpdate(get(), updates);
      if (!merged) return;
      set({
        threads: merged.nextThreads,
        threadsById: merged.nextById,
        selectedThreadId: merged.nextSelectedThreadId,
        ...(merged.activeThreadLost
          ? {
              selectionMode: false,
              selectedMsgKeys: [],
              forwardBatch: [],
              forwardMsg: null,
            }
          : {}),
        ...(merged.nextTypingByThread ? { typingByThread: merged.nextTypingByThread } : {}),
      });
      if (merged.nextTypingByThread) {
        syncTypingPruneTimer(merged.nextTypingByThread, () => get().pruneExpiredTyping(Date.now()));
      }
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

    updateMessageDelivery: (threadId, msgId, delivery, seenUids = [], deliveredUids = []) => {
      if (!threadId || !msgId) return;
      set((state) =>
        applyUpdateMessageDelivery(state, threadId, msgId, delivery, seenUids, deliveredUids),
      );
    },

    reactToMessage: (threadId, msgId, ts, reaction, revert = false) =>
      set((state) => applyReactToMessage(state, threadId, msgId, ts, reaction, revert)),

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
        let draftsChanged = false;
        for (const id of targets) {
          if (state.draftsByThread[id]) {
            delete state.draftsByThread[id];
            draftsChanged = true;
          }
          if (state.typingByThread[id]) {
            delete state.typingByThread[id];
          }
        }
        if (draftsChanged) {
          writeThreadDrafts(state.activeDraftUin, state.draftsByThread);
        }
        syncThreadsIndex(state);
        if (state.selectedThreadId && targets.has(state.selectedThreadId)) {
          state.selectedThreadId = null;
          state.infoDrawerOpen = false;
          state.replyingTo = null;
          state.forwardMsg = null;
          state.forwardBatch = [];
          state.selectionMode = false;
          state.selectedMsgKeys = [];
          state.pendingAttachment = null;
          state.annotationEditorOpen = false;
        }
      });
      syncTypingPruneTimer(get().typingByThread, () => get().pruneExpiredTyping(Date.now()));
    },

    deleteMessageLocal: (threadId, msgId, ts) =>
      set((state) => applyDeleteMessageLocal(state, threadId, msgId, ts)),

    recallMessageLocal: (threadId, msgId, ts) =>
      set((state) => applyRecallMessageLocal(state, threadId, msgId, ts)),

    clearAllMessagesLocal: () => {
      clearTypingPruneTimer();
      set({
        threads: [],
        threadsById: {},
        selectedThreadId: null,
        threadGeneration: get().threadGeneration + 1,
        historyReachedStart: {},
        localHistoryPageByThread: {},
        renderLimitByThread: {},
        typingByThread: {},
        replyingTo: null,
        forwardMsg: null,
        forwardBatch: [],
        selectionMode: false,
        selectedMsgKeys: [],
        filterStarredOnly: false,
        quoteHighlightId: null,
        infoDrawerOpen: false,
      });
    },

    applyMuteEvents: (events) =>
      set((state) => {
        for (const ev of events) {
          const thread = state.threads.find((t) => t.id === ev.thread_id);
          if (thread) {
            thread.presentation.muted = ev.muted;
            thread.unread.muted = ev.muted;
            thread.unread.muted_until = ev.muted_until ?? null;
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

    setTypingStatus: (threadId, senderId, isTyping, nowMs = Date.now(), ttlMs = TYPING_TTL_MS) => {
      if (!threadId || !senderId) return;
      set((state) => {
        const current = pruneTypingEntries(state.typingByThread[threadId] ?? [], nowMs).filter(
          (entry) => entry.senderId !== senderId,
        );
        if (isTyping) {
          current.push({ senderId, expiresAt: nowMs + ttlMs });
        }
        if (current.length === 0) {
          delete state.typingByThread[threadId];
        } else {
          state.typingByThread[threadId] = current;
        }
      });
      syncTypingPruneTimer(get().typingByThread, () => get().pruneExpiredTyping(Date.now()));
    },

    pruneExpiredTyping: (nowMs = Date.now()) => {
      set((state) => {
        for (const [tid, list] of Object.entries(state.typingByThread)) {
          const next = pruneTypingEntries(list, nowMs);
          if (next.length === 0) {
            delete state.typingByThread[tid];
          } else if (next.length !== list.length) {
            state.typingByThread[tid] = next;
          }
        }
      });
      syncTypingPruneTimer(get().typingByThread, () => get().pruneExpiredTyping(Date.now()));
    },

    clearAllTyping: () => {
      clearTypingPruneTimer();
      set({ typingByThread: {} });
    },

    resetChatSession: () => {
      clearTypingPruneTimer();
      const prev = get().pendingAttachment;
      if (prev) {
        revokeBlobUrl(prev.previewUrl);
      }
      set({
        threads: [],
        typingByThread: {},
        seenByThread: {},
        memberDeliveryByThread: {},
        threadSettings: null,
        threadsById: {},
        selectedThreadId: null,
        threadGeneration: 0,
        threadFilter: "all",
        inboxTab: "priority",
        searchQuery: "",
        historyReachedStart: {},
        localHistoryPageByThread: {},
        renderLimitByThread: {},
        draftsByThread: {},
        activeDraftUin: null,
        replyingTo: null,
        forwardMsg: null,
        forwardBatch: [],
        selectionMode: false,
        selectedMsgKeys: [],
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
