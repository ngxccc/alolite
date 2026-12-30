import type {
  AccountProfile,
  AppSettings,
  AutoReplyRule,
  BizAccountProfile,
  BoardTopic,
  CatalogItem,
  CatalogListPage,
  CoreEventDto,
  FriendshipStatus,
  GifCategory,
  GifItem,
  IncomingFriendRequest,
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
} from "@/shared/types/ipc.generated";
import type { MuteEventItem } from "./chat.types";
import type { ContactsSubTab } from "./ui.types";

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
