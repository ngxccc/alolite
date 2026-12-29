import type { InboxTab, ThreadPresentationSettings } from "@/shared/domain/threads";
import type { ThreadDraft, ThreadDraftInput } from "@/shared/domain/thread-drafts";
import type { TypingEntry } from "@/shared/domain/typing";
import type {
  AccountProfile,
  AppSettings,
  AutoReplyRule,
  BizAccountProfile,
  BoardTopic,
  CatalogItem,
  CatalogListPage,
  ChatMessage,
  ConversationLabel,
  ConversationLabelsSnapshot,
  CoreEventDto,
  DeliveryState,
  DevDiagnosticsSnapshot,
  FriendshipStatus,
  GifCategory,
  GifItem,
  IncomingFriendRequest,
  LinkMetadata,
  OneOnOneReminder,
  PersonalTodo,
  PhoneLookupResult,
  PinnedPackMeta,
  PinnedTopicEntry,
  PollDetail,
  PollRealtimeUpdate,
  ProductCatalogItem,
  ProductListPage,
  QuickMessageItem,
  QuickMessagesSnapshot,
  ReminderResponses,
  ServerAutoReplyRule,
  ServerAutoReplySnapshot,
  StickerItem,
  StickerPackInfo,
  Thread,
  UpdateCheckResult,
} from "@/shared/types/ipc.generated";

export type NavSection = "chat" | "contacts";

export type ContactsSubTab = "friends" | "groups" | "friend_requests";

export type SettingsTab =
  | "general"
  | "account"
  | "privacy"
  | "call"
  | "sync"
  | "appearance"
  | "messages"
  | "utilities"
  | "business"
  | "update";

export interface ImageViewerState {
  texKey: string;
  hdTexKey?: string;
  fullUrl: string;
  title: string;
  sender: string;
  time: string;
}

export interface VideoViewerState {
  videoUrl: string;
  posterUrl?: string;
  fileName: string;
  title: string;
  sender: string;
  time: string;
}

export type InfoDrawerView = "main" | "members" | "media" | "manage" | "board";
export type InfoDrawerMediaTab = "photos" | "files" | "links";
export type GroupBoardTab = "notes" | "reminders" | "polls" | "pinned";

export interface UnsafeUrlPromptState {
  url: string;
  verdict: "unsafe" | "invalid_scheme" | "fallback_open";
}

export interface ProfileModalTarget {
  userId: string;
  name: string;
  avatar?: string;
}

export interface ResetAccountSessionOptions {
  closeSettings?: boolean;
}

export interface MediaCacheState {
  mediaCache: Record<string, string | undefined>;
  mediaOrder: string[];
  maxEntries: number;
  stickerSuggestKeywords: string[];
  stickerSuggestMaxWords: number;
  composerStickerSuggestions: StickerItem[];
  linkMetadataCache: Record<string, LinkMetadata | undefined>;

  putMedia: (key: string, mediaSrc: string) => void;
  setMaxEntries: (limit: number) => void;
  setStickerSuggestKeywords: (keywords: string[], maxWords?: number) => void;
  setComposerStickerSuggestions: (items: StickerItem[]) => void;
  setLinkMetadata: (url: string, meta: LinkMetadata) => void;
  trimForBackground: (keepEntries?: number) => void;
  resetMediaCache: () => void;
}

export interface UIState {
  activeSection: NavSection;
  devMode: boolean;
  appLogoDataUrl: string;
  activeDbPath: string;
  inlineVideoSupported: boolean;
  inlineVideoReason: string | null;
  devDiagnostics: DevDiagnosticsSnapshot | null;

  settingsOpen: boolean;
  activeSettingsTab: SettingsTab;
  devToolsOpen: boolean;
  phoneSyncOpen: boolean;
  profileModalUser: ProfileModalTarget | null;
  sidebarSearchFocusSeq: number;
  wipeConfirmOpen: boolean;
  wipeConfirmMode: "messages" | "all";
  imageViewerState: ImageViewerState | null;
  videoViewerState: VideoViewerState | null;
  infoDrawerView: InfoDrawerView;
  infoDrawerMediaTab: InfoDrawerMediaTab;
  groupBoardTab: GroupBoardTab;
  unsafeUrlPrompt: UnsafeUrlPromptState | null;
  scanningExternalUrl: string | null;

