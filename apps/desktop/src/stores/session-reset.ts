import type { ResetAccountSessionOptions } from "./types";
export type { ResetAccountSessionOptions } from "./types";
import { resetPendingDeepLinkState } from "./deep-link";
import { useBusinessStore } from "./use-business-store";
import { useCallStore } from "./use-call-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useMediaCacheStore } from "./use-media-cache-store";
import { resetBoardInFlightCache } from "@/shared/commands/board";
import { resetPollInFlightCache } from "@/shared/commands/polls";
import { usePickerCatalogStore } from "./use-picker-catalog-store";
import { useBoardStore } from "./use-board-store";
import { usePollStore } from "./use-poll-store";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

/**
 * Resets all account-scoped store slices and pending deep-link state on logout,
 * session expiry, or account switch so no data leaks across accounts.
 */
export function resetAccountSession(options: ResetAccountSessionOptions = {}): void {
  resetPendingDeepLinkState();
  useChatStore.getState().resetChatSession();
  useContactsStore.getState().resetContacts();
  useMediaCacheStore.getState().resetMediaCache();
  usePickerCatalogStore.getState().resetPickerCatalog();
  useBoardStore.getState().resetBoard();
  resetBoardInFlightCache();
  usePollStore.getState().resetPolls();
  useBusinessStore.getState().resetBusiness();
  resetPollInFlightCache();
  useCallStore.getState().resetCall();
  useSettingsStore.getState().resetAccountSettings();

  const ui = useUIStore.getState();
  ui.setProfileModalUser(null);
  ui.setInChatSearchOpen(false);
  ui.setInChatSearchQuery("");
  ui.setImageViewerState(null);
  ui.setVideoViewerState(null);
  ui.setInfoDrawerView("main", "photos");
  ui.setPhoneSyncOpen(false);
  ui.setWipeConfirmOpen(false);
  if (options.closeSettings ?? true) {
    ui.setSettingsOpen(false);
  }
}
