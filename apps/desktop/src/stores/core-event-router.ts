import { sortThreads } from "@/shared/domain/threads";
import { getIpcClient } from "@/shared/api/ipc";
import { VI_AUTH_ERRORS, VI_CORE_ERRORS, VI_PHONE_SYNC_STAGES } from "@/shared/i18n/vi";
import type {
  ChatMessage,
  CoreBootstrapSnapshot,
  CoreEventDto,
} from "@/shared/types/ipc.generated";
import { nextMediaAssetVersion, resolveMediaAssetSrc } from "@/shared/lib/media-src";
import { formatClockNow } from "@/shared/utils/text";
import {
  clearPendingOpenThreadIfUnresolved,
  consumePendingDeepLinkPhoneLookup,
  navigateToThreadIfAllowed,
  resetPendingDeepLinkState,
  tryResolvePendingOpenThread,
} from "./deep-link";
import { useAuthStore } from "./use-auth-store";
import { useCallStore } from "./use-call-store";
import { useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useMediaCacheStore } from "./use-media-cache-store";
import { usePickerCatalogStore } from "./use-picker-catalog-store";
import { useSettingsStore } from "./use-settings-store";
import { useUIStore } from "./use-ui-store";

export function bootstrapStores(snap: CoreBootstrapSnapshot): void {
  const sorted = sortThreads(snap.threads, snap.settings);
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

  useSettingsStore.getState().setSettings(snap.settings);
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
  chat.setThreads(sorted);
  chat.selectThread(null);
  chat.setInfoDrawerOpen(snap.settings.info_drawer_open);
  chat.setPinnedPacks(snap.pinned_packs);
  chat.setIsSyncing(snap.sync_running);
  chat.setPhoneSyncRunning(snap.phone_sync_running);

  catalog.setPopularStickers(snap.popular_stickers);
  catalog.setOnionStickers(snap.onion_stickers);
  for (const p of snap.pinned_packs) {
    catalog.setStickerPackItems(p.cate_id, p.items);
  }
}