  inChatSearchOpen: boolean;
  inChatSearchQuery: string;
  threadsSidebarOpen: boolean;
  antiPeekingBlur: boolean;
  antiPeekingAutoOnUnfocus: boolean;
  windowBlurred: boolean;
  systemIdle: boolean;
  screenshotSilentSave: boolean;

  updateChecking: boolean;
  updateInfo: UpdateCheckResult | null;
  updateError: string | null;
  updateDownloading: boolean;
  updateDownloadMessage: string;
  updateProgress: { downloaded: number; total: number } | null;
  dismissedUpdateVersion: string | null;

  statusMessage: string;
  toast: { id?: number; message: string; kind?: "info" | "error" | "success" } | null;

  setActiveSection: (section: NavSection) => void;
  setDevMode: (devMode: boolean) => void;
  setAppMeta: (meta: {
    appLogoDataUrl?: string;
    activeDbPath?: string;
    inlineVideoSupported?: boolean;
    inlineVideoReason?: string | null;
  }) => void;
  setDevDiagnostics: (diagnostics: DevDiagnosticsSnapshot | null) => void;

  setSettingsOpen: (open: boolean, tab?: SettingsTab) => void;
  setActiveSettingsTab: (tab: SettingsTab) => void;
  setDevToolsOpen: (open: boolean) => void;
  setPhoneSyncOpen: (open: boolean) => void;
  setProfileModalUser: (target: ProfileModalTarget | null) => void;
  requestSidebarSearchFocus: () => void;
  setWipeConfirmOpen: (open: boolean, mode?: "messages" | "all") => void;
  setImageViewerState: (viewer: ImageViewerState | null) => void;
  setVideoViewerState: (viewer: VideoViewerState | null) => void;
  setInfoDrawerView: (view: InfoDrawerView, mediaTab?: InfoDrawerMediaTab) => void;
  setGroupBoardTab: (tab: GroupBoardTab) => void;
  setUnsafeUrlPrompt: (prompt: UnsafeUrlPromptState | null) => void;
  setScanningExternalUrl: (url: string | null) => void;

  setInChatSearchOpen: (open: boolean) => void;
  setInChatSearchQuery: (query: string) => void;
  setThreadsSidebarOpen: (open: boolean) => void;
  toggleThreadsSidebar: () => void;
  setAntiPeekingBlur: (enabled: boolean) => void;
  toggleAntiPeekingBlur: () => void;
  setAntiPeekingAutoOnUnfocus: (enabled: boolean) => void;
  setWindowBlurred: (blurred: boolean) => void;
  setSystemIdle: (idle: boolean) => void;
  setScreenshotSilentSave: (enabled: boolean) => void;

  setUpdateChecking: (checking: boolean) => void;
  setUpdateCheckFinished: (
    ok: boolean,
    info: UpdateCheckResult | null,
    error: string | null,
    silent: boolean,
  ) => void;
  setUpdateDownloadStatus: (downloading: boolean, message: string) => void;
  setUpdateDownloadProgress: (progress: { downloaded: number; total: number } | null) => void;
  setUpdateApplied: (version: string) => void;
  dismissUpdateBanner: (version: string) => void;

  setStatusMessage: (message: string) => void;
  showToast: (message: string, kind?: "info" | "error" | "success") => void;
  setToast: (
    toast: { id?: number; message: string; kind?: "info" | "error" | "success" } | null,
  ) => void;
  clearToast: () => void;

  fetchDevDiagnostics: () => Promise<DevDiagnosticsSnapshot | null>;
}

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

