import { getIpcClient } from "@/shared/api/ipc";
import type { NavSection } from "./types";
import { useChatStore } from "./use-chat-store";
import { syncThreadReadPoint } from "./read-point-sync";
import { useUIStore } from "./use-ui-store";

function deriveActiveThreadId(
  activeSection: NavSection,
  selectedThreadId: string | null,
): string | null {
  return activeSection === "chat" ? selectedThreadId : null;
}

/**
 * Subscribes to `useChatStore` and `useUIStore` to synchronize host-side state
 * (`setActiveThread` and `markThreadReadLocal`) without creating circular
 * store-to-store imports.
 */
export function initStoreHostSync(): () => void {
  let lastSyncedActiveThreadId = deriveActiveThreadId(
    useUIStore.getState().activeSection,
    useChatStore.getState().selectedThreadId,
  );

  const syncActiveThread = (activeSection: NavSection, selectedThreadId: string | null): void => {
    const nextActiveThreadId = deriveActiveThreadId(activeSection, selectedThreadId);
    if (nextActiveThreadId === lastSyncedActiveThreadId) {
      return;
    }
    lastSyncedActiveThreadId = nextActiveThreadId;
    void getIpcClient().setActiveThread(nextActiveThreadId);
  };

  const unsubChat = useChatStore.subscribe((next, prev) => {
    syncActiveThread(useUIStore.getState().activeSection, next.selectedThreadId);

    const nextSelectedId = next.selectedThreadId;
    if (!nextSelectedId || nextSelectedId === prev.selectedThreadId) {
      return;
    }
    const prevThread = prev.threadsById[nextSelectedId];
    if (prevThread != null) {
      syncThreadReadPoint(prevThread);
    }
  });

  const unsubUI = useUIStore.subscribe((next) => {
    syncActiveThread(next.activeSection, useChatStore.getState().selectedThreadId);
  });

  const handleWindowFocus = (): void => {
    if (useUIStore.getState().activeSection !== "chat") return;
    const activeId = useChatStore.getState().selectedThreadId;
    if (!activeId) return;
    const activeThread = useChatStore.getState().threadsById[activeId];
    if (!activeThread) return;
    syncThreadReadPoint(activeThread, { clearLocalStore: true });
  };

  if (typeof window !== "undefined") {
    window.addEventListener("focus", handleWindowFocus);
  }

  return () => {
    unsubChat();
    unsubUI();
    if (typeof window !== "undefined") {
      window.removeEventListener("focus", handleWindowFocus);
    }
  };
}