export function dispatchCoreEvent(event: CoreEventDto): void {
  const auth = useAuthStore.getState();
  const ui = useUIStore.getState();
  const chat = useChatStore.getState();
  const contacts = useContactsStore.getState();
  const media = useMediaCacheStore.getState();
  const catalog = usePickerCatalogStore.getState();

  switch (event.type) {
    case "QrReady":
      auth.setQrReady(event.payload.qr_data_url || null);
      return;

    case "QrScanned":
      auth.setQrScanned(event.payload.name, event.payload.avatar);
      return;

    case "QrExpired": {
      const copy = VI_AUTH_ERRORS[event.payload.reason];
      auth.setQrExpired(`${copy.title}: ${copy.detail}`);
      return;
    }

    case "LoginSuccess": {
      const switchingAccount = Boolean(auth.uin && auth.uin !== event.payload.uin);
      if (switchingAccount) {
        resetPendingDeepLinkState();
        ui.setPhoneLookupOpen(false);
        chat.resetChatSession();
        contacts.resetContacts();
        media.resetMediaCache();
        catalog.resetPickerCatalog();
        useCallStore.getState().resetCall();
      }
      auth.setLoggedIn({
        uin: event.payload.uin,
        displayName: event.payload.name,
        avatar: event.payload.avatar,
      });
      auth.setSavedAccounts(
        auth.savedAccounts.map((a) => ({
          ...a,
          is_current: a.uin === event.payload.uin,
        })),
      );
      void auth.refreshSavedAccounts();
      ui.setStatusMessage("Đã đăng nhập");
      ui.showToast(`Chào mừng ${event.payload.name}`, "success");
      return;
    }

    case "LoginFailed": {
      const copy = VI_AUTH_ERRORS[event.payload.reason];
      const msg = `${copy.title}: ${copy.detail}`;
      auth.setLoginProgress(false, msg);
      ui.setStatusMessage(msg);
      return;
    }

    case "CaptchaRequired":
      auth.setCaptcha(event.payload.token, event.payload.captcha_img);
      return;

    case "LoggedOut":
    case "SessionExpired":
      auth.setLoggedOut();
      chat.resetChatSession();
      contacts.resetContacts();
      media.resetMediaCache();
      catalog.resetPickerCatalog();
      useCallStore.getState().resetCall();
      resetPendingDeepLinkState();
      ui.setPhoneLookupOpen(false);
      ui.setSettingsOpen(false);
      ui.setStatusMessage(
        event.type === "SessionExpired"
          ? event.payload.message || VI_CORE_ERRORS[event.payload.code]
          : "Đã đăng xuất",
      );
      return;

    case "AccountSwitched": {
      const currentSettings = useSettingsStore.getState().settings;
      const sorted = currentSettings
        ? sortThreads(event.payload.threads, currentSettings)
        : event.payload.threads;
      auth.setLoggedIn({
        uin: event.payload.uin,
        displayName: event.payload.name,
        avatar: event.payload.avatar,
      });
      auth.setSavedAccounts(
        auth.savedAccounts.map((a) => ({
          ...a,
          is_current: a.uin === event.payload.uin,
        })),
      );
      void auth.refreshSavedAccounts();
      chat.resetChatSession();
      contacts.resetContacts();
      contacts.setContactAliases(event.payload.contact_aliases);
      media.resetMediaCache();
      catalog.resetPickerCatalog();
      useCallStore.getState().resetCall();
      chat.setThreads(sorted);
      chat.selectThread(null);
      resetPendingDeepLinkState();
      ui.setPhoneLookupOpen(false);
      ui.setSettingsOpen(false);
      ui.setStatusMessage(`Đã chuyển sang tài khoản ${event.payload.name}`);
      ui.showToast(`Đã chuyển sang ${event.payload.name}`, "success");
      return;
    }

    case "SessionUnreachable":
      ui.setStatusMessage(
        `Mất kết nối tạm thời: ${event.payload.message || VI_CORE_ERRORS[event.payload.code]}`,
      );
      return;

    case "ThreadsUpdated": {
      if (!auth.loggedIn || event.payload.threads.length === 0) return;
      const activeId = chat.selectedThreadId;
      const activeHasUnread =
        activeId != null &&
        event.payload.threads.some(
          (t) => t.id === activeId && (t.unread.unread_ids.length > 0 || t.unread.marked_unread),
        );
      chat.mergeThreadsUpdate(event.payload.threads);
      tryResolvePendingOpenThread();
      if (activeId && activeHasUnread && (typeof document === "undefined" || !document.hidden)) {
        void getIpcClient().markThreadReadLocal(activeId);
      }
      ui.setStatusMessage(`Trực tuyến · Cập nhật ${formatClockNow()}`);
      return;
    }

    case "MessageSent": {
      const now = formatClockNow();
      const finalId = event.payload.msg_id || `out_${event.payload.client_message_id}`;
      const msg: ChatMessage = {
        id: finalId,
        client_message_id: event.payload.client_message_id,
        sender: "Tôi",
        text: event.payload.text,
        time: now,
        is_outgoing: true,
        ts: Date.now(),
      };
      chat.reconcileSentMessageInThread(event.payload.thread_id, msg);
      ui.setStatusMessage(`Đã gửi tin nhắn lúc ${now}`);
      return;
    }

    case "StickerSent": {
      const now = formatClockNow();
      const finalId = event.payload.msg_id || `out_${event.payload.client_message_id}`;
      const msg: ChatMessage = {
        id: finalId,
        client_message_id: event.payload.client_message_id,
        sender: "Tôi",
        text: "[Nhãn dán]",
        time: now,
        is_outgoing: true,
        ts: Date.now(),
        sticker_id: event.payload.sticker_id,
        sticker_cate_id: event.payload.cate_id,
        sticker_type: event.payload.sticker_type,
      };
      chat.reconcileSentMessageInThread(event.payload.thread_id, msg);
      ui.setStatusMessage(`Đã gửi nhãn dán lúc ${now}`);
      return;
    }

    case "GifSent": {
      const now = formatClockNow();
      const finalId = event.payload.msg_id || `out_${event.payload.client_message_id}`;
      const msg: ChatMessage = {
        id: finalId,
        client_message_id: event.payload.client_message_id,
        kind: "gif",
        sender: "Tôi",
        text: "[GIF]",
        time: now,
        is_outgoing: true,
        ts: Date.now(),
        link_url: event.payload.gif.url,
        link_thumb: event.payload.gif.thumb_url || event.payload.gif.url,
      };
      chat.reconcileSentMessageInThread(event.payload.thread_id, msg);
      ui.setStatusMessage(`Đã gửi GIF lúc ${now}`);
      return;
    }

    case "AttachmentSent":
      chat.reconcileSentMessageInThread(event.payload.thread_id, event.payload.msg);
      ui.setStatusMessage(`Đã gửi đính kèm lúc ${formatClockNow()}`);
      return;

    case "CallHistoryRecorded":
      chat.reconcileSentMessageInThread(event.payload.thread_id, event.payload.msg);
      return;

    case "QuoteSent": {
      const now = formatClockNow();
      const finalId = event.payload.msg_id || `out_${event.payload.client_message_id}`;
      const msg: ChatMessage = {
        id: finalId,
        client_message_id: event.payload.client_message_id,
        sender: "Tôi",
        text: event.payload.text,
        time: now,
        is_outgoing: true,
        ts: Date.now(),
        reply_to_id: event.payload.quoted.id,
        reply_to_sender: event.payload.quoted.sender,
        reply_to_text: event.payload.quoted.text,
      };
      chat.reconcileSentMessageInThread(event.payload.thread_id, msg);
      ui.setStatusMessage(`Đã gửi trả lời lúc ${now}`);
      return;
    }

    case "Reacted":
      chat.reactToMessage(
        event.payload.thread_id,
        event.payload.msg_id,
        event.payload.ts,
        event.payload.reaction,
        false,
      );
      ui.setStatusMessage("Đã thả cảm xúc");
      return;

    case "ReactFailed":
      chat.reactToMessage(
        event.payload.thread_id,
        event.payload.msg_id,
        event.payload.ts,
        event.payload.reaction,
        true,
      );
      ui.setStatusMessage("Thả cảm xúc thất bại");
      return;

    case "ThreadDeleted":
      chat.removeThreadLocal(event.payload.thread_id, event.payload.aliases);
      ui.setStatusMessage("Đã xóa hội thoại");
      return;

    case "MessageDeleted":
      chat.deleteMessageLocal(event.payload.thread_id, event.payload.msg_id, event.payload.ts);
      ui.setStatusMessage("Đã xóa tin nhắn khỏi lịch sử máy này");
      return;

    case "MessageRecalled":
      chat.recallMessageLocal(event.payload.thread_id, event.payload.msg_id, event.payload.ts);
      ui.setStatusMessage("Đã thu hồi tin nhắn");
      return;

    case "SendFailed": {
      const msg = event.payload.error || VI_CORE_ERRORS[event.payload.code];
      ui.setStatusMessage(msg);
      ui.showToast(msg, "error");
      return;
    }

    case "HistoryReachedStart":
      chat.setHistoryReachedStart(event.payload.thread_id, true);
      ui.showToast("Đã hiển thị toàn bộ lịch sử hội thoại này", "info");
      return;

    case "StickerImageReady": {
      const src = resolveMediaAssetSrc(event.payload.path, nextMediaAssetVersion());
      if (src) {
        media.putMedia(event.payload.key, src);
      }
      return;
    }

    case "StickerStoreLoaded":
      catalog.setStickerStorePacks(event.payload.packs);
      return;

    case "OwnedStickerPacksLoaded":
      catalog.setOwnedStickerPacks(event.payload.packs);
      return;

    case "StickerPackItemsLoaded":
      catalog.setStickerPackItems(event.payload.cate_id, event.payload.items);
      return;

    case "StickerSearchResults":
      catalog.setStickerSearchResults(event.payload.items);
      return;

    case "TrendingGifsLoaded":
      catalog.setTrendingGifs(
        event.payload.items,
        event.payload.offset,
        event.payload.has_more,
        event.payload.error,
      );
      return;

    case "GifSearchResults":
      catalog.setGifSearchResults(
        event.payload.keyword,
        event.payload.items,
        event.payload.offset,
        event.payload.has_more,
        event.payload.error,
      );
      return;

    case "GifCategoriesLoaded":
      catalog.setGifCategories(event.payload.categories);
      return;

    case "GifCategoryItemsLoaded":
      catalog.setGifCategoryItems(
        event.payload.cate_id,
        event.payload.items,
        event.payload.offset,
        event.payload.has_more,
        event.payload.error,
      );
      return;

    case "StickerSuggestKeywordsLoaded":
      media.setStickerSuggestKeywords(event.payload.keywords, event.payload.max_words);
      return;

    case "ComposerStickerSuggestions":
      media.setComposerStickerSuggestions(event.payload.items);
      return;

    case "LinkPreviewReady":
      media.setLinkMetadata(event.payload.meta.url, event.payload.meta);
      return;

    case "FileDownloaded":
      ui.showToast(
        event.payload.ok
          ? `Đã lưu tệp: ${event.payload.file_name} (${event.payload.path})`
          : `Tải tệp thất bại: ${event.payload.error ?? "không xác định"}`,
        event.payload.ok ? "success" : "error",
      );
      return;

    case "LocalDataWiped":
      chat.clearAllMessagesLocal();
      media.resetMediaCache();
      catalog.resetPickerCatalog();
      ui.showToast("Đã xóa dữ liệu tin nhắn cục bộ", "info");
      ui.setStatusMessage("Đã xóa dữ liệu tin nhắn cục bộ");
      return;

    case "StatusUpdate":
      ui.setStatusMessage(event.payload.message);
      return;

    case "RefreshFinished": {
      const msg =
        event.payload.errors.length === 0
          ? `Đã làm mới ${event.payload.threads} hội thoại (${event.payload.messages} tin nhắn)`
          : `Làm mới ${event.payload.threads} hội thoại · ${event.payload.errors.length} lỗi`;
      ui.setStatusMessage(msg);
      if (event.payload.manual) ui.showToast(msg, "info");
      clearPendingOpenThreadIfUnresolved();
      return;
    }

    case "SyncFinished": {
      const msg = event.payload.cancelled
        ? `Đã dừng đồng bộ (đã thêm ${event.payload.added} tin nhắn)`
        : `Đồng bộ hoàn tất: +${event.payload.added} tin nhắn`;
      chat.setIsSyncing(false);
      ui.setStatusMessage(msg);
      ui.showToast(msg, "info");
      return;
    }

    case "PhoneSyncProgress":
      chat.setPhoneSyncRunning(true);
      chat.setPhoneSyncProgress({
        current: event.payload.progress,
        total: 100,
        stage: VI_PHONE_SYNC_STAGES[event.payload.stage],
      });
      return;

    case "PhoneSyncFinished": {
      const msg = event.payload.error
        ? `Đồng bộ điện thoại lỗi: ${event.payload.code ? VI_CORE_ERRORS[event.payload.code] : event.payload.error}`
        : event.payload.cancelled
          ? event.payload.added > 0
            ? `Đã dừng đồng bộ (${event.payload.added} tin nhắn)`
            : "Đã dừng đồng bộ điện thoại"
          : event.payload.added > 0
            ? `Đã đồng bộ ${event.payload.added} tin nhắn (${event.payload.active_threads} hội thoại)`
            : `Đồng bộ hoàn tất (${event.payload.active_threads} hội thoại)`;
      const currentSettings = useSettingsStore.getState().settings;
      const sorted = currentSettings
        ? sortThreads(event.payload.threads, currentSettings)
        : event.payload.threads;
      chat.setPhoneSyncRunning(false);
      chat.setPhoneSyncProgress({
        current: event.payload.error ? 0 : 1,
        total: 1,
        stage: msg,
      });
      if (sorted.length > 0) chat.setThreads(sorted);
      ui.showToast(msg, event.payload.error ? "error" : "info");
      return;
    }

    case "MuteSnapshotSynced":
      useSettingsStore.getState().syncMuteSnapshot(event.payload.muted_threads);
      return;

    case "MuteEventsReceived":
      useSettingsStore.getState().applyMuteEvents(event.payload.events);
      chat.applyMuteEvents(event.payload.events);
      return;

    case "SettingsUpdated":
      useSettingsStore.getState().setSettings(event.payload.settings);
      chat.applySettingsSync(event.payload.settings);
      return;

    case "NotificationAuthorization":
      if (event.payload.status_label ?? event.payload.error) {
        ui.setStatusMessage(event.payload.status_label ?? event.payload.error ?? "");
      }
      return;

    case "UpdateCheckFinished":
      ui.setUpdateCheckFinished(
        event.payload.ok,
        event.payload.info,
        event.payload.error ?? null,
        event.payload.silent,
      );
      return;

    case "UpdateDownloadStatus":
      ui.setUpdateDownloadStatus(event.payload.phase === "Downloading", event.payload.message);
      return;

    case "UpdateDownloadProgress":
      ui.setUpdateDownloadProgress({
        downloaded: event.payload.downloaded,
        total: event.payload.total,
      });
      return;

    case "UpdateAppliedAndRestarting":
      ui.setUpdateApplied(event.payload.version);
      return;

    case "PhoneLookupSuccess": {
      const profile = event.payload.profile;
      contacts.setPhoneLookupResult(profile);
      if (profile.friendship) {
        contacts.setFriendStatus(profile.user_id, profile.friendship);
      }
      if (consumePendingDeepLinkPhoneLookup(profile.phone)) {
        const existingThread = chat.threads.find((t) => !t.is_group && t.id === profile.user_id);
        if (
          existingThread &&
          (profile.friendship === "Friend" || existingThread.messages.length > 0)
        ) {
          navigateToThreadIfAllowed(existingThread);
        } else {
          ui.setPhoneLookupOpen(true);
        }
      }
      return;
    }

    case "PhoneLookupFailed":
      contacts.setPhoneLookupError(event.payload.error);
      if (consumePendingDeepLinkPhoneLookup()) {
        ui.setPhoneLookupOpen(true);
      }
      return;

    case "FriendStatusChecked":
      contacts.setFriendStatus(event.payload.user_id, event.payload.status);
      if (event.payload.status !== "IncomingPending") {
        contacts.removeFriendRequest(event.payload.user_id);
      }
      if (event.payload.online) {
        contacts.setUserOnline(event.payload.user_id, event.payload.online);
      }
      return;

    case "FriendRequestsLoaded":
      contacts.setFriendRequests(event.payload);
      return;

    case "ContactAliasesSynced":
      contacts.setContactAliases(event.payload.aliases);
      return;

    case "CallStateChanged":
      useCallStore.getState().applyCallState(event.payload);
      return;
    case "CallAudioLevels":
      useCallStore.getState().applyAudioLevels(event.payload);
      return;
  }
}
