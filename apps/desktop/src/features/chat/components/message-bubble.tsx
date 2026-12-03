import { Star } from "lucide-react";
import { reactMessage } from "@/shared/commands";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import {
  ChatBubble,
  ChatBubbleAvatar,
  ChatBubbleMessage,
  ChatBubbleTimestamp,
} from "@/shared/ui/chat";
import { cn } from "cn";
import { useChatStore, useMediaCacheStore, useSettingsStore, useUIStore } from "@/stores";
import {
  isFileMessage,
  isGifUrl,
  isPhotoMessage,
  isVideoMessage,
  parseCallCard,
} from "@/features/chat/utils/messages";
import {
  CallCardMedia,
  FileMessageMedia,
  LinkPreviewCard,
  PhotoMessageMedia,
  StickerMessageMedia,
  VideoMessageMedia,
} from "./message-media";
import { ContextMenu, ContextMenuTrigger } from "@/shared/ui/context-menu";
import { MessageReactionsChip } from "./message-reactions";
import { MessageContextMenu } from "./message-actions";
import { MessageText } from "./message-text";
import type { ResolvedSender } from "./use-sender-lookup";

interface MessageBubbleProps {
  msg: ChatMessage;
  thread: Thread;
  isGroupedWithPrev: boolean;
  highlighted: boolean;
  senderInfo: ResolvedSender | null;
  mentionNames?: readonly string[];
  jumpToQuoted: (msg: ChatMessage) => void;
  resolveReplySenderName: (raw?: string | null) => string;
  setRef: (el: HTMLDivElement | null) => void;
}

