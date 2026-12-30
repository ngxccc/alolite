import { getIpcClient, formatIpcError } from "@/shared/api/ipc";
import { lazy, Suspense, useEffect, useState } from "react";
import { toast as sonnerToast } from "sonner";
import { isDocumentUnfocused } from "@/shared/domain/anti-peeking";
import { attachContextMenuGuard } from "@/shared/lib/context-menu-guard";
import { WifiOff } from "lucide-react";
import { Button } from "@/shared/ui/button";
import { Card } from "@/shared/ui/card";
import { Toaster } from "@/shared/ui/sonner";
import { TooltipProvider } from "@/shared/ui/tooltip";
import { NavRail } from "@/features/navigation/components/nav-rail";
import { ThreadsSidebar } from "@/features/threads/components/threads-sidebar";
import { ChatArea } from "@/features/chat/components/chat-area";
import {
  canAttachScreenshotToChat,
  openSafeExternalUrl,
  triggerRegionScreenshot,
  useAuthStore,
  useCallStore,
  useChatStore,
  useMediaCacheStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
import { startDesktopRuntime } from "./desktop-runtime";
import { UpdateBanner } from "./update-banner";

const LoginView = lazy(() =>
  import("@/features/auth/components/login-view").then((m) => ({
    default: m.LoginView,
  })),
);
const PhoneSyncBar = lazy(() =>
  import("@/features/sync/components/phone-sync-bar").then((m) => ({
    default: m.PhoneSyncBar,
  })),
);
const WipeConfirmModal = lazy(() =>
  import("@/features/settings/components/wipe-confirm-modal").then((m) => ({
    default: m.WipeConfirmModal,
  })),
);
const UnsafeLinkDialog = lazy(() =>
  import("@/features/chat/components/unsafe-link-dialog").then((m) => ({
    default: m.UnsafeLinkDialog,
  })),
);
const ActiveCallBar = lazy(() =>
  import("@/features/call/components/active-call-bar").then((m) => ({
    default: m.ActiveCallBar,
  })),
);
const IncomingCallModal = lazy(() =>
  import("@/features/call/components/incoming-call-modal").then((m) => ({
    default: m.IncomingCallModal,
  })),
);
const SettingsModal = lazy(() =>
  import("@/features/settings/components/settings-modal").then((m) => ({
    default: m.SettingsModal,
  })),
);
const DevToolsModal = lazy(() =>
  import("@/features/devtools/components/dev-tools-modal").then((m) => ({
    default: m.DevToolsModal,
  })),
);
const ForwardModal = lazy(() =>
  import("@/features/chat/components/forward-modal").then((m) => ({
    default: m.ForwardModal,
  })),
);
const PhoneSyncModal = lazy(() =>
  import("@/features/sync/components/phone-sync-modal").then((m) => ({
    default: m.PhoneSyncModal,
  })),
);
const ContactsView = lazy(() =>
  import("@/features/contacts/components/contacts-view").then((m) => ({
    default: m.ContactsView,
  })),
);
const InfoDrawer = lazy(() =>
  import("@/features/threads/components/info-drawer").then((m) => ({
    default: m.InfoDrawer,
  })),
);
const AnnotationEditorModal = lazy(() =>
  import("@/features/chat/components/annotation-editor-modal").then((m) => ({
    default: m.AnnotationEditorModal,
  })),
);
const ImageViewerModal = lazy(() =>
  import("@/shared/ui/image-viewer-modal").then((m) => ({
    default: m.ImageViewerModal,
  })),
);
const UserProfileModal = lazy(() =>
  import("@/features/contacts/components/user-profile-modal").then((m) => ({
    default: m.UserProfileModal,
  })),
);
const VideoViewerModal = lazy(() =>
  import("@/shared/ui/video-viewer-modal").then((m) => ({
    default: m.VideoViewerModal,
  })),
);

export function App() {
  const themeMode = useSettingsStore((s) => s.settings?.theme_mode ?? "dark");
  const fontSize = useSettingsStore((s) => s.settings?.font_size ?? "medium");
  const downloadDir = useSettingsStore((s) => s.settings?.download_dir ?? "");
  const toast = useUIStore((s) => s.toast);
  const clearToast = useUIStore((s) => s.clearToast);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const toggleAntiPeekingBlur = useUIStore((s) => s.toggleAntiPeekingBlur);
  const setWindowBlurred = useUIStore((s) => s.setWindowBlurred);
  const settingsOpen = useUIStore((s) => s.settingsOpen);
  const devToolsOpen = useUIStore((s) => s.devToolsOpen);
  const hasProfileModalUser = useUIStore((s) => s.profileModalUser !== null);
  const phoneSyncOpen = useUIStore((s) => s.phoneSyncOpen);
  const wipeConfirmOpen = useUIStore((s) => s.wipeConfirmOpen);
  const hasUnsafeUrlPrompt = useUIStore((s) => s.unsafeUrlPrompt !== null);
  const activeSection = useUIStore((s) => s.activeSection);
  const imageViewer = useUIStore((s) => s.imageViewerState);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const videoViewer = useUIStore((s) => s.videoViewerState);
  const setVideoViewerState = useUIStore((s) => s.setVideoViewerState);
  const hasForwardMsg = useChatStore((s) => s.forwardMsg !== null || s.forwardBatch.length > 0);
  const phoneSyncRunning = useChatStore((s) => s.phoneSyncRunning);
  const selectedThreadId = useChatStore((s) => s.selectedThreadId);
  const pendingAttachment = useChatStore((s) => s.pendingAttachment);
  const annotationEditorOpen = useChatStore((s) => s.annotationEditorOpen);
  const setPendingAttachment = useChatStore((s) => s.setPendingAttachment);
  const setAnnotationEditorOpen = useChatStore((s) => s.setAnnotationEditorOpen);
  const bootstrapped = useAuthStore((s) => s.bootstrapped);
  const loggedIn = useAuthStore((s) => s.loggedIn);
  const [bootError, setBootError] = useState<string | null>(null);
  const [bootAttempt, setBootAttempt] = useState(0);
  const [isOnline, setIsOnline] = useState(() =>
    typeof navigator === "undefined" ? true : navigator.onLine,
  );
  const callPhase = useCallStore((s) => s.phase);
  const groupParticipants = useCallStore((s) => s.groupParticipants);

  const [osTheme, setOsTheme] = useState<"dark" | "light" | null>(null);

  useEffect(() => {
    let active = true;
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const onMqChange = (e: MediaQueryListEvent) => {
      if (active) setOsTheme(e.matches ? "light" : "dark");
    };
    mq.addEventListener("change", onMqChange);

    void getIpcClient()
      .getSystemTheme()
      .then((theme) => {
        if (active && theme) {
          setOsTheme(theme);
        }
      })
      .catch(() => undefined);

    let unlisten: (() => void) | undefined;
    void getIpcClient()
      .onSystemTheme((theme) => {
        if (active) {
          setOsTheme(theme);
        }
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      });

    return () => {
      active = false;
      mq.removeEventListener("change", onMqChange);
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    const resolved =
      themeMode === "light"
        ? "light"
        : themeMode === "dark"
          ? "dark"
          : (osTheme ??
            (window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark"));
    document.documentElement.setAttribute("data-theme", resolved);
  }, [themeMode, osTheme]);

  useEffect(() => {
    document.documentElement.setAttribute("data-font-size", fontSize);
  }, [fontSize]);

  useEffect(() => startDesktopRuntime({ onBootError: setBootError }), [bootAttempt]);

  useEffect(() => {
    const handleOnline = () => setIsOnline(true);
    const handleOffline = () => setIsOnline(false);
    window.addEventListener("online", handleOnline);
    window.addEventListener("offline", handleOffline);
    return () => {
      window.removeEventListener("online", handleOnline);
      window.removeEventListener("offline", handleOffline);
    };
  }, []);

  useEffect(() => {
    if (!toast) return;
    if (toast.kind === "error") {
      sonnerToast.error(toast.message);
    } else if (toast.kind === "success") {
      sonnerToast.success(toast.message);
    } else {
      sonnerToast.info(toast.message);
    }
    clearToast();
  }, [toast, clearToast]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        setSettingsOpen(true, "privacy");
      } else if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "b") {
        e.preventDefault();
        toggleAntiPeekingBlur();
      } else if (
        e.ctrlKey &&
        e.altKey &&
        !e.shiftKey &&
        !e.metaKey &&
        e.key.toLowerCase() === "s"
      ) {
        e.preventDefault();
        void triggerRegionScreenshot();
      }
    };
    const syncWindowBlur = () => setWindowBlurred(isDocumentUnfocused());
    const onVisibilityChange = () => {
      syncWindowBlur();
      if (document.hidden) {
        useMediaCacheStore.getState().trimForBackground();
      }
    };
    const onBlur = () => setWindowBlurred(true);
    syncWindowBlur();
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("blur", onBlur);
    window.addEventListener("focus", syncWindowBlur);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("focus", syncWindowBlur);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [loggedIn, setSettingsOpen, toggleAntiPeekingBlur, setWindowBlurred]);

  useEffect(() => attachContextMenuGuard(window, import.meta.env.DEV), []);

  if (bootError) {
    return (
      <div className="flex h-full w-full items-center justify-center bg-canvas p-6">
        <Card className="flex w-full max-w-md flex-col gap-3 rounded-xl p-6 shadow-xl">
          <div className="text-base font-bold text-foreground">AloLite</div>
          <div className="text-xs text-destructive">{bootError}</div>
          <div className="flex justify-end pt-1">
            <Button
              type="button"
              size="sm"
              onClick={() => {
                setBootError(null);
                setBootAttempt((n) => n + 1);
              }}
            >
              Thử lại
            </Button>
          </div>
        </Card>
      </div>
    );
  }

  if (!bootstrapped) {
    return (
      <div className="flex h-full w-full items-center justify-center bg-canvas">
        <div className="text-sm text-muted-foreground">Đang khởi tạo CoreEngine…</div>
      </div>
    );
  }

  return (
    <TooltipProvider delay={250}>
      {!loggedIn ? (
        <Suspense fallback={null}>
          <LoginView />
        </Suspense>
      ) : (
        <div className="flex h-full w-full flex-col overflow-auto bg-background text-foreground">
          <div className="flex h-full min-h-[480px] w-full min-w-[680px] flex-col overflow-hidden">
            {!isOnline ? (
              <div
                role="status"
                aria-live="polite"
                className="flex shrink-0 items-center justify-center gap-2 border-b border-border bg-muted px-4 py-1.5 text-xs font-medium text-foreground"
              >
                <WifiOff className="h-3.5 w-3.5 shrink-0 text-warning" aria-hidden="true" />
                <span>Không có kết nối mạng. Đang chờ kết nối lại…</span>
              </div>
            ) : null}
            <UpdateBanner />
            {callPhase !== "idle" && callPhase !== "incoming_ringing" ? (
              <Suspense fallback={null}>
                <ActiveCallBar groupParticipants={groupParticipants} />
              </Suspense>
            ) : null}
            <div className="flex min-h-0 flex-1 overflow-hidden">
              <NavRail />
              {activeSection === "contacts" ? (
                <Suspense fallback={null}>
                  <ContactsView />
                </Suspense>
              ) : (
                <>
                  <ThreadsSidebar />
                  <ChatArea />
                  <Suspense fallback={null}>
                    <InfoDrawer />
                  </Suspense>
                </>
              )}
            </div>
            {phoneSyncRunning && !phoneSyncOpen ? (
              <Suspense fallback={null}>
                <PhoneSyncBar />
              </Suspense>
            ) : null}
          </div>
        </div>
      )}

      <Suspense fallback={null}>
        {settingsOpen ? <SettingsModal /> : null}
        {phoneSyncOpen ? <PhoneSyncModal /> : null}
        {hasForwardMsg ? <ForwardModal /> : null}
        {devToolsOpen ? <DevToolsModal /> : null}
        {hasProfileModalUser ? <UserProfileModal /> : null}
        {wipeConfirmOpen ? <WipeConfirmModal /> : null}
        {hasUnsafeUrlPrompt ? <UnsafeLinkDialog /> : null}
        {callPhase === "incoming_ringing" ? <IncomingCallModal /> : null}
      </Suspense>
      <Suspense fallback={null}>
        {annotationEditorOpen &&
        pendingAttachment &&
        pendingAttachment.previewUrl &&
        (!loggedIn || !selectedThreadId || activeSection !== "chat") ? (
          <AnnotationEditorModal
            open={annotationEditorOpen}
            attachment={pendingAttachment}
            canAttachToChat={canAttachScreenshotToChat()}
            onConfirm={(next) => {
              setPendingAttachment(next);
              setAnnotationEditorOpen(false);
            }}
            onClose={() => setAnnotationEditorOpen(false)}
          />
        ) : null}
        {imageViewer ? (
          <ImageViewerModal
            viewer={imageViewer}
            downloadDir={downloadDir}
            onDownload={(url, fileName, dir) =>
              void getIpcClient()
                .downloadFile(url, fileName, dir)
                .catch(() => undefined)
            }
            onCopyImage={async (url) => {
              try {
                await getIpcClient().copyImageToClipboard(url);
                useUIStore.getState().showToast("Đã sao chép ảnh vào clipboard", "success");
              } catch (err) {
                useUIStore
                  .getState()
                  .showToast(`Không thể sao chép ảnh: ${formatIpcError(err)}`, "error");
                throw err;
              }
            }}
            onClose={() => setImageViewerState(null)}
          />
        ) : null}
        {videoViewer ? (
          <VideoViewerModal
            viewer={videoViewer}
            downloadDir={downloadDir}
            onDownload={(url, fileName, dir) =>
              void getIpcClient()
                .downloadFile(url, fileName, dir)
                .catch(() => undefined)
            }
            onOpenExternal={(url) => void openSafeExternalUrl(url)}
            onClose={() => setVideoViewerState(null)}
          />
        ) : null}
      </Suspense>

      <Toaster
        theme={themeMode === "light" || themeMode === "dark" ? themeMode : "system"}
        position="bottom-right"
        closeButton
      />
    </TooltipProvider>
  );
}