export interface AuthState {
  bootstrapped: boolean;
  appVersion: string;
  loggedIn: boolean;
  uin: string;
  displayName: string;
  avatar: string | null;
  qrDataUrl: string | null;
  qrLoading: boolean;
  qrStatus: string;
  qrScannedName: string | null;
  qrScannedAvatar: string | null;
  loginInProgress: boolean;
  loginError: string;
  captchaToken: string | null;
  captchaImg: string | null;
  savedAccounts: AccountProfile[];

  setBootstrapped: (bootstrapped: boolean, appVersion?: string) => void;
  setLoggedIn: (profile: { uin: string; displayName: string; avatar?: string | null }) => void;
  setLoggedOut: () => void;
  setQrReady: (qrDataUrl: string | null) => void;
  setQrLoading: (loading: boolean) => void;
  setQrScanned: (name?: string | null, avatar?: string | null) => void;
  setQrExpired: (message?: string) => void;
  setCaptcha: (token: string | null, img: string | null) => void;
  setLoginProgress: (inProgress: boolean, error?: string) => void;
  setSavedAccounts: (accounts: AccountProfile[]) => void;
  deleteSavedAccount: (uin: string) => void;

  refreshSavedAccounts: () => Promise<void>;
  removeSavedAccount: (uin: string) => Promise<void>;
}

export interface GroupBoardThreadState {
  topics: BoardTopic[];
  pinnedTopics: PinnedTopicEntry[];
  boardVersion: number;
  totalCount: number;
  loaded: boolean;
}

export interface OneOnOneRemindersThreadState {
  reminders: OneOnOneReminder[];
  loaded: boolean;
}

export interface BoardState {
  groupBoardByThread: Record<string, GroupBoardThreadState>;
  oneOnOneRemindersByThread: Record<string, OneOnOneRemindersThreadState>;
  personalTodos: PersonalTodo[];
  personalTodosLoaded: boolean;
  personalTodosScrollId: string;
  personalTodosDisabled: boolean;
  reminderResponsesByEvent: Record<string, ReminderResponses>;
  loadingByScope: Record<string, boolean>;
  pendingByScope: Record<string, boolean>;
  lastErrorByScope: Record<string, string | null>;

  setGroupBoardLoaded: (
    threadId: string,
    topics: BoardTopic[],
    pinnedTopics: PinnedTopicEntry[],
    boardVersion: number,
    totalCount: number,
  ) => void;
  mergeGroupReminders: (threadId: string, reminders: BoardTopic[]) => void;
  setReminderResponses: (responses: ReminderResponses) => void;
  setOneOnOneRemindersLoaded: (threadId: string, reminders: OneOnOneReminder[]) => void;
  setPersonalTodosLoaded: (
    todos: PersonalTodo[],
    scrollId: string,
    featureDisabled?: boolean,
  ) => void;
  setLoading: (scopeId: string, loading: boolean) => void;
  setPending: (scopeId: string, pending: boolean) => void;
  recordActionFailure: (scopeId: string | null, error: string) => void;
  clearError: (scopeId: string) => void;
  resetBoard: () => void;
}

export interface BusinessState {
  quickMessages: QuickMessageItem[];
  quickMessagesVersion: number;
  ownBizProfile: BizAccountProfile | null;
  ownBizCheckedForUin: string | null;
  catalogs: CatalogItem[];
  catalogsVersion: number;
  selectedCatalogId: string | null;
  productsByCatalogId: Record<string, ProductCatalogItem[]>;
  serverAutoReplyRules: ServerAutoReplyRule[];
  serverAutoReplyVersion: number;

  setQuickMessages: (snapshot: QuickMessagesSnapshot) => void;
  setOwnBizProfile: (profile: BizAccountProfile, checkedUin?: string) => void;
  markOwnBizChecked: (uin: string) => void;
  clearOwnBizChecked: () => void;
  setCatalogs: (page: CatalogListPage) => void;
  upsertCatalog: (item: CatalogItem, version?: number) => void;
  removeCatalog: (catalogId: string) => void;
  setSelectedCatalogId: (catalogId: string | null) => void;
  setCatalogProducts: (catalogId: string, page: ProductListPage) => void;
  upsertProduct: (item: ProductCatalogItem) => void;
  removeProducts: (catalogId: string, deletedIds: string[]) => void;
  setServerAutoReplyRules: (snapshot: ServerAutoReplySnapshot) => void;
  resetBusiness: () => void;
}