export function MessageBubble({
  msg,
  thread,
  isGroupedWithPrev,
  highlighted,
  senderInfo,
  mentionNames,
  jumpToQuoted,
  resolveReplySenderName,
  setRef,
}: MessageBubbleProps) {
  const doubleClickToReply = useSettingsStore((s) => s.settings?.double_click_to_reply ?? false);
  const downloadDir = useSettingsStore((s) => s.settings?.download_dir ?? "");
  const setReplyingTo = useChatStore((s) => s.setReplyingTo);
  const reactToMessage = useChatStore((s) => s.reactToMessage);
  const mediaCache = useMediaCacheStore((s) => s.mediaCache);
  const inlineVideoSupported = useUIStore((s) => s.inlineVideoSupported);
  const inlineVideoReason = useUIStore((s) => s.inlineVideoReason);
  const showToast = useUIStore((s) => s.showToast);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const setStatusMessage = useUIStore((s) => s.setStatusMessage);

  const isRecalled = msg.text.trim() === "[Tin nhắn đã thu hồi]";
  const callCard = parseCallCard(msg);
  const isBareSticker = Boolean(msg.sticker_id);
  const isTextOrRich = !isBareSticker;
  const isPhotoBubble =
    !isRecalled &&
    !msg.sticker_id &&
    !callCard &&
    isPhotoMessage(msg) &&
    Boolean(msg.link_thumb ?? msg.link_url ?? isGifUrl(msg.text));
  const isFileBubble =
    !isRecalled && !msg.sticker_id && !callCard && isFileMessage(msg) && Boolean(msg.link_url);
  const isFlushMedia = (isPhotoBubble || isFileBubble) && !msg.reply_to_text;
  const bubbleVariant = msg.is_outgoing ? "sent" : "received";

  const handleReaction = (reaction: string) => {
    reactToMessage(thread.id, msg.id, msg.ts, reaction, false);
    setStatusMessage("Đã thả cảm xúc");
    void reactMessage(thread.id, thread.is_group, msg, reaction);
  };

  const bubbleContent = (
    <ChatBubble
      ref={setRef}
      variant={bubbleVariant}
      onDoubleClick={() => {
        if (doubleClickToReply && !isRecalled) {
          setReplyingTo(msg);
        }
      }}
      className={cn(highlighted && "rounded-lg bg-primary/10 p-1 ring-2 ring-primary/60")}
    >
      {!msg.is_outgoing && senderInfo ? (
        !isGroupedWithPrev ? (
          <ChatBubbleAvatar
            id={senderInfo.id}
            name={senderInfo.name}
            avatarUrl={senderInfo.avatar}
            size={32}
            mediaCache={mediaCache}
          />
        ) : (
          <div className="w-8 shrink-0" />
        )
      ) : null}

      <div
        className={cn(
          "relative flex max-w-full min-w-0 flex-col",
          msg.is_outgoing ? "items-end" : "items-start",
        )}
      >
        <ChatBubbleMessage
          variant={bubbleVariant}
          className={cn(
            isBareSticker && "border-none bg-transparent p-0 shadow-none",
            isFlushMedia && "overflow-hidden p-0",
            isRecalled && "italic opacity-70",
          )}
        >
          {!msg.is_outgoing &&
          thread.is_group &&
          !isGroupedWithPrev &&
          senderInfo &&
          isTextOrRich &&
          !isRecalled ? (
            <div
              className={cn(
                "text-xs font-semibold text-foreground select-none",
                isFlushMedia ? "px-3 pt-2 pb-1" : "mb-1",
              )}
            >
              {senderInfo.name}
            </div>
          ) : null}

          {msg.reply_to_text ? (
            <Button
              type="button"
              variant="ghost"
              onClick={() => jumpToQuoted(msg)}
              className="mb-2 flex h-auto w-full items-stretch justify-start gap-2 rounded-md border border-border bg-background px-2.5 py-1.5 text-left text-xs font-normal whitespace-normal hover:bg-accent/50"
            >
              <div className="w-0.5 shrink-0 rounded-full bg-primary" />
              <div className="flex min-w-0 flex-col">
                <span className="text-[11px] font-semibold text-foreground">
                  {resolveReplySenderName(msg.reply_to_sender)}
                </span>
                <span className="max-w-75 truncate text-muted-foreground">{msg.reply_to_text}</span>
              </div>
            </Button>
          ) : null}

          {isRecalled ? (
            <span>Tin nhắn đã được thu hồi</span>
          ) : msg.sticker_id ? (
            <StickerMessageMedia msg={msg} />
          ) : callCard ? (
            <CallCardMedia callCard={callCard} />
          ) : isVideoMessage(msg) && msg.link_url ? (
            <VideoMessageMedia
              msg={msg}
              mentionNames={mentionNames}
              downloadDir={downloadDir}
              inlineVideoSupported={inlineVideoSupported}
              inlineVideoReason={inlineVideoReason}
              onNotify={(message) => showToast(message)}
            />
          ) : isPhotoBubble ? (
            <PhotoMessageMedia
              msg={msg}
              mentionNames={mentionNames}
              flush={isFlushMedia}
              onOpenViewer={(texKey, fullUrl) =>
                setImageViewerState({
                  texKey,
                  fullUrl,
                  title: msg.link_title ?? "Hình ảnh",
                  sender: senderInfo?.name ?? msg.sender,
                  time: msg.time,
                })
              }
            />
          ) : isFileBubble ? (
            <FileMessageMedia msg={msg} downloadDir={downloadDir} flush={isFlushMedia} />
          ) : (
            <div className="min-w-0">
              <MessageText
                msg={msg}
                mentionNames={mentionNames}
                className="wrap-anywhere select-text"
              />
              <LinkPreviewCard msg={msg} />
            </div>
          )}

          {isTextOrRich && !isRecalled ? (
            <ChatBubbleTimestamp
              timestamp={msg.time}
              className={cn(
                isFlushMedia && "px-3 pb-2",
                msg.is_outgoing
                  ? "justify-end text-bubble-out-foreground/60"
                  : "text-muted-foreground",
              )}
            >
              {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
              {msg.is_outgoing &&
              ((msg.delivery as string) === "seen" || msg.delivery === "Read") ? (
                <span className="opacity-80">· Đã xem</span>
              ) : msg.is_outgoing &&
                ((msg.delivery as string) === "sent" ||
                  msg.delivery === "ServerAccepted" ||
                  msg.delivery === "Delivered") ? (
                <span className="opacity-60">· Đã gửi</span>
              ) : null}
            </ChatBubbleTimestamp>
          ) : null}
        </ChatBubbleMessage>

        {isBareSticker || isRecalled ? (
          <div className="flex items-center gap-1 px-1 pt-0.5 text-xs text-muted-foreground select-none">
            <span>{msg.time}</span>
            {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
          </div>
        ) : null}

        <MessageReactionsChip reactions={msg.reactions} isOutgoing={msg.is_outgoing} />
      </div>
    </ChatBubble>
  );

  if (isRecalled) return bubbleContent;

  return (
    <ContextMenu>
      <ContextMenuTrigger render={bubbleContent} />
      <MessageContextMenu msg={msg} thread={thread} onSelectReaction={handleReaction} />
    </ContextMenu>
  );
}
