import type { CoreBootstrapSnapshot, CoreEventDto } from "@/shared/types/ipc.generated";
import { handleAuthAndSyncEvent } from "./core-event-router/handlers-auth-and-sync";
import { handleMessagingAndMediaEvent } from "./core-event-router/handlers-messaging-and-media";
import { handleSocialAndFeatureEvent } from "./core-event-router/handlers-social-and-features";
import { useAuthStore } from "./use-auth-store";
import { useBusinessStore } from "./use-business-store";
import { useCallStore } from "./use-call-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { usePickerCatalogStore } from "./use-picker-catalog-store";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

export function bootstrapStores(snap: CoreBootstrapSnapshot): void {
  const auth = useAuthStore.getState();
  const ui = useUIStore.getState();
  const chat = useChatStore.getState();
  const call = useCallStore.getState();
  const contacts = useContactsStore.getState();
  const catalog = usePickerCatalogStore.getState();

  auth.setBootstrapped(true, snap.app_version);
  if (snap.logged_in) {
    auth.setLoggedIn({
      uin: snap.uin,
      displayName: snap.display_name,
      avatar: snap.avatar,
    });
  } else {
    auth.setLoggedOut();
  }
  auth.setSavedAccounts(snap.saved_accounts);

  ui.setDevMode(snap.dev_mode);
  ui.setAppMeta({
    appLogoDataUrl: snap.app_logo_data_url,
    activeDbPath: snap.active_db_path,
    inlineVideoSupported: snap.inline_video_supported,
    inlineVideoReason: snap.inline_video_reason ?? null,
  });

  useSettingsStore.getState().setSettings(snap.settings, { authoritative: true });
  call.setSelectedDevices(
    snap.settings.selected_mic_device || null,
    snap.settings.selected_speaker_device || null,
  );
  call.setAudioConfig(
    snap.settings.auto_mic_agc,
    snap.settings.auto_speaker_agc,
    snap.settings.mic_gain_percent,
    snap.settings.speaker_gain_percent,
  );
  call.setVoiceCallSupport(snap.voice_call_supported, snap.voice_call_reason ?? null);
  contacts.setContactAliases(snap.contact_aliases);
  chat.setConversationLabels(snap.conversation_labels);
  useBusinessStore.getState().setQuickMessages(snap.quick_messages);
  chat.hydrateDrafts(snap.logged_in ? snap.uin : null);
  chat.hydrateBootstrap({
    threads: snap.threads,
    infoDrawerOpen: snap.settings.info_drawer_open,
    pinnedPacks: snap.pinned_packs,
    isSyncing: snap.sync_running,
    phoneSyncRunning: snap.phone_sync_running,
  });

  catalog.hydrateStickerBootstrap(snap.popular_stickers, snap.onion_stickers, snap.pinned_packs);
}

export function dispatchCoreEvent(event: CoreEventDto): void {
  if (handleAuthAndSyncEvent(event)) return;
  if (handleMessagingAndMediaEvent(event)) return;
  handleSocialAndFeatureEvent(event);
}
