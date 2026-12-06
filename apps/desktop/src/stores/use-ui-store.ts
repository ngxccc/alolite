import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { getIpcClient } from "@/shared/api/ipc";
import {
  isAntiPeekingActive,
  isDocumentUnfocused,
  loadAntiPeekingPrefs,
  saveAntiPeekingPrefs,
} from "@/shared/domain/anti-peeking";
import type { DevDiagnosticsSnapshot, UpdateCheckResult } from "@/shared/types/ipc.generated";
import type {
  GroupBoardTab,
  ImageViewerState,
  InfoDrawerMediaTab,
  InfoDrawerView,
  NavSection,
  ProfileModalTarget,
  SettingsTab,
  UnsafeUrlPromptState,
  VideoViewerState,
} from "./types";

let toastSeq = 1;
const initialAntiPeeking = loadAntiPeekingPrefs();
const SCREENSHOT_SILENT_SAVE_KEY = "alolite:screenshot-silent-save";

function loadScreenshotSilentSavePref(): boolean {
  try {
    return window.localStorage.getItem(SCREENSHOT_SILENT_SAVE_KEY) === "1";
  } catch {
    return false;
  }
}

function persistAntiPeekingState(
  state: Pick<UIState, "antiPeekingBlur" | "antiPeekingAutoOnUnfocus">,
): void {
  saveAntiPeekingPrefs({
    blurEnabled: state.antiPeekingBlur,
    autoOnUnfocus: state.antiPeekingAutoOnUnfocus,
  });
}

export function selectAntiPeekingActive(
  state: Pick<UIState, "antiPeekingBlur" | "antiPeekingAutoOnUnfocus" | "windowBlurred">,
): boolean {
  return isAntiPeekingActive({
    blurEnabled: state.antiPeekingBlur,
    autoOnUnfocus: state.antiPeekingAutoOnUnfocus,
    windowBlurred: state.windowBlurred,
  });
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
  screenshotSilentSave: boolean;

  updateChecking: boolean;
  updateInfo: UpdateCheckResult | null;
  updateError: string | null;
  updateDownloading: boolean;
  updateDownloadMessage: string;
  updateProgress: { downloaded: number; total: number } | null;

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
  setWipeConfirmOpen: (open: boolean) => void;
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

  setStatusMessage: (message: string) => void;
  showToast: (message: string, kind?: "info" | "error" | "success") => void;
  setToast: (
    toast: { id?: number; message: string; kind?: "info" | "error" | "success" } | null,
  ) => void;
  clearToast: () => void;

  fetchDevDiagnostics: () => Promise<DevDiagnosticsSnapshot | null>;
}

