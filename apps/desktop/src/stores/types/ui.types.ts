import type {
  DevDiagnosticsSnapshot,
  LinkMetadata,
  StickerItem,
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
