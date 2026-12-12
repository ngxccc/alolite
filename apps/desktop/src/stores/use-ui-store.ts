import { create } from "zustand";
import { immer } from "zustand/middleware/immer";
import { formatIpcError, getIpcClient } from "@/shared/api/ipc";
import type { UrlSafetyCheckResult } from "@/shared/types/ipc.generated";
import {
  isAntiPeekingActive,
  isDocumentUnfocused,
  loadAntiPeekingPrefs,
  saveAntiPeekingPrefs,
} from "@/shared/domain/anti-peeking";
import type { UIState } from "./types";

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
  state: Pick<
    UIState,
    "antiPeekingBlur" | "antiPeekingAutoOnUnfocus" | "windowBlurred" | "systemIdle"
  >,
): boolean {
  return isAntiPeekingActive({
    blurEnabled: state.antiPeekingBlur,
    autoOnUnfocus: state.antiPeekingAutoOnUnfocus,
    windowBlurred: state.windowBlurred,
    systemIdle: state.systemIdle,
  });
}

export type { UIState } from "./types";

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
    wipeConfirmMode: "messages",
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
    systemIdle: false,
    screenshotSilentSave: loadScreenshotSilentSavePref(),

    updateChecking: false,
    updateInfo: null,
    updateError: null,
    updateDownloading: false,
    updateDownloadMessage: "",
    updateProgress: null,
    dismissedUpdateVersion: null,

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

    setWipeConfirmOpen: (open, mode) =>
      set((state) => {
        state.wipeConfirmOpen = open;
        if (mode) {
          state.wipeConfirmMode = mode;
        } else if (!open) {
          state.wipeConfirmMode = "messages";
        }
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

    setSystemIdle: (idle) =>
      set((state) => {
        state.systemIdle = idle;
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
        if (!downloading) {
          state.updateProgress = null;
        }
      }),

    setUpdateDownloadProgress: (progress) =>
      set((state) => {
        state.updateProgress = progress;
      }),

    setUpdateApplied: (version) =>
      set((state) => {
        state.updateDownloading = false;
        state.updateProgress = null;
        state.updateDownloadMessage = `Đã cập nhật lên v${version} — đang khởi động lại…`;
        toastSeq += 1;
        state.toast = { id: toastSeq, message: `Đã cập nhật v${version}`, kind: "success" };
      }),

    dismissUpdateBanner: (version) =>
      set((state) => {
        state.dismissedUpdateVersion = version;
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

export function deleteThreadWithFeedback(
  threadId: string,
  isGroup: boolean,
  lastCliMsgId: string,
): Promise<void> {
  return getIpcClient()
    .deleteThread(threadId, isGroup, lastCliMsgId)
    .catch((err) => {
      const msg = formatIpcError(err) || "Xóa hội thoại thất bại";
      const ui = useUIStore.getState();
      ui.setStatusMessage(msg);
      ui.showToast(msg, "error");
    });
}

const pendingUrlScans = new Set<string>();
const recentOpenedUrls = new Map<string, number>();
const URL_OPEN_COOLDOWN_MS = 600;

export async function openSafeExternalUrl(url: string, sourceKey?: string): Promise<void> {
  const trimmed = url.trim();
  const now = Date.now();
  const lastOpenedAt = recentOpenedUrls.get(trimmed);
  if (
    !trimmed ||
    pendingUrlScans.has(trimmed) ||
    (lastOpenedAt !== undefined && now - lastOpenedAt < URL_OPEN_COOLDOWN_MS)
  ) {
    return;
  }
  const activeKey = sourceKey ?? trimmed;
  pendingUrlScans.add(trimmed);
  useUIStore.getState().setScanningExternalUrl(activeKey);
  try {
    let result: UrlSafetyCheckResult;
    try {
      result = await getIpcClient().scanUrlSafety(trimmed);
    } catch {
      result = { url: trimmed, verdict: "fallback_open" };
    }
    if (
      result.verdict === "unsafe" ||
      result.verdict === "invalid_scheme" ||
      result.verdict === "fallback_open"
    ) {
      useUIStore.getState().setUnsafeUrlPrompt({
        url: result.url || trimmed,
        verdict: result.verdict,
      });
      return;
    }
    recentOpenedUrls.set(trimmed, Date.now());
    await getIpcClient().openExternalUrl(trimmed);
  } finally {
    pendingUrlScans.delete(trimmed);
    if (useUIStore.getState().scanningExternalUrl === activeKey) {
      useUIStore.getState().setScanningExternalUrl(null);
    }
  }
}
