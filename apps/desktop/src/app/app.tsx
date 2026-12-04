import { useEffect, useState } from "react";
import { BootstrapEventBuffer, MAX_BOOTSTRAP_BUFFER_SIZE } from "./bootstrap-buffer";
import { toast as sonnerToast } from "sonner";
import { formatIpcError, getIpcClient, setIpcErrorHandler } from "@/shared/api/ipc";
import { checkForUpdates, downloadFile } from "@/shared/commands";
import { attachContextMenuGuard } from "@/shared/lib/context-menu-guard";
import { Card } from "@/shared/ui/card";
import { ImageViewerModal } from "@/shared/ui/image-viewer-modal";
import { Toaster } from "@/shared/ui/sonner";
import { TooltipProvider } from "@/shared/ui/tooltip";
import { LoginView } from "@/features/auth/components/login-view";
import { NavRail } from "@/features/navigation/components/nav-rail";
import { ThreadsSidebar } from "@/features/threads/components/threads-sidebar";
import { InfoDrawer } from "@/features/threads/components/info-drawer";
import { ChatArea } from "@/features/chat/components/chat-area";
import { ForwardModal } from "@/features/chat/components/forward-modal";
import { ContactsView } from "@/features/contacts/components/contacts-view";
import { PhoneLookupModal } from "@/features/contacts/components/phone-lookup-modal";
import { PhoneSyncBar } from "@/features/sync/components/phone-sync-bar";
import { PhoneSyncModal } from "@/features/sync/components/phone-sync-modal";
import { SettingsModal } from "@/features/settings/components/settings-modal";
import { WipeConfirmModal } from "@/features/settings/components/wipe-confirm-modal";
import { DevToolsModal } from "@/features/devtools/components/dev-tools-modal";
import { ActiveCallBar } from "@/features/call/components/active-call-bar";
import { IncomingCallModal } from "@/features/call/components/incoming-call-modal";
import {
  bootstrapStores,
  dispatchCoreEvent,
  handleDeepLinkAction,
  useAuthStore,
  useMediaCacheStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";

export function App() {
  const themeMode = useSettingsStore((s) => s.settings?.theme_mode ?? "dark");
  const fontSize = useSettingsStore((s) => s.settings?.font_size ?? "medium");
  const downloadDir = useSettingsStore((s) => s.settings?.download_dir ?? "");
  const toast = useUIStore((s) => s.toast);
  const clearToast = useUIStore((s) => s.clearToast);
  const setSettingsOpen = useUIStore((s) => s.setSettingsOpen);
  const activeSection = useUIStore((s) => s.activeSection);
  const imageViewer = useUIStore((s) => s.imageViewerState);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const bootstrapped = useAuthStore((s) => s.bootstrapped);
  const loggedIn = useAuthStore((s) => s.loggedIn);
  const mediaCache = useMediaCacheStore((s) => s.mediaCache);
  const [bootError, setBootError] = useState<string | null>(null);

  useEffect(() => {
    const resolved =
      themeMode === "system" && window.matchMedia("(prefers-color-scheme: light)").matches
        ? "light"
        : themeMode === "light"
          ? "light"
          : "dark";
    document.documentElement.setAttribute("data-theme", resolved);
  }, [themeMode]);

  useEffect(() => {
    document.documentElement.setAttribute("data-font-size", fontSize);
  }, [fontSize]);

  useEffect(() => {
    setIpcErrorHandler((message) => useUIStore.getState().showToast(message, "error"));
    const client = getIpcClient();
    if (!client.isTauriRuntime()) {
      setBootError("Giao diện cần chạy bên trong cửa sổ ứng dụng Tauri AloLite.");
      return () => setIpcErrorHandler(null);
    }

    let unlisten: (() => void) | undefined;
    let unlistenDeepLink: (() => void) | undefined;
    let active = true;
    const isActive = () => active;
    const eventBuffer = new BootstrapEventBuffer(MAX_BOOTSTRAP_BUFFER_SIZE, (dropped) => {
      console.warn(
        `[bootstrap] event buffer full (${MAX_BOOTSTRAP_BUFFER_SIZE}), dropping oldest event:`,
        dropped.type,
      );
    });

    void (async () => {
      try {
        const [unlistenEv, unlistenDl, snapshot] = await Promise.all([
          client.onCoreEvent((event) => {
            if (isActive()) eventBuffer.push(event, dispatchCoreEvent);
          }),
          client.onDeepLink((action) => {
            if (isActive()) handleDeepLinkAction(action);
          }),
          client.bootstrapState(),
        ]);
        if (!isActive()) {
          unlistenEv();
          unlistenDl();
          return;
        }
        unlisten = unlistenEv;
        unlistenDeepLink = unlistenDl;
        eventBuffer.hydrateAndDrain(() => bootstrapStores(snapshot), dispatchCoreEvent);
        try {
          const pending = await client.takePendingDeepLink();
          if (isActive() && pending) {
            handleDeepLinkAction(pending);
          }
        } catch (err) {
          useUIStore.getState().showToast(formatIpcError(err), "error");
        }
        if (snapshot.logged_in && snapshot.settings.auto_check_updates) {
          void checkForUpdates(true);
        }
      } catch (err) {
        if (isActive()) setBootError(String(err));
      }
    })();

    return () => {
      active = false;
      unlisten?.();
      unlistenDeepLink?.();
      setIpcErrorHandler(null);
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
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [setSettingsOpen]);

  useEffect(() => attachContextMenuGuard(window, import.meta.env.DEV), []);

  if (bootError) {
    return (
      <div className="flex h-full w-full items-center justify-center bg-canvas p-6">
        <Card className="flex w-full max-w-md flex-col gap-3 rounded-xl p-6 shadow-xl">
          <div className="text-base font-bold text-foreground">AloLite</div>
          <div className="text-xs text-destructive">{bootError}</div>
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
        <LoginView />
      ) : (
        <div className="flex h-full w-full overflow-hidden bg-background text-foreground">
          <NavRail />
          {activeSection === "contacts" ? (
            <ContactsView />
          ) : (
            <>
              <ThreadsSidebar />
              <ChatArea />
              <InfoDrawer />
            </>
          )}
        </div>
      )}

      <SettingsModal />
      <PhoneLookupModal />
      <PhoneSyncModal />
      <PhoneSyncBar />
      <ForwardModal />
      <WipeConfirmModal />
      <DevToolsModal />
      <ActiveCallBar />
      <IncomingCallModal />
      <ImageViewerModal
        viewer={imageViewer}
        mediaCache={mediaCache}
        downloadDir={downloadDir}
        onDownload={(url, fileName, dir) => void downloadFile(url, fileName, dir)}
        onClose={() => setImageViewerState(null)}
      />

      <Toaster
        theme={themeMode === "light" || themeMode === "dark" ? themeMode : "system"}
        position="bottom-right"
        closeButton
      />
    </TooltipProvider>
  );
}
