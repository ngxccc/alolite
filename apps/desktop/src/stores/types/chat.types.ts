import type { InboxTab, ThreadPresentationSettings } from "@/shared/domain/threads";
import type { ThreadDraft, ThreadDraftInput } from "@/shared/domain/thread-drafts";
import type { TypingEntry } from "@/shared/domain/typing";
import type {
  ChatMessage,
  ConversationLabel,
  ConversationLabelsSnapshot,
  CoreEventDto,
  DeliveryState,
  PinnedPackMeta,
  Thread,
} from "@/shared/types/ipc.generated";

export interface PendingAttachment {
  fileName: string;
  bytes: Uint8Array;
  previewUrl: string;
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

export type MuteEventItem = Extract<
  CoreEventDto,
  { type: "MuteEventsReceived" }
>["payload"]["events"][number];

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
