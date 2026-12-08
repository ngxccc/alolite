import {
  normalizeThreadDraft,
  resolveDraftReplyTarget,
  type ThreadDraft,
  type ThreadDraftInput,
} from "@/shared/domain/thread-drafts";
import { readThreadDrafts, writeThreadDrafts } from "@/shared/lib/thread-drafts-storage";
import {
  formatThreadMessagePreview,
  hasOriginalMessageContent,
  mergeDeliveryState,
  RECALLED_PLACEHOLDER,
} from "@/shared/domain/messages";
import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import {
  advanceUnreadSeenFromMessages,
  compareNumericIds,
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
  trimThreadMessagesToBudget,
} from "@/shared/domain/threads";
import {
  getNextTypingExpiryMs,
  pruneTypingEntries,
  TYPING_TIMER_BUFFER_MS,
  TYPING_TTL_MS,
  type TypingEntry,
} from "@/shared/domain/typing";
import type {
  ChatMessage,
  ConversationLabel,
  ConversationLabelsSnapshot,
  CoreEventDto,
  DeliveryState,
  PinnedPackMeta,
  Thread,
} from "@/shared/types/ipc.generated";

type MuteEventItem = Extract<
  CoreEventDto,
  { type: "MuteEventsReceived" }
>["payload"]["events"][number];

let typingPruneTimer: ReturnType<typeof setTimeout> | null = null;

function clearTypingPruneTimer(): void {
  if (typingPruneTimer !== null) {
    clearTimeout(typingPruneTimer);
    typingPruneTimer = null;
  }
}

function syncTypingPruneTimer(
  typingByThread: Readonly<Record<string, readonly TypingEntry[]>>,
  onExpire: () => void,
): void {
  clearTypingPruneTimer();
  const earliest = getNextTypingExpiryMs(typingByThread);
  if (earliest === null) return;
  const delay = Math.max(0, earliest - Date.now()) + TYPING_TIMER_BUFFER_MS;
  typingPruneTimer = setTimeout(() => {
    typingPruneTimer = null;
    onExpire();
  }, delay);
}

export function hasActiveTypingTimer(): boolean {
  return typingPruneTimer !== null;
}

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

export interface ThreadSeenState {
  msgId: string;
  uids: string[];
}

export interface MemberDeliveryWatermark {
  deliveredMsgId?: string;
  seenMsgId?: string;
}

export interface ChatStoreState {
  threads: Thread[];
  typingByThread: Record<string, TypingEntry[]>;
  seenByThread: Record<string, ThreadSeenState>;
  memberDeliveryByThread: Record<string, Record<string, MemberDeliveryWatermark>>;
  threadSettings: ThreadPresentationSettings | null;
  threadsById: Record<string, Thread>;
  selectedThreadId: string | null;
  threadGeneration: number;
  threadFilter: "all" | "direct" | "groups";
  inboxTab: InboxTab;
  searchQuery: string;
  historyReachedStart: Record<string, boolean | undefined>;
  localHistoryPageByThread: Record<
    string,
    { hasMore: boolean; beforeTs: number | null; beforeMsgId: string | null } | undefined
  >;
  renderLimitByThread: Record<string, number | undefined>;

  draftsByThread: Record<string, ThreadDraft | undefined>;
  activeDraftUin: string | null;
  replyingTo: ChatMessage | null;
  forwardMsg: ChatMessage | null;
  forwardBatch: ChatMessage[];
  selectionMode: boolean;
  selectedMsgKeys: string[];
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

  hydrateDrafts: (uin: string | null) => void;
  upsertThreadDraft: (threadId: string, draft: ThreadDraftInput) => void;
  clearThreadDraft: (threadId: string) => void;
  setReplyingTo: (msg: ChatMessage | null) => void;
  setForwardMsg: (msg: ChatMessage | null) => void;
  setForwardBatch: (msgs: ChatMessage[]) => void;
  enterSelectionMode: (initialMsgKey?: string) => void;
  toggleMsgSelection: (msgKey: string) => void;
  toggleMsgKeys: (msgKeys: string[]) => void;
  selectAllMsgKeys: (msgKeys: string[]) => void;
  clearSelectionMode: () => void;
  setPendingAttachment: (attachment: PendingAttachment | null) => void;
  clearPendingAttachment: () => void;
  setScreenshotCapturing: (capturing: boolean) => void;
  setAnnotationEditorOpen: (open: boolean) => void;
  toggleFilterStarredOnly: () => void;
  setQuoteHighlightId: (id: string | null) => void;
  setInfoDrawerOpen: (open: boolean) => void;
  toggleInfoDrawer: () => void;

