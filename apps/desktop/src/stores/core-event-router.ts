import { formatBoardErrorMessage } from "@/shared/domain/board";
import { formatPollErrorMessage } from "@/shared/domain/polls";
import { resolveGroupThread } from "@/shared/domain/threads";
import { getIpcClient } from "@/shared/api/ipc";
import {
  formatCoreErrorReason,
  VI_AUTH_ERRORS,
  VI_CORE_ERRORS,
  VI_PHONE_SYNC_STAGES,
} from "@/shared/i18n/vi";
import { nextMediaAssetVersion, resolveMediaAssetSrc } from "@/shared/lib/media-src";
import type {
  ChatMessage,
  CoreBootstrapSnapshot,
  CoreEventDto,
} from "@/shared/types/ipc.generated";
import { formatClockNow } from "@/shared/utils/text";
import { resolveNewestSeenMessageId } from "@/shared/domain/threads";
import {
  clearPendingOpenThreadIfUnresolved,
  consumePendingDeepLinkPhoneLookup,
  navigateToThreadIfAllowed,
  tryResolvePendingOpenThread,
} from "./deep-link";
import { resetAccountSession } from "./session-reset";
import { useAuthStore } from "./use-auth-store";
import { useBusinessStore } from "./use-business-store";
import { useCallStore } from "./use-call-store";
import { type ChatStoreState, useChatStore } from "./use-chat-store";
import { useContactsStore } from "./use-contacts-store";
import { useMediaCacheStore } from "./use-media-cache-store";
import { fetchPollDetailOnce } from "@/shared/commands/polls";
import { usePickerCatalogStore } from "./use-picker-catalog-store";
import { useBoardStore } from "./use-board-store";
import { usePollStore } from "./use-poll-store";
import { useSettingsStore } from "./use-settings-store";
import { type UIState, useUIStore } from "./use-ui-store";

