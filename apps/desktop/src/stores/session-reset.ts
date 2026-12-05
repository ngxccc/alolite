import { resetPendingDeepLinkState } from "./deep-link";
import { useCallStore } from "./use-call-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useMediaCacheStore } from "./use-media-cache-store";
import { usePickerCatalogStore } from "./use-picker-catalog-store";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

export interface ResetAccountSessionOptions {
  closeSettings?: boolean;
}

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
  useCallStore.getState().resetCall();
  useSettingsStore.getState().resetAccountSettings();

  const ui = useUIStore.getState();
  ui.setPhoneLookupOpen(false);
  ui.setInChatSearchOpen(false);
  ui.setInChatSearchQuery("");
  ui.setImageViewerState(null);
  ui.setPhoneSyncOpen(false);
  ui.setWipeConfirmOpen(false);
  if (options.closeSettings ?? true) {
    ui.setSettingsOpen(false);
  }
}