  markThreadRead: (threadId: string) => void;
  clearUnreadReactionLocal: (threadId: string, reactionId: string) => void;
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
  updateMessageDelivery: (
    threadId: string,
    msgId: string,
    delivery: DeliveryState,
    seenUids?: readonly string[],
    deliveredUids?: readonly string[],
  ) => void;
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
  setTypingStatus: (
    threadId: string,
    senderId: string,
    isTyping: boolean,
    nowMs?: number,
    ttlMs?: number,
  ) => void;
  pruneExpiredTyping: (nowMs?: number) => void;
  clearAllTyping: () => void;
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
      set((state) => {
        const target = state.threads.find((t) => t.id === threadId);
        if (!target) return;
        const point = reactionId.trim();
        if (point) {
          const cur = target.unread.last_seen_react_id;
          const cmpCur = cur ? compareNumericIds(point, cur) : null;
          if (!cur || cmpCur === null || cmpCur >= 0) {
            target.unread.last_seen_react_id = point;
          }
          const active = target.unread.unread_reaction;
          if (active) {
            const cmpActive = active.reaction_id
              ? compareNumericIds(active.reaction_id, point)
              : null;
            if (cmpActive === null || cmpActive <= 0) {
              target.unread.unread_reaction = null;
            }
          }
        } else {
          target.unread.unread_reaction = null;
        }
        syncThreadsIndex(state);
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
      const groupByBareId = new Map<string, Thread>();
      for (const t of state.threads) {
        if (t.is_group) {
          groupByBareId.set(t.id.replace(/^(?:group_|g)/, ""), t);
        }
      }

      for (const incoming of updates) {
        if (!incoming.id || incoming.id === "0") continue;
        const bareGroupId = incoming.is_group ? incoming.id.replace(/^(?:group_|g)/, "") : null;
        const existing =
          updatedById.get(incoming.id) ??
          state.threadsById[incoming.id] ??
          (bareGroupId ? groupByBareId.get(bareGroupId) : undefined);
        const canonicalId = existing?.id ?? incoming.id;
        let merged = existing
          ? mergeThreadInto(
              existing,
              { ...incoming, id: canonicalId },
              currentSettings?.preserve_recalled_messages ?? true,
            )
          : incoming;
        const isWindowActivelyViewed =
          typeof document === "undefined" ||
          (!document.hidden && (typeof document.hasFocus !== "function" || document.hasFocus()));
        if (
          isWindowActivelyViewed &&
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
        if (merged.messages.length > 0) {
          const trimmed = trimThreadMessagesToBudget(merged.messages);
          if (trimmed !== merged.messages) {
            merged = { ...merged, messages: trimmed };
          }
        }
        if (projectionCtx) {
          merged = projectThreadWithContext(merged, projectionCtx);
        }
        updatedById.set(canonicalId, merged);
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

      const activeThreadLost = nextSelectedThreadId !== state.selectedThreadId;
      let nextTypingByThread: Record<string, TypingEntry[]> | null = null;
      for (const incoming of updates) {
        if (incoming.messages.length === 0) continue;
        const currentTyping = (nextTypingByThread ?? state.typingByThread)[incoming.id];
        if (!currentTyping || currentTyping.length === 0) continue;
        const prevThread = state.threadsById[incoming.id];
        const prevMsgIds = prevThread
          ? new Set(prevThread.messages.map((m) => m.id).filter(Boolean))
          : null;
        const freshIncoming = incoming.messages.filter(
          (m) => !m.is_outgoing && (!prevMsgIds || !m.id || !prevMsgIds.has(m.id)),
        );
        if (freshIncoming.length === 0) continue;
        nextTypingByThread ??= { ...state.typingByThread };
        const incomingSenders = new Set(
          freshIncoming.map((m) => m.sender_id).filter((id): id is string => Boolean(id)),
        );
        if (!incoming.is_group || incomingSenders.size === 0) {
          delete nextTypingByThread[incoming.id];
        } else {
          const remaining = currentTyping.filter((e) => !incomingSenders.has(e.senderId));
          if (remaining.length === 0) {
            delete nextTypingByThread[incoming.id];
          } else {
            nextTypingByThread[incoming.id] = remaining;
          }
        }
      }

      set({
        threads: nextThreads,
        threadsById: nextById,
        selectedThreadId: nextSelectedThreadId,
        ...(activeThreadLost
          ? {
              selectionMode: false,
              selectedMsgKeys: [],
              forwardBatch: [],
              forwardMsg: null,
            }
          : {}),
        ...(nextTypingByThread ? { typingByThread: nextTypingByThread } : {}),
      });
      if (nextTypingByThread) {
        syncTypingPruneTimer(nextTypingByThread, () => get().pruneExpiredTyping(Date.now()));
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
      set((state) => {
        const thread = state.threads.find((t) => t.id === threadId);
        if (!thread) return;
        const advanceWatermark = delivery === "Delivered" || delivery === "Read";
        let changed = false;
        for (const m of thread.messages) {
          if (!m.is_outgoing) continue;
          const exactMatch = m.id === msgId || m.client_message_id === msgId;
          const cmp = advanceWatermark && m.id ? compareNumericIds(m.id, msgId) : null;
          const watermarkMatch = cmp !== null && cmp <= 0;
          if (!exactMatch && !watermarkMatch) continue;
          const next = mergeDeliveryState(m.delivery, delivery);
          if (next !== m.delivery) {
            m.delivery = next;
            changed = true;
          }
        }
        if (delivery === "Read" && seenUids.length > 0) {
          const cur = state.seenByThread[threadId];
          const cmp = cur ? compareNumericIds(msgId, cur.msgId) : 1;
          if (!cur || (cmp !== null && cmp > 0)) {
            state.seenByThread[threadId] = {
              msgId,
              uids: Array.from(new Set(seenUids.filter(Boolean))),
            };
          } else if (cur.msgId === msgId || cmp === 0) {
            const merged = new Set(cur.uids);
            for (const uid of seenUids) {
              if (uid) merged.add(uid);
            }
            cur.uids = Array.from(merged);
          }
        }
        if (advanceWatermark) {
          const effectiveSeen =
            delivery === "Read" && seenUids.length === 0 && !thread.is_group
              ? [threadId]
              : seenUids;
          const effectiveDelivered =
            deliveredUids.length === 0 && !thread.is_group ? [threadId] : deliveredUids;
          if (effectiveSeen.length > 0 || effectiveDelivered.length > 0) {
            const map = (state.memberDeliveryByThread[threadId] ??= {});
            const advance = (curId: string | undefined, nextId: string): string => {
              if (!curId) return nextId;
              const cmp = compareNumericIds(nextId, curId);
              return cmp !== null && cmp > 0 ? nextId : curId;
            };
            for (const uid of effectiveDelivered) {
              if (!uid) continue;
              const entry = (map[uid] ??= {});
              entry.deliveredMsgId = advance(entry.deliveredMsgId, msgId);
            }
            for (const uid of effectiveSeen) {
              if (!uid) continue;
              const entry = (map[uid] ??= {});
              entry.seenMsgId = advance(entry.seenMsgId, msgId);
              entry.deliveredMsgId = advance(entry.deliveredMsgId, msgId);
            }
          }
        }
        if (changed) {
          syncThreadsIndex(state);
        }
      });
    },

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
      set((state) => {
        const idx = state.threads.findIndex((t) => t.id === threadId);
        if (idx === -1) return;
        const existing = state.threads[idx];
        if (!existing) return;
        const removedKeys = new Set<string>();
        for (const m of existing.messages) {
          const matches = (msgId && m.id === msgId) || (!msgId && m.ts === ts);
          if (!matches) continue;
          if (m.id) removedKeys.add(m.id);
          if (m.client_message_id) removedKeys.add(m.client_message_id);
        }
        if (msgId) removedKeys.add(msgId);
        state.threads[idx] = deleteMessageFromThread(
          existing,
          msgId,
          ts,
          state.threadSettings?.preserve_recalled_messages ?? false,
        );
        if (msgId) {
          if (state.replyingTo?.id === msgId) state.replyingTo = null;
          if (state.forwardMsg?.id === msgId) state.forwardMsg = null;
          if (state.quoteHighlightId === msgId) state.quoteHighlightId = null;
        } else if (state.replyingTo?.ts === ts) {
          state.replyingTo = null;
        }
        if (state.forwardBatch.length > 0) {
          state.forwardBatch = state.forwardBatch.filter(
            (m) => !((msgId && m.id === msgId) || (!msgId && m.ts === ts)),
          );
        }
        if (removedKeys.size > 0 && state.selectedMsgKeys.length > 0) {
          state.selectedMsgKeys = state.selectedMsgKeys.filter((k) => !removedKeys.has(k));
        }
        const draft = state.draftsByThread[threadId];
        if (
          draft?.replyToId &&
          ((msgId && draft.replyToId === msgId) || (!msgId && draft.replyTo?.ts === ts))
        ) {
          const updated = normalizeThreadDraft(
            {
              text: draft.text,
              replyToId: null,
              replyTo: null,
              pendingMentions: draft.pendingMentions,
            },
            draft.updatedAt,
          );
          if (updated) {
            state.draftsByThread[threadId] = updated;
          } else {
            delete state.draftsByThread[threadId];
          }
          writeThreadDrafts(state.activeDraftUin, state.draftsByThread);
        }
        syncThreadsIndex(state);
      }),

    recallMessageLocal: (threadId, msgId, ts) =>
      set((state) => {
        const thread = state.threads.find((t) => t.id === threadId);
        if (!thread) return;
        const preserveRecalled = state.threadSettings?.preserve_recalled_messages ?? false;
        let touched = false;
        for (const m of thread.messages) {
          const matches = (msgId && m.id === msgId) || (!msgId && m.ts === ts);
          if (!matches) continue;
          touched = true;
          m.is_recalled = true;
          if (!(preserveRecalled && hasOriginalMessageContent(m))) {
            m.kind = "recall";
            m.text = RECALLED_PLACEHOLDER;
            m.sticker_id = undefined;
            m.sticker_cate_id = undefined;
            m.sticker_type = undefined;
            m.link_url = undefined;
            m.link_title = undefined;
            m.link_desc = undefined;
            m.link_thumb = undefined;
            m.link_src = undefined;
            m.call_outcome = undefined;
            m.call_duration_secs = undefined;
            m.poll_id = undefined;
          }
        }
        if (touched) {
          const matchesTarget = (target: ChatMessage | null | undefined) =>
            Boolean(target && ((msgId && target.id === msgId) || (!msgId && target.ts === ts)));
          if (state.selectedThreadId === threadId && matchesTarget(state.replyingTo)) {
            state.replyingTo = null;
          }
          if (matchesTarget(state.forwardMsg)) {
            state.forwardMsg = null;
          }
          if (state.forwardBatch.length > 0) {
            state.forwardBatch = state.forwardBatch.filter((m) => !matchesTarget(m));
          }
          if (!preserveRecalled && state.selectedMsgKeys.length > 0) {
            const recalledKeys = new Set<string>();
            for (const m of thread.messages) {
              if (matchesTarget(m)) {
                if (m.id) recalledKeys.add(m.id);
                if (m.client_message_id) recalledKeys.add(m.client_message_id);
              }
            }
            if (msgId) recalledKeys.add(msgId);
            if (recalledKeys.size > 0) {
              state.selectedMsgKeys = state.selectedMsgKeys.filter((k) => !recalledKeys.has(k));
            }
          }
          const draft = state.draftsByThread[threadId];
          if (draft && (matchesTarget(draft.replyTo) || (msgId && draft.replyToId === msgId))) {
            const updated = normalizeThreadDraft(
              {
                text: draft.text,
                replyToId: null,
                replyTo: null,
                pendingMentions: draft.pendingMentions,
              },
              draft.updatedAt,
            );
            if (updated) {
              state.draftsByThread[threadId] = updated;
            } else {
              delete state.draftsByThread[threadId];
            }
            writeThreadDrafts(state.activeDraftUin, state.draftsByThread);
          }
          const newest = thread.messages.at(-1);
          if (newest) {
            thread.preview = formatThreadMessagePreview(newest, preserveRecalled);
          }
        }
        syncThreadsIndex(state);
      }),

    clearAllMessagesLocal: () =>
      set((state) => {
        for (const t of state.threads) {
          t.messages = [];
        }
        state.selectionMode = false;
        state.selectedMsgKeys = [];
        state.forwardBatch = [];
        state.forwardMsg = null;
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