export const useUIStore = create<UIState>()(
  immer((set) => ({
    activeSection: "chat",
    devMode: false,
    appLogoDataUrl: "",
    activeDbPath: "",
    inlineVideoSupported: false,
    inlineVideoReason: null,
    devDiagnostics: null,

    settingsOpen: false,
    activeSettingsTab: "general",
    devToolsOpen: false,
    phoneSyncOpen: false,
    profileModalUser: null,
    sidebarSearchFocusSeq: 0,
    wipeConfirmOpen: false,
    imageViewerState: null,
    videoViewerState: null,
    infoDrawerView: "main",
    infoDrawerMediaTab: "photos",
    groupBoardTab: "notes",
    unsafeUrlPrompt: null,
    scanningExternalUrl: null,

    inChatSearchOpen: false,
    inChatSearchQuery: "",
    threadsSidebarOpen: true,
    antiPeekingBlur: initialAntiPeeking.blurEnabled,
    antiPeekingAutoOnUnfocus: initialAntiPeeking.autoOnUnfocus,
    windowBlurred: isDocumentUnfocused(),
    screenshotSilentSave: loadScreenshotSilentSavePref(),

    updateChecking: false,
    updateInfo: null,
    updateError: null,
    updateDownloading: false,
    updateDownloadMessage: "",
    updateProgress: null,

    statusMessage: "Trực tuyến · Sẵn sàng",
    toast: null,

    setActiveSection: (section) =>
      set((state) => {
        state.activeSection = section;
      }),

    setDevMode: (devMode) =>
      set((state) => {
        state.devMode = devMode;
      }),

    setAppMeta: (meta) =>
      set((state) => {
        if (meta.appLogoDataUrl !== undefined) state.appLogoDataUrl = meta.appLogoDataUrl;
        if (meta.activeDbPath !== undefined) state.activeDbPath = meta.activeDbPath;
        if (meta.inlineVideoSupported !== undefined)
          state.inlineVideoSupported = meta.inlineVideoSupported;
        if (meta.inlineVideoReason !== undefined) state.inlineVideoReason = meta.inlineVideoReason;
      }),

    setDevDiagnostics: (diagnostics) =>
      set((state) => {
        state.devDiagnostics = diagnostics;
      }),

    setSettingsOpen: (open, tab) =>
      set((state) => {
        state.settingsOpen = open;
        if (tab) state.activeSettingsTab = tab;
      }),

    setActiveSettingsTab: (tab) =>
      set((state) => {
        state.activeSettingsTab = tab;
      }),

    setDevToolsOpen: (open) =>
      set((state) => {
        state.devToolsOpen = open;
      }),

    setPhoneSyncOpen: (open) =>
      set((state) => {
        state.phoneSyncOpen = open;
      }),

    setProfileModalUser: (target) =>
      set((state) => {
        state.profileModalUser = target;
      }),

    requestSidebarSearchFocus: () =>
      set((state) => {
        state.sidebarSearchFocusSeq += 1;
      }),

    setWipeConfirmOpen: (open) =>
      set((state) => {
        state.wipeConfirmOpen = open;
      }),

    setImageViewerState: (viewer) =>
      set((state) => {
        state.imageViewerState = viewer;
      }),

    setVideoViewerState: (viewer) =>
      set((state) => {
        state.videoViewerState = viewer;
      }),

    setInfoDrawerView: (view, mediaTab) =>
      set((state) => {
        state.infoDrawerView = view;
        if (mediaTab) {
          state.infoDrawerMediaTab = mediaTab;
        }
      }),

    setGroupBoardTab: (tab) =>
      set((state) => {
        state.groupBoardTab = tab;
      }),

    setUnsafeUrlPrompt: (prompt) =>
      set((state) => {
        state.unsafeUrlPrompt = prompt;
      }),

    setScanningExternalUrl: (url) =>
      set((state) => {
        state.scanningExternalUrl = url;
      }),

    setInChatSearchOpen: (open) =>
      set((state) => {
        state.inChatSearchOpen = open;
        if (!open) state.inChatSearchQuery = "";
      }),

    setInChatSearchQuery: (query) =>
      set((state) => {
        state.inChatSearchQuery = query;
      }),

    setThreadsSidebarOpen: (open) =>
      set((state) => {
        state.threadsSidebarOpen = open;
      }),

    toggleThreadsSidebar: () =>
      set((state) => {
        state.threadsSidebarOpen = !state.threadsSidebarOpen;
      }),

    setAntiPeekingBlur: (enabled) =>
      set((state) => {
        state.antiPeekingBlur = enabled;
        persistAntiPeekingState(state);
      }),

    toggleAntiPeekingBlur: () =>
      set((state) => {
        state.antiPeekingBlur = !state.antiPeekingBlur;
        persistAntiPeekingState(state);
      }),

    setAntiPeekingAutoOnUnfocus: (enabled) =>
      set((state) => {
        state.antiPeekingAutoOnUnfocus = enabled;
        persistAntiPeekingState(state);
      }),

    setWindowBlurred: (blurred) =>
      set((state) => {
        state.windowBlurred = blurred;
      }),

    setScreenshotSilentSave: (enabled) => {
      try {
        window.localStorage.setItem(SCREENSHOT_SILENT_SAVE_KEY, enabled ? "1" : "0");
      } catch {
        // Ignore storage errors in restricted environments.
      }
      set((state) => {
        state.screenshotSilentSave = enabled;
      });
      void getIpcClient().setScreenshotSilentSave(enabled);
    },

    setUpdateChecking: (checking) =>
      set((state) => {
        state.updateChecking = checking;
        state.updateError = null;
      }),

    setUpdateCheckFinished: (ok, info, error, silent) =>
      set((state) => {
        state.updateChecking = false;
        if (ok) {
          state.updateInfo = info;
          state.updateError = null;
          if (!silent && info && !info.has_update) {
            toastSeq += 1;
            state.toast = { id: toastSeq, message: "Bạn đang dùng phiên bản mới nhất" };
          }
        } else {
          state.updateError = error ?? "Không kiểm tra được cập nhật";
        }
      }),

    setUpdateDownloadStatus: (downloading, message) =>
      set((state) => {
        state.updateDownloading = downloading;
        state.updateDownloadMessage = message;
      }),

    setUpdateDownloadProgress: (progress) =>
      set((state) => {
        state.updateProgress = progress;
      }),

    setUpdateApplied: (version) =>
      set((state) => {
        state.updateDownloading = false;
        state.updateDownloadMessage = `Đã cập nhật lên v${version} — đang khởi động lại…`;
        toastSeq += 1;
        state.toast = { id: toastSeq, message: `Đã cập nhật v${version}`, kind: "success" };
      }),

    setStatusMessage: (message) =>
      set((state) => {
        state.statusMessage = message;
      }),

    showToast: (message, kind) =>
      set((state) => {
        toastSeq += 1;
        state.toast = { id: toastSeq, message, kind };
      }),

    setToast: (toast) =>
      set((state) => {
        if (!toast) {
          state.toast = null;
          return;
        }
        toastSeq += 1;
        state.toast = { id: toast.id ?? toastSeq, message: toast.message, kind: toast.kind };
      }),

    clearToast: () =>
      set((state) => {
        state.toast = null;
      }),

    fetchDevDiagnostics: async () => {
      const client = getIpcClient();
      if (!client.isTauriRuntime()) return null;
      const snap = await client.getDevDiagnostics();
      set((state) => {
        state.devDiagnostics = snap;
      });
      return snap;
    },
  })),
);