export type CallStateSnapshot = Extract<CoreEventDto, { type: "CallStateChanged" }>["payload"];
export type GroupCallStateSnapshot = Extract<
  CoreEventDto,
  { type: "GroupCallStateChanged" }
>["payload"];
export type GroupScreenShareSnapshot = Extract<
  CoreEventDto,
  { type: "GroupScreenShareChanged" }
>["payload"];

export interface ContactsStoreState {
  contactsSubTab: ContactsSubTab;
  contactsSearchQuery: string;
  phoneLookupQuery: string;
  phoneLookupLoading: boolean;
  phoneLookupResult: PhoneLookupResult | null;
  phoneLookupError: string | null;
  friendStatusByUid: Record<string, FriendshipStatus | undefined>;
  userOnlineMap: Record<string, [boolean, string] | undefined>;
  friendRequests: IncomingFriendRequest[];
  contactAliases: Record<string, string>;

  setContactsSubTab: (tab: ContactsSubTab) => void;
  setContactsSearchQuery: (query: string) => void;
  setPhoneLookupQuery: (query: string) => void;
  setPhoneLookupLoading: (loading: boolean) => void;
  setPhoneLookupResult: (result: PhoneLookupResult | null) => void;
  setPhoneLookupError: (error: string | null) => void;
  setFriendStatus: (uid: string, status: FriendshipStatus) => void;
  setUserOnline: (uid: string, online: [boolean, string]) => void;
  setFriendRequests: (requests: IncomingFriendRequest[]) => void;
  setContactAliases: (aliases: Record<string, string>) => void;
  removeFriendRequest: (uid: string) => void;
  resetPhoneLookup: () => void;
  resetContacts: () => void;
}

export interface PickerCatalogState {
  popularStickers: StickerItem[];
  onionStickers: StickerItem[];
  recentStickers: StickerItem[];
  recentEmojis: string[];
  stickerStorePacks: StickerPackInfo[];
  ownedStickerPacks: StickerPackInfo[];
  localStickerPacks: StickerPackInfo[];
  stickerStoreLoading: boolean;
  stickerPackItems: Record<number, StickerItem[] | undefined>;
  stickerDetails: Record<number, StickerItem | undefined>;
  stickerDetailOrder: number[];
  stickerDetailInFlight: Record<number, true | undefined>;
  stickerSearchResults: StickerItem[];
  stickerSearchLoading: boolean;
  recentGifs: GifItem[];
  trendingGifs: GifItem[];
  trendingGifsLoading: boolean;
  trendingGifsLoaded: boolean;
  trendingGifsHasMore: boolean;
  trendingGifsError: string | null;
  activeGifSearchQuery: string;
  gifSearchQuery: string;
  gifSearchResults: GifItem[];
  gifSearchLoading: boolean;
  gifSearchHasMore: boolean;
  gifSearchError: string | null;
  gifCategories: GifCategory[];
  gifCategoriesLoaded: boolean;
  gifCategoryItems: Record<number, GifItem[] | undefined>;
  gifCategoryLoading: Record<number, boolean | undefined>;
  gifCategoryHasMore: Record<number, boolean | undefined>;
  gifCategoryError: Record<number, string | null | undefined>;