function commitOutgoingSentMessage(
  chat: ChatStoreState,
  ui: UIState,
  payload: { thread_id: string; msg_id?: string | null; client_message_id: string },
  fields: Omit<ChatMessage, "id" | "client_message_id" | "sender" | "time" | "is_outgoing" | "ts">,
  statusPrefix: string,
): void {
  const now = formatClockNow();
  const msg: ChatMessage = {
    id: payload.msg_id || `out_${payload.client_message_id}`,
    client_message_id: payload.client_message_id,
    sender: "Tôi",
    time: now,
    is_outgoing: true,
    ts: Date.now(),
    delivery: "ServerAccepted",
    ...fields,
  };
  chat.reconcileSentMessageInThread(payload.thread_id, msg);
  ui.setStatusMessage(`${statusPrefix} lúc ${now}`);
}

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
        resetAccountSession();
      }
      auth.setLoggedIn({
        uin: event.payload.uin,
        displayName: event.payload.name,
        avatar: event.payload.avatar,
      });
      chat.hydrateDrafts(event.payload.uin);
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
      resetAccountSession();
      ui.setStatusMessage(
        event.type === "SessionExpired"
          ? event.payload.message || VI_CORE_ERRORS[event.payload.code]
          : "Đã đăng xuất",
      );
      return;

    case "AccountSwitched": {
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
      resetAccountSession();
      chat.hydrateDrafts(event.payload.uin);
      contacts.setContactAliases(event.payload.contact_aliases);
      chat.setThreads(event.payload.threads);
      chat.selectThread(null);
      ui.setStatusMessage(`Đã chuyển sang tài khoản ${event.payload.name}`);
      ui.showToast(`Đã chuyển sang ${event.payload.name}`, "success");
      return;
    }

    case "SessionUnreachable": {
      const msg = event.payload.message || VI_CORE_ERRORS[event.payload.code];
      ui.setStatusMessage(`Mất kết nối tạm thời: ${msg}`);
      ui.showToast(msg, "info");
      return;
    }

    case "TypingStatusReceived": {
      if (!auth.loggedIn) return;
      const showTyping = useSettingsStore.getState().settings?.show_typing_indicator ?? true;
      if (!showTyping) return;
      chat.setTypingStatus(
        event.payload.thread_id,
        event.payload.sender_id,
        event.payload.is_typing,
      );
      return;
    }

    case "MessageDeliveryUpdated": {
      if (!auth.loggedIn) return;
      chat.updateMessageDelivery(
        event.payload.thread_id,
        event.payload.msg_id,
        event.payload.delivery,
        event.payload.seen_uids,
        event.payload.delivered_uids,
      );
      return;
    }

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
      const isWindowActivelyViewed =
        typeof document === "undefined" ||
        (!document.hidden && (typeof document.hasFocus !== "function" || document.hasFocus()));
      if (activeId && activeHasUnread && isWindowActivelyViewed) {
        void getIpcClient().markThreadReadLocal(activeId);
        const settings = useSettingsStore.getState().settings;
        const blockSeen = (settings?.block_seen ?? false) || settings?.show_seen_status === false;
        if (!blockSeen) {
          const activeThread = useChatStore.getState().threadsById[activeId];
          const newestSeenId = activeThread ? resolveNewestSeenMessageId(activeThread) : "";
          if (activeThread && newestSeenId) {
            void getIpcClient().sendSeen(activeId, activeThread.is_group, newestSeenId);
          }
        }
      }
      ui.setStatusMessage(`Trực tuyến · Cập nhật ${formatClockNow()}`);
      return;
    }

    case "MessageSent":
      commitOutgoingSentMessage(
        chat,
        ui,
        event.payload,
        { text: event.payload.text },
        "Đã gửi tin nhắn",
      );
      return;

    case "StickerSent":
      commitOutgoingSentMessage(
        chat,
        ui,
        event.payload,
        {
          text: "[Nhãn dán]",
          sticker_id: event.payload.sticker_id,
          sticker_cate_id: event.payload.cate_id,
          sticker_type: event.payload.sticker_type,
        },
        "Đã gửi nhãn dán",
      );
      return;

    case "GifSent":
      commitOutgoingSentMessage(
        chat,
        ui,
        event.payload,
        {
          kind: "gif",
          text: "[GIF]",
          link_url: event.payload.gif.url,
          link_thumb: event.payload.gif.thumb_url || event.payload.gif.url,
        },
        "Đã gửi GIF",
      );
      return;

    case "AttachmentSent":
      chat.reconcileSentMessageInThread(event.payload.thread_id, event.payload.msg);
      ui.setStatusMessage(`Đã gửi đính kèm lúc ${formatClockNow()}`);
      return;

    case "CallHistoryRecorded":
      chat.reconcileSentMessageInThread(event.payload.thread_id, event.payload.msg);
      return;

    case "QuoteSent":
      commitOutgoingSentMessage(
        chat,
        ui,
        event.payload,
        {
          text: event.payload.text,
          reply_to_id: event.payload.quoted.id,
          reply_to_sender: event.payload.quoted.sender,
          reply_to_text: event.payload.quoted.text,
        },
        "Đã gửi trả lời",
      );
      return;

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
      const msg = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : event.payload.error || VI_CORE_ERRORS[event.payload.code];
      ui.setStatusMessage(msg);
      ui.showToast(msg, "error");
      return;
    }

    case "HistoryReachedStart":
      if (chat.selectedThreadId !== null && event.payload.thread_id !== chat.selectedThreadId) {
        return;
      }
      chat.setHistoryReachedStart(event.payload.thread_id, true);
      ui.showToast("Đã hiển thị toàn bộ lịch sử hội thoại này", "info");
      return;

    case "ThreadHistoryPageLoaded":
      if (chat.selectedThreadId !== null && event.payload.thread_id !== chat.selectedThreadId) {
        return;
      }
      chat.setLocalHistoryPage(event.payload.thread_id, {
        hasMore: event.payload.has_more_local,
        beforeTs: event.payload.next_before_ts,
        beforeMsgId: event.payload.next_before_msg_id,
      });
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

    case "StickerDetailLoaded":
      catalog.setStickerDetail(event.payload.item);
      return;

    case "StickerDetailFailed":
      catalog.failStickerDetailFetch(event.payload.sticker_id);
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
      catalog.upsertStickerDetails(event.payload.items);
      media.setComposerStickerSuggestions(event.payload.items);
      return;

    case "LinkPreviewReady":
      media.setLinkMetadata(event.payload.meta.url, event.payload.meta);
      return;

    case "FileDownloaded": {
      const downloadError = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : (event.payload.error ?? "không xác định");
      ui.showToast(
        event.payload.ok
          ? `Đã lưu tệp: ${event.payload.file_name} (${event.payload.path})`
          : `Tải tệp thất bại: ${downloadError}`,
        event.payload.ok ? "success" : "error",
      );
      return;
    }

    case "LocalDataWiped":
      chat.clearAllMessagesLocal();
      media.resetMediaCache();
      catalog.resetPickerCatalog();
      ui.showToast("Đã xóa dữ liệu tin nhắn cục bộ", "info");
      ui.setStatusMessage("Đã xóa dữ liệu tin nhắn cục bộ");
      void getIpcClient().refreshThreads(false);
      return;

    case "AppDataReset":
      auth.setLoggedOut();
      resetAccountSession();
      ui.showToast("Đã đặt lại toàn bộ dữ liệu ứng dụng", "info");
      ui.setStatusMessage("Đã đặt lại toàn bộ dữ liệu ứng dụng");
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
        stage: event.payload.status.trim() || VI_PHONE_SYNC_STAGES[event.payload.stage],
      });
      return;

    case "PhoneSyncFinished": {
      const resolvedPhoneSyncErr = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : event.payload.code
          ? VI_CORE_ERRORS[event.payload.code]
          : event.payload.error;
      const msg = event.payload.error
        ? `Đồng bộ điện thoại lỗi: ${resolvedPhoneSyncErr}`
        : event.payload.cancelled
          ? event.payload.added > 0
            ? `Đã dừng đồng bộ (${event.payload.added} tin nhắn)`
            : "Đã dừng đồng bộ điện thoại"
          : event.payload.added > 0
            ? `Đã đồng bộ ${event.payload.added} tin nhắn (${event.payload.active_threads} hội thoại)`
            : `Đồng bộ hoàn tất (${event.payload.active_threads} hội thoại)`;
      chat.setPhoneSyncRunning(false);
      chat.setPhoneSyncProgress({
        current: event.payload.error ? 0 : 1,
        total: 1,
        stage: msg,
      });
      if (event.payload.threads.length > 0) chat.setThreads(event.payload.threads);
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
      if (!event.payload.settings.show_typing_indicator) {
        chat.clearAllTyping();
      }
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
          ui.setProfileModalUser({
            userId: profile.user_id,
            name: profile.display_name || profile.zalo_name,
            avatar: profile.avatar,
          });
        }
      }
      return;
    }

    case "PhoneLookupFailed": {
      const msg = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : event.payload.error;
      contacts.setPhoneLookupError(msg);
      if (consumePendingDeepLinkPhoneLookup()) {
        ui.showToast(msg, "error");
      }
      return;
    }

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

    case "ConversationLabelsSynced":
      chat.setConversationLabels(event.payload.snapshot);
      return;

    case "QuickMessagesSynced":
      useBusinessStore.getState().setQuickMessages(event.payload.snapshot);
      return;

    case "ServerAutoReplyRulesSynced":
      useBusinessStore.getState().setServerAutoReplyRules(event.payload.snapshot);
      return;

    case "Business": {
      const bizStore = useBusinessStore.getState();
      const bizEv = event.payload;
      switch (bizEv.type) {
        case "BizAccountLoaded": {
          const ownUin = useAuthStore.getState().uin;
          if (ownUin && bizEv.payload.profile.user_id === ownUin) {
            bizStore.setOwnBizProfile(bizEv.payload.profile, ownUin);
          }
          return;
        }
        case "CatalogsLoaded":
          bizStore.setCatalogs(bizEv.payload.page);
          return;
        case "CatalogMutated":
          bizStore.upsertCatalog(
            bizEv.payload.result.item,
            bizEv.payload.result.version_ls_catalog,
          );
          return;
        case "CatalogDeleted":
          bizStore.removeCatalog(bizEv.payload.catalog_id);
          return;
        case "ProductsLoaded":
          bizStore.setCatalogProducts(bizEv.payload.catalog_id, bizEv.payload.page);
          return;
        case "ProductMutated":
          bizStore.upsertProduct(bizEv.payload.result.item);
          return;
        case "ProductsDeleted":
          bizStore.removeProducts(bizEv.payload.catalog_id, bizEv.payload.result.deleted_ids);
          return;
        default:
          return;
      }
    }

    case "CallStateChanged":
      useCallStore.getState().applyCallState(event.payload);
      return;
    case "CallVideoFrame":
      useCallStore.getState().applyVideoFrame(event.payload);
      return;
    case "CallAudioLevels":
      useCallStore.getState().applyAudioLevels(event.payload);
      return;

    case "PollCreated": {
      const { poll } = event.payload;
      usePollStore.getState().upsertPoll(poll);
      const targetThread = resolveGroupThread(chat.threadsById, poll.group_id);
      if (targetThread) {
        const now = formatClockNow();
        chat.reconcileSentMessageInThread(targetThread.id, {
          id: `poll_${poll.poll_id}`,
          kind: "poll",
          poll_id: poll.poll_id,
          sender: "Tôi",
          text: poll.question || "[Bình chọn]",
          time: now,
          is_outgoing: true,
          ts: poll.created_time > 0 ? poll.created_time : Date.now(),
        });
      }
      ui.showToast("Đã tạo bình chọn", "success");
      return;
    }

    case "PollDetailLoaded":
    case "PollUpdated":
      usePollStore.getState().upsertPoll(event.payload.poll);
      return;

    case "PollRealtimeUpdated": {
      const { update } = event.payload;
      usePollStore.getState().applyRealtimeUpdate(update);
      if (!update.detail && update.poll_id > 0) {
        void fetchPollDetailOnce(update.poll_id);
      }
      return;
    }

    case "PollLocked":
      usePollStore.getState().markPollLocked(event.payload.poll_id);
      ui.showToast("Đã khóa bình chọn", "info");
      return;

    case "PollShared":
      usePollStore.getState().setPending(event.payload.poll_id, false);
      ui.showToast("Đã chia sẻ bình chọn", "success");
      return;

    case "PollActionFailed": {
      const friendly = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : formatPollErrorMessage(event.payload.error);
      usePollStore.getState().recordActionFailure(event.payload.poll_id, friendly);
      if (event.payload.action !== "create_poll") {
        ui.showToast(friendly, "error");
      }
      return;
    }

    case "GroupBoardLoaded": {
      const { thread_id, topics, pinned_topics, board_version, total_count } = event.payload;
      useBoardStore
        .getState()
        .setGroupBoardLoaded(thread_id, topics, pinned_topics, board_version, total_count);
      return;
    }

    case "GroupRemindersLoaded":
      useBoardStore
        .getState()
        .mergeGroupReminders(event.payload.thread_id, event.payload.reminders);
      return;

    case "ReminderResponsesLoaded":
      useBoardStore.getState().setReminderResponses(event.payload.responses);
      return;

    case "OneOnOneRemindersLoaded":
      useBoardStore
        .getState()
        .setOneOnOneRemindersLoaded(event.payload.thread_id, event.payload.reminders);
      return;

    case "PersonalTodosLoaded":
      useBoardStore
        .getState()
        .setPersonalTodosLoaded(
          event.payload.todos,
          event.payload.scroll_id,
          event.payload.feature_disabled,
        );
      return;

    case "BoardActionFailed": {
      const friendly = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : formatBoardErrorMessage(event.payload.error);
      useBoardStore.getState().recordActionFailure(event.payload.scope_id, friendly);
      ui.showToast(friendly, "error");
      return;
    }
  }
}
