import { Star, Undo2 } from "lucide-react";
import { RichCardMedia } from "./rich-card";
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
import { useChatStore, useSettingsStore, useUIStore } from "@/stores";
import {
  classifyMessageBubble,
  isPreservedRecalledMessage,
  resolveDeliveryLabel,
} from "@/shared/domain/messages";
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
import { PollActivityPill, PollCard } from "./poll-card";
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
  isPollActivityOnly?: boolean;
  pollCollapsedCount?: number;
  pollCollapsedMultipleActors?: boolean;
  pollRevisionCount?: number;
  onJumpToPrimaryPoll?: () => void;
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
  isPollActivityOnly = false,
  pollCollapsedCount = 1,
  pollCollapsedMultipleActors = false,
  pollRevisionCount = 1,
  onJumpToPrimaryPoll,
}: MessageBubbleProps) {
  const downloadDir = useSettingsStore((s) => s.settings?.download_dir ?? "");
  const preserveRecalledMessages = useSettingsStore(
    (s) => s.settings?.preserve_recalled_messages ?? false,
  );
  const reactToMessage = useChatStore((s) => s.reactToMessage);
  const inlineVideoSupported = useUIStore((s) => s.inlineVideoSupported);
  const inlineVideoReason = useUIStore((s) => s.inlineVideoReason);
  const showToast = useUIStore((s) => s.showToast);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const setVideoViewerState = useUIStore((s) => s.setVideoViewerState);
  const setStatusMessage = useUIStore((s) => s.setStatusMessage);

  const handleReaction = (reaction: string) => {
    reactToMessage(thread.id, msg.id, msg.ts, reaction, false);
    setStatusMessage("Đã thả cảm xúc");
    void reactMessage(thread.id, thread.is_group, msg, reaction);
  };

  const bubble = classifyMessageBubble(msg, { preserveRecalledMessages });
  const isPreservedRecalled = isPreservedRecalledMessage(msg, preserveRecalledMessages);
  if (bubble.kind === "poll" && isPollActivityOnly) {
    return (
      <div ref={setRef}>
        <PollActivityPill
          msg={msg}
          pollId={bubble.pollId}
          senderName={senderInfo?.name ?? msg.sender}
          collapsedCount={pollCollapsedCount}
          multipleActors={pollCollapsedMultipleActors}
          onJumpToPrimary={onJumpToPrimaryPoll}
        />
      </div>
    );
  }
  if (bubble.kind === "poll") {
    const centeredPoll = (
      <div ref={setRef} className="my-1.5 flex w-full flex-col items-center px-3">
        <div
          className={cn(
            "w-full max-w-sm rounded-xl border border-border bg-card px-4 py-3 text-card-foreground shadow-xs",
            highlighted && "ring-2 ring-primary/60",
          )}
        >
          {isPreservedRecalled ? (
            <div className="mb-1.5 inline-flex items-center gap-1 rounded-sm border border-border bg-muted/60 px-1.5 py-0.5 text-[11px] font-medium text-muted-foreground select-none">
              <Undo2 className="h-3 w-3" aria-hidden="true" />
              <span>Đã thu hồi</span>
            </div>
          ) : null}
          <PollCard
            key={bubble.pollId ?? "none"}
            msg={msg}
            thread={thread}
            pollId={bubble.pollId}
            senderName={senderInfo?.name ?? msg.sender}
            pollRevisionCount={pollRevisionCount}
          />
        </div>
        <MessageReactionsChip reactions={msg.reactions} isOutgoing={false} />
      </div>
    );
    return (
      <ContextMenu>
        <ContextMenuTrigger render={centeredPoll} />
        <MessageContextMenu msg={msg} thread={thread} onSelectReaction={handleReaction} />
      </ContextMenu>
    );
  }
  const isRecalled = bubble.kind === "recalled";
  const isBareSticker = bubble.kind === "sticker";
  const isTextOrRich = !isBareSticker;
  const isFlushRichCard = bubble.kind === "rich_card" && !msg.reply_to_text;
  const isFlushMedia =
    (bubble.kind === "photo" ||
      bubble.kind === "video" ||
      bubble.kind === "file" ||
      bubble.kind === "rich_card") &&
    !msg.reply_to_text;
  const deliveryBadge = resolveDeliveryLabel(msg);
  const bubbleVariant = msg.is_outgoing ? "sent" : "received";

  const bubbleContent = (
    <ChatBubble
      ref={setRef}
      variant={bubbleVariant}
      className={cn(highlighted && "rounded-lg bg-primary/10 p-1 ring-2 ring-primary/60")}
    >
      {!msg.is_outgoing && senderInfo ? (
        !isGroupedWithPrev ? (
          <ChatBubbleAvatar
            id={senderInfo.id}
            name={senderInfo.name}
            avatarUrl={senderInfo.avatar}
            size={32}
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
            isFlushRichCard && "border-border bg-card text-card-foreground",
            isRecalled && "italic opacity-70",
            isPreservedRecalled && "border border-dashed border-border/80 opacity-90",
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

          {!isRecalled && msg.reply_to_text ? (
            <Button
              type="button"
              variant="ghost"
              onClick={() => jumpToQuoted(msg)}
              className="mb-2 flex h-auto w-full items-stretch justify-start gap-2 rounded-md border border-border bg-background px-2.5 py-1.5 text-left text-xs font-normal whitespace-normal hover:bg-background/80 dark:hover:bg-background/75"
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

          {bubble.kind === "recalled" ? (
            <span>Tin nhắn đã được thu hồi</span>
          ) : bubble.kind === "sticker" ? (
            <StickerMessageMedia msg={msg} />
          ) : bubble.kind === "rich_card" ? (
            <RichCardMedia
              card={bubble.card}
              flush={isFlushMedia}
              onNotify={(message: string) => showToast(message)}
            />
          ) : bubble.kind === "call" ? (
            <CallCardMedia callCard={bubble.callCard} />
          ) : bubble.kind === "video" ? (
            <VideoMessageMedia
              msg={msg}
              mentionNames={mentionNames}
              downloadDir={downloadDir}
              flush={isFlushMedia}
              inlineVideoSupported={inlineVideoSupported}
              inlineVideoReason={inlineVideoReason}
              onOpenVideo={(videoUrl, posterUrl, fileName) =>
                setVideoViewerState({
                  videoUrl,
                  posterUrl,
                  fileName,
                  title: msg.link_title ?? "",
                  sender: senderInfo?.name ?? msg.sender,
                  time: msg.time,
                })
              }
              onNotify={(message) => showToast(message)}
            />
          ) : bubble.kind === "photo" ? (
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
          ) : bubble.kind === "file" ? (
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
                msg.is_outgoing && !isFlushRichCard
                  ? "justify-end text-bubble-out-foreground/80"
                  : msg.is_outgoing
                    ? "justify-end text-muted-foreground"
                    : "text-muted-foreground",
              )}
            >
              {isPreservedRecalled ? (
                <span className="inline-flex items-center gap-1 rounded-sm bg-muted/70 px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
                  <Undo2 className="h-2.5 w-2.5" aria-hidden="true" />
                  Đã thu hồi
                </span>
              ) : null}
              {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
              {deliveryBadge ? (
                <span className={deliveryBadge.emphasized ? "opacity-80" : "opacity-60"}>
                  {deliveryBadge.label}
                </span>
              ) : null}
            </ChatBubbleTimestamp>
          ) : null}
        </ChatBubbleMessage>

        {isBareSticker || isRecalled ? (
          <div className="flex items-center gap-1 px-1 pt-0.5 text-xs text-muted-foreground select-none">
            <span>{msg.time}</span>
            {isPreservedRecalled ? (
              <span className="inline-flex items-center gap-1 rounded-sm bg-muted/70 px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
                <Undo2 className="h-2.5 w-2.5" aria-hidden="true" />
                Đã thu hồi
              </span>
            ) : null}
            {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
          </div>
        ) : null}

        {!isRecalled ? (
          <MessageReactionsChip reactions={msg.reactions} isOutgoing={msg.is_outgoing} />
        ) : null}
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
