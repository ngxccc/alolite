import { formatCoreErrorReason, VI_CORE_ERRORS } from "@/shared/i18n/vi";
import { nextMediaAssetVersion, resolveMediaAssetSrc } from "@/shared/lib/media-src";
import type { ChatMessage, CoreEventDto } from "@/shared/types/ipc.generated";
import { formatClockNow } from "@/shared/utils/text";
import { tryResolvePendingOpenThread } from "../deep-link";
import { syncThreadReadPoint } from "../read-point-sync";
import { useAuthStore } from "../use-auth-store";
import { type ChatStoreState, useChatStore } from "../use-chat-store";
import { useMediaCacheStore } from "../use-media-cache-store";
import { usePickerCatalogStore } from "../use-picker-catalog-store";
import { useSettingsStore } from "../use-settings-store";
import { type UIState, useUIStore } from "../use-ui-store";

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

export function handleMessagingAndMediaEvent(event: CoreEventDto): boolean {
  const auth = useAuthStore.getState();
  const ui = useUIStore.getState();
  const chat = useChatStore.getState();
  const media = useMediaCacheStore.getState();
  const catalog = usePickerCatalogStore.getState();

  switch (event.type) {
    case "TypingStatusReceived": {
      if (!auth.loggedIn) return true;
      const showTyping = useSettingsStore.getState().settings?.show_typing_indicator ?? true;
      if (!showTyping) return true;
      chat.setTypingStatus(
        event.payload.thread_id,
        event.payload.sender_id,
        event.payload.is_typing,
      );
      return true;
    }

    case "MessageDeliveryUpdated": {
      if (!auth.loggedIn) return true;
      chat.updateMessageDelivery(
        event.payload.thread_id,
        event.payload.msg_id,
        event.payload.delivery,
        event.payload.seen_uids,
        event.payload.delivered_uids,
      );
      return true;
    }

    case "ThreadsUpdated": {
      if (!auth.loggedIn || event.payload.threads.length === 0) return true;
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
        const activeThread = useChatStore.getState().threadsById[activeId];
        if (activeThread) {
          syncThreadReadPoint(activeThread, { forceMarkLocal: true });
        }
      }
      ui.setStatusMessage(`Trực tuyến · Cập nhật ${formatClockNow()}`);
      return true;
    }

    case "MessageSent":
      commitOutgoingSentMessage(
        chat,
        ui,
        event.payload,
        { text: event.payload.text },
        "Đã gửi tin nhắn",
      );
      return true;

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
      return true;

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
      return true;

    case "AttachmentSent":
      chat.reconcileSentMessageInThread(event.payload.thread_id, event.payload.msg);
      ui.setStatusMessage(`Đã gửi đính kèm lúc ${formatClockNow()}`);
      return true;

    case "CallHistoryRecorded":
      chat.reconcileSentMessageInThread(event.payload.thread_id, event.payload.msg);
      return true;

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
      return true;

    case "Reacted":
      chat.reactToMessage(
        event.payload.thread_id,
        event.payload.msg_id,
        event.payload.ts,
        event.payload.reaction,
        false,
      );
      ui.setStatusMessage("Đã thả cảm xúc");
      return true;

    case "ReactFailed":
      chat.reactToMessage(
        event.payload.thread_id,
        event.payload.msg_id,
        event.payload.ts,
        event.payload.reaction,
        true,
      );
      ui.setStatusMessage("Thả cảm xúc thất bại");
      return true;

    case "ThreadDeleted":
      chat.removeThreadLocal(event.payload.thread_id, event.payload.aliases);
      ui.setStatusMessage("Đã xóa hội thoại");
      return true;

    case "MessageDeleted":
      chat.deleteMessageLocal(event.payload.thread_id, event.payload.msg_id, event.payload.ts);
      ui.setStatusMessage("Đã xóa tin nhắn khỏi lịch sử máy này");
      return true;

    case "MessageRecalled":
      chat.recallMessageLocal(event.payload.thread_id, event.payload.msg_id, event.payload.ts);
      ui.setStatusMessage("Đã thu hồi tin nhắn");
      return true;

    case "SendFailed": {
      const msg = event.payload.reason
        ? formatCoreErrorReason(event.payload.reason, event.payload.params)
        : event.payload.error || VI_CORE_ERRORS[event.payload.code];
      ui.setStatusMessage(msg);
      ui.showToast(msg, "error");
      return true;
    }

    case "HistoryReachedStart":
      if (chat.selectedThreadId !== null && event.payload.thread_id !== chat.selectedThreadId) {
        return true;
      }
      chat.setHistoryReachedStart(event.payload.thread_id, true);
      ui.showToast("Đã hiển thị toàn bộ lịch sử hội thoại này", "info");
      return true;

    case "ThreadHistoryPageLoaded":
      if (chat.selectedThreadId !== null && event.payload.thread_id !== chat.selectedThreadId) {
        return true;
      }
      chat.setLocalHistoryPage(event.payload.thread_id, {
        hasMore: event.payload.has_more_local,
        beforeTs: event.payload.next_before_ts ?? null,
        beforeMsgId: event.payload.next_before_msg_id ?? null,
      });
      return true;

    case "StickerImageReady": {
      const src = resolveMediaAssetSrc(event.payload.path, nextMediaAssetVersion());
      if (src) {
        media.putMedia(event.payload.key, src);
      }
      return true;
    }

    case "StickerStoreLoaded":
      catalog.setStickerStorePacks(event.payload.packs);
      return true;

    case "OwnedStickerPacksLoaded":
      catalog.setOwnedStickerPacks(event.payload.packs);
      return true;

    case "StickerPackItemsLoaded":
      catalog.setStickerPackItems(event.payload.cate_id, event.payload.items);
      return true;

    case "StickerDetailLoaded":
      catalog.setStickerDetail(event.payload.item);
      return true;

    case "StickerDetailFailed":
      catalog.failStickerDetailFetch(event.payload.sticker_id);
      return true;

    case "StickerSearchResults":
      catalog.setStickerSearchResults(event.payload.items);
      return true;

    case "TrendingGifsLoaded":
      catalog.setTrendingGifs(
        event.payload.items,
        event.payload.offset,
        event.payload.has_more,
        event.payload.error,
      );
      return true;

    case "GifSearchResults":
      catalog.setGifSearchResults(
        event.payload.keyword,
        event.payload.items,
        event.payload.offset,
        event.payload.has_more,
        event.payload.error,
      );
      return true;

    case "GifCategoriesLoaded":
      catalog.setGifCategories(event.payload.categories);
      return true;

    case "GifCategoryItemsLoaded":
      catalog.setGifCategoryItems(
        event.payload.cate_id,
        event.payload.items,
        event.payload.offset,
        event.payload.has_more,
        event.payload.error,
      );
      return true;

    case "StickerSuggestKeywordsLoaded":
      media.setStickerSuggestKeywords(event.payload.keywords, event.payload.max_words);
      return true;

    case "ComposerStickerSuggestions":
      catalog.upsertStickerDetails(event.payload.items);
      media.setComposerStickerSuggestions(event.payload.items);
      return true;

    case "LinkPreviewReady":
      media.setLinkMetadata(event.payload.meta.url, event.payload.meta);
      return true;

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
      return true;
    }

    default:
      return false;
  }
}
