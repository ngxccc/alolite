import { cn } from "cn";
import { stripFallbackMediaPrefix } from "@/shared/domain/messages";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import type { classifyMessageBubble } from "@/shared/domain/messages";
import type { TimelineMessageItem } from "@/features/chat/utils/photo-albums";
import { ChatBubbleTimestamp } from "@/shared/ui/chat";
import { ContextMenu, ContextMenuTrigger } from "@/shared/ui/context-menu";
import { RichCardMedia } from "./rich-card";
import {
  CallCardMedia,
  FileMessageMedia,
  LinkPreviewCard,
  PhotoAlbumGrid,
  PhotoMessageMedia,
  StickerMessageMedia,
  VideoMessageMedia,
} from "./message-media";
import { MessageContextMenu } from "./message-actions";
import { MessageText } from "./message-text";
import { BubbleTimestampBadges } from "./message-bubble-parts";
import type { ResolvedSender } from "./use-sender-lookup";

type ClassifiedBubble = ReturnType<typeof classifyMessageBubble>;

interface MessageBubbleContentProps {
  bubble: ClassifiedBubble;
  msg: ChatMessage;
  msgKey: string;
  thread: Thread;
  senderInfo: ResolvedSender | null;
  mentionNames?: readonly string[];
  albumItems?: readonly TimelineMessageItem[];
  stickerItems?: readonly TimelineMessageItem[];
  isAlbum: boolean;
  isStickerGroup: boolean;
  isFlushMedia: boolean;
  isInlineTextTimestamp: boolean;
  isTextOrRich: boolean;
  isRecalled: boolean;
  isPreservedRecalled: boolean;
  isPinned: boolean;
  showInlineDeliveryIcon: boolean;
  deliveryLabel?: string | null;
  downloadDir: string;
  inlineVideoSupported: boolean;
  inlineVideoReason: string | null;
  canCallBack: boolean;
  inChatSearchHighlight: string;
  onReactionFor: (targetMsg: ChatMessage, reaction: string) => void;
  onNotify: (message: string) => void;
  onStartCall: (threadId: string, name: string | null, avatar: string | null) => void;
  onOpenVideo: (videoUrl: string, posterUrl: string | undefined, fileName: string) => void;
  onOpenImage: (itemMsg: ChatMessage, texKey: string, fullUrl: string) => void;
}

export function MessageBubbleContent({
  bubble,
  msg,
  msgKey,
  thread,
  mentionNames,
  albumItems,
  stickerItems,
  isAlbum,
  isStickerGroup,
  isFlushMedia,
  isInlineTextTimestamp,
  isTextOrRich,
  isRecalled,
  isPreservedRecalled,
  isPinned,
  showInlineDeliveryIcon,
  deliveryLabel,
  downloadDir,
  inlineVideoSupported,
  inlineVideoReason,
  canCallBack,
  inChatSearchHighlight,
  onReactionFor,
  onNotify,
  onStartCall,
  onOpenVideo,
  onOpenImage,
}: MessageBubbleContentProps) {
  if (bubble.kind === "recalled") {
    return <span>Tin nhắn đã được thu hồi</span>;
  }
  if (isStickerGroup && stickerItems) {
    return (
      <div className="flex flex-wrap items-center gap-1.5">
        {stickerItems.map((item) => (
          <ContextMenu key={item.msgKey}>
            <ContextMenuTrigger render={<div className="inline-flex" />}>
              <StickerMessageMedia msg={item.msg} />
            </ContextMenuTrigger>
            <MessageContextMenu
              msg={item.msg}
              msgKey={item.msgKey}
              thread={thread}
              onSelectReaction={(emoji) => onReactionFor(item.msg, emoji)}
            />
          </ContextMenu>
        ))}
      </div>
    );
  }
  if (bubble.kind === "sticker") {
    return <StickerMessageMedia msg={msg} />;
  }
  if (bubble.kind === "rich_card") {
    return <RichCardMedia card={bubble.card} flush={isFlushMedia} onNotify={onNotify} />;
  }
  if (bubble.kind === "call") {
    return (
      <CallCardMedia
        callCard={bubble.callCard}
        onCallBack={
          canCallBack
            ? () => void onStartCall(thread.id, thread.name || null, thread.avatar ?? null)
            : undefined
        }
      />
    );
  }
  if (bubble.kind === "video") {
    return (
      <VideoMessageMedia
        msg={msg}
        mentionNames={mentionNames}
        downloadDir={downloadDir}
        flush={isFlushMedia}
        inlineVideoSupported={inlineVideoSupported}
        inlineVideoReason={inlineVideoReason}
        onOpenVideo={onOpenVideo}
        onNotify={onNotify}
      />
    );
  }
  if (isAlbum && albumItems) {
    return (
      <PhotoAlbumGrid
        items={albumItems}
        onOpenViewer={(itemMsg, texKey, fullUrl) => onOpenImage(itemMsg, texKey, fullUrl)}
        wrapCell={(itemMsg, cellNode) => (
          <ContextMenu key={itemMsg.id || itemMsg.ts}>
            <ContextMenuTrigger render={cellNode as React.ReactElement} />
            <MessageContextMenu
              msg={itemMsg}
              msgKey={albumItems.find((it) => it.msg === itemMsg)?.msgKey ?? msgKey}
              thread={thread}
              onSelectReaction={(emoji) => onReactionFor(itemMsg, emoji)}
            />
          </ContextMenu>
        )}
      />
    );
  }
  if (bubble.kind === "photo") {
    return (
      <PhotoMessageMedia
        msg={msg}
        mentionNames={mentionNames}
        flush={isFlushMedia}
        onOpenViewer={(texKey, fullUrl) => onOpenImage(msg, texKey, fullUrl)}
      />
    );
  }
  if (bubble.kind === "file") {
    return <FileMessageMedia msg={msg} downloadDir={downloadDir} flush={isFlushMedia} />;
  }
  if (isInlineTextTimestamp && isTextOrRich && !isRecalled) {
    return (
      <div className="flow-root min-w-0">
        <MessageText
          msg={msg}
          mentionNames={mentionNames}
          highlightQuery={inChatSearchHighlight}
          as="span"
          className="wrap-anywhere select-text"
        />
        <ChatBubbleTimestamp
          timestamp={msg.time}
          className={cn(
            "float-right mt-1 ml-2.5 inline-flex translate-y-0.5",
            msg.is_outgoing ? "text-bubble-out-foreground/80" : "text-muted-foreground",
          )}
        >
          <BubbleTimestampBadges
            isPreservedRecalled={isPreservedRecalled}
            isPinned={isPinned}
            isStarred={Boolean(msg.is_starred)}
            showDeliveryIcon={showInlineDeliveryIcon}
            delivery={msg.delivery}
            deliveryLabel={deliveryLabel}
          />
        </ChatBubbleTimestamp>
      </div>
    );
  }
  return (
    <div className="min-w-0">
      {!(
        msg.link_url?.trim() && stripFallbackMediaPrefix(msg.text).trim() === msg.link_url.trim()
      ) ? (
        <MessageText
          msg={msg}
          mentionNames={mentionNames}
          highlightQuery={inChatSearchHighlight}
          className="wrap-anywhere select-text"
        />
      ) : null}
      <LinkPreviewCard msg={msg} />
    </div>
  );
}
