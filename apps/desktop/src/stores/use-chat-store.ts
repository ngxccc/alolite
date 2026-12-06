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

export interface TypingEntry {
  senderId: string;
  expiresAt: number;
}

export const TYPING_INDICATOR_TTL_MS = 5000;

export interface ChatBootstrapPayload {
  threads: Thread[];
  infoDrawerOpen: boolean;
  pinnedPacks: PinnedPackMeta[];
  isSyncing: boolean;
  phoneSyncRunning: boolean;
}

export interface ChatStoreState {
  threads: Thread[];
  typingByThread: Record<string, TypingEntry[]>;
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

  draftsByThread: Record<string, ThreadDraft | undefined>;
  activeDraftUin: string | null;
  replyingTo: ChatMessage | null;
  forwardMsg: ChatMessage | null;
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

    draftsByThread: {},
    activeDraftUin: null,
    replyingTo: null,
    forwardMsg: null,
    filterStarredOnly: false,
    quoteHighlightId: null,
    infoDrawerOpen: false,

    pinnedPacks: [],
    conversationLabels: [],
    conversationLabelsVersion: 0,
    selectedLabelId: null,

    typingByThread: {},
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

    selectThread: (threadId) =>
      set((state) => {
        state.selectedThreadId = threadId;
        state.typingByThread = {};
        state.quoteHighlightId = null;
        const target = threadId ? state.threads.find((t) => t.id === threadId) : undefined;
        const draft = threadId ? state.draftsByThread[threadId] : undefined;
        state.replyingTo = resolveDraftReplyTarget(target, draft);
        if (target) {
          advanceUnreadSeenFromMessages(target);
          syncThreadsIndex(state);
        }
      }),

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

      for (const incoming of updates) {
        if (!incoming.id || incoming.id === "0") continue;
        const existing = updatedById.get(incoming.id) ?? state.threadsById[incoming.id];
        let merged = existing
          ? mergeThreadInto(existing, incoming, currentSettings?.preserve_recalled_messages ?? true)
          : incoming;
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

      set((draft) => {
        draft.threads = nextThreads;
        draft.threadsById = nextById;
        draft.selectedThreadId = nextSelectedThreadId;
        for (const incoming of updates) {
          if (incoming.messages.length === 0) continue;
          const existing = draft.typingByThread[incoming.id];
          if (!existing || existing.length === 0) continue;
          const incomingSenders = new Set(
            incoming.messages.map((m) => m.sender_id).filter((id): id is string => Boolean(id)),
          );
          if (!incoming.is_group || incomingSenders.size === 0) {
            delete draft.typingByThread[incoming.id];
          } else {
            const remaining = existing.filter((e) => !incomingSenders.has(e.senderId));
            if (remaining.length === 0) {
              delete draft.typingByThread[incoming.id];
            } else {
              draft.typingByThread[incoming.id] = remaining;
            }
          }
        }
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
      set((state) => {
        state.threads = state.threads.filter((t) => !targets.has(t.id));
        let draftsChanged = false;
        for (const id of targets) {
          if (state.draftsByThread[id]) {
            delete state.draftsByThread[id];
            draftsChanged = true;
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
        }
      });
    },

    deleteMessageLocal: (threadId, msgId, ts) =>
      set((state) => {
        const idx = state.threads.findIndex((t) => t.id === threadId);
        if (idx === -1) return;
        const existing = state.threads[idx];
        if (!existing) return;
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

    setTypingStatus: (
      threadId,
      senderId,
      isTyping,
      nowMs = Date.now(),
      ttlMs = TYPING_INDICATOR_TTL_MS,
    ) =>
      set((state) => {
        if (!threadId || !senderId) return;
        const current = (state.typingByThread[threadId] ?? []).filter(
          (entry) => entry.expiresAt > nowMs && entry.senderId !== senderId,
        );
        if (isTyping) {
          current.push({ senderId, expiresAt: nowMs + ttlMs });
        }
        if (current.length === 0) {
          delete state.typingByThread[threadId];
        } else {
          state.typingByThread[threadId] = current;
        }
      }),

    pruneExpiredTyping: (nowMs = Date.now()) =>
      set((state) => {
        for (const [tid, list] of Object.entries(state.typingByThread)) {
          const next = list.filter((entry) => entry.expiresAt > nowMs);
          if (next.length === 0) {
            delete state.typingByThread[tid];
          } else if (next.length !== list.length) {
            state.typingByThread[tid] = next;
          }
        }
      }),

    resetChatSession: () =>
      set({
        threads: [],
        typingByThread: {},
        threadSettings: null,
        threadsById: {},
        selectedThreadId: null,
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
      }),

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