  hydrateStickerBootstrap: (
    popularStickers: StickerItem[],
    onionStickers: StickerItem[],
    pinnedPacks: readonly PinnedPackMeta[],
  ) => void;
  setPopularStickers: (items: StickerItem[]) => void;
  setOnionStickers: (items: StickerItem[]) => void;
  recordRecentSticker: (item: StickerItem) => void;
  recordRecentEmoji: (emoji: string) => void;
  setStickerStorePacks: (packs: StickerPackInfo[]) => void;
  setOwnedStickerPacks: (packs: StickerPackInfo[]) => void;
  addLocalStickerPack: (pack: StickerPackInfo) => void;
  removeLocalStickerPack: (packId: number) => void;
  moveLocalStickerPack: (packId: number, direction: "up" | "down") => void;
  setStickerStoreLoading: (loading: boolean) => void;
  setStickerPackItems: (cateId: number, items: StickerItem[]) => void;
  setStickerDetail: (item: StickerItem) => void;
  upsertStickerDetails: (items: StickerItem[]) => void;
  beginStickerDetailFetch: (stickerId: number) => boolean;
  failStickerDetailFetch: (stickerId: number) => void;
  setStickerSearchResults: (items: StickerItem[]) => void;
  setStickerSearchLoading: (loading: boolean) => void;
  recordRecentGif: (gif: GifItem) => void;
  setTrendingGifs: (
    items: GifItem[],
    offset?: number,
    hasMore?: boolean,
    error?: string | null,
  ) => void;
  setTrendingGifsLoading: (loading: boolean) => void;
  beginGifSearch: (keyword: string, append?: boolean) => void;
  clearGifSearch: () => void;
  setGifSearchResults: (
    keyword: string,
    items: GifItem[],
    offset?: number,
    hasMore?: boolean,
    error?: string | null,
  ) => void;
  setGifSearchLoading: (loading: boolean) => void;
  setGifCategories: (categories: GifCategory[]) => void;
  setGifCategoryLoading: (cateId: number, loading: boolean) => void;
  setGifCategoryItems: (
    cateId: number,
    items: GifItem[],
    offset?: number,
    hasMore?: boolean,
    error?: string | null,
  ) => void;
  resetPickerCatalog: () => void;
}

export interface PollStoreState {
  pollsById: Record<number, PollDetail>;
  loadingById: Record<number, boolean>;
  pendingById: Record<number, boolean>;
  activityById: Record<number, PollRealtimeUpdate>;
  errorById: Record<number, string | null>;

  upsertPoll: (poll: PollDetail) => void;
  applyRealtimeUpdate: (update: PollRealtimeUpdate) => void;
  markPollLocked: (pollId: number) => void;
  setLoading: (pollId: number, loading: boolean) => void;
  setPending: (pollId: number, pending: boolean) => void;
  recordActionFailure: (pollId: number | null, error: string) => void;
  resetPolls: () => void;
}

export interface SetSettingsOptions {
  authoritative?: boolean;
}

export interface SettingsStoreState {
  settings: AppSettings | null;
  autoreplyRules: AutoReplyRule[];

  setSettings: (settings: AppSettings | null, options?: SetSettingsOptions) => void;
  updateSettings: (patch: Partial<AppSettings>) => Promise<boolean>;
  togglePinThread: (threadId: string, isGroup: boolean) => Promise<void>;
  muteThread: (
    threadId: string,
    isGroup: boolean,
    durationSec: number,
    mute: boolean,
    untilSec: number | null,
  ) => Promise<void>;
  hideThread: (threadId: string, isGroup: boolean) => Promise<void>;
  unhideThread: (threadId: string, isGroup: boolean) => Promise<void>;
  toggleArchiveThread: (threadId: string, isGroup: boolean) => Promise<void>;
  syncMuteSnapshot: (mutedThreads: Record<string, number>) => void;
  applyMuteEvents: (events: MuteEventItem[]) => void;

  loadAutoreplyRules: () => Promise<AutoReplyRule[]>;
  saveAutoreplyRules: (rules: AutoReplyRule[]) => Promise<void>;
  resetAccountSettings: () => void;
}

export interface GroupCallParticipant {
  id: string;
  name: string;
  avatarUrl?: string | null;
  muted?: boolean;
  cameraOn?: boolean;
  isSharingScreen?: boolean;
}
