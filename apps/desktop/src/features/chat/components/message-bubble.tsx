import { Check, Star, Undo2 } from "lucide-react";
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
import { useCallStore, useChatStore, useSettingsStore, useUIStore } from "@/stores";
import { isCloudThread } from "@/shared/domain/threads";
import {
  classifyMessageBubble,
  isPreservedRecalledMessage,
  resolveDeliveryLabel,
  resolvePhotoMediaUrls,
  shouldHideMediaCaption,
  stripFallbackMediaPrefix,
} from "@/shared/domain/messages";
import {
  CallCardMedia,
  FileMessageMedia,
  LinkPreviewCard,
  PhotoAlbumGrid,
  PhotoMessageMedia,
  StickerMessageMedia,
  VideoMessageMedia,
} from "./message-media";
import type { TimelineMessageItem } from "@/features/chat/utils/photo-albums";
import { ContextMenu, ContextMenuTrigger } from "@/shared/ui/context-menu";
import { MessageReactionsChip } from "./message-reactions";
import { MessageContextMenu } from "./message-actions";
import { MessageText } from "./message-text";
import { PollActivityPill, PollCard } from "./poll-card";
import type { ResolvedSender } from "./use-sender-lookup";

interface MessageBubbleProps {
  msg: ChatMessage;
  msgKey: string;
  thread: Thread;
  albumItems?: readonly TimelineMessageItem[];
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
  msgKey,
  thread,
  albumItems,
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
    (s) => s.settings?.preserve_recalled_messages ?? true,
  );
  const reactToMessage = useChatStore((s) => s.reactToMessage);
  const selectionMode = useChatStore((s) => s.selectionMode);
  const isSelected = useChatStore((s) => s.selectedMsgKeys.includes(msgKey));
  const toggleMsgSelection = useChatStore((s) => s.toggleMsgSelection);
  const inlineVideoSupported = useUIStore((s) => s.inlineVideoSupported);
  const inlineVideoReason = useUIStore((s) => s.inlineVideoReason);
  const showToast = useUIStore((s) => s.showToast);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const setVideoViewerState = useUIStore((s) => s.setVideoViewerState);
  const setStatusMessage = useUIStore((s) => s.setStatusMessage);
  const startCall = useCallStore((s) => s.startCall);
  const canCallBack = !thread.is_group && !isCloudThread(thread);

  const isAlbum = Boolean(albumItems && albumItems.length >= 2);
  const lastAlbumMsg = isAlbum ? (albumItems?.[albumItems.length - 1]?.msg ?? msg) : msg;
  const displayTime = lastAlbumMsg.time;
  const mergedAlbumReactions = isAlbum
    ? (albumItems ?? []).flatMap((item) => item.msg.reactions ?? [])
    : (msg.reactions ?? []);

  const handleReactionFor = (targetMsg: ChatMessage, reaction: string) => {
    reactToMessage(thread.id, targetMsg.id, targetMsg.ts, reaction, false);
    setStatusMessage("Đã thả cảm xúc");
    void reactMessage(thread.id, thread.is_group, targetMsg, reaction);
  };
  const handleReaction = (reaction: string) => {
    handleReactionFor(msg, reaction);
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
    const renderedPoll = (
      <ContextMenu>
        <ContextMenuTrigger render={centeredPoll} />
        <MessageContextMenu
          msg={msg}
          msgKey={msgKey}
          thread={thread}
          onSelectReaction={handleReaction}
        />
      </ContextMenu>
    );
    if (!selectionMode) return renderedPoll;
    return (
      <div
        role="checkbox"
        aria-checked={isSelected}
        aria-label={isSelected ? "Bỏ chọn bình chọn" : "Chọn bình chọn"}
        tabIndex={0}
        onClick={() => toggleMsgSelection(msgKey)}
        onKeyDown={(e) => {
          if (e.key === " " || e.key === "Enter") {
            e.preventDefault();
            toggleMsgSelection(msgKey);
          }
        }}
        className={cn(
          "flex w-full cursor-pointer items-start gap-2.5 rounded-lg px-1.5 py-1 transition-colors",
          isSelected ? "bg-primary/10" : "hover:bg-accent/40",
        )}
      >
        <span
          aria-hidden="true"
          className={cn(
            "mt-3 flex h-5 w-5 shrink-0 items-center justify-center rounded-full border transition-colors",
            isSelected
              ? "border-primary bg-primary text-primary-foreground"
              : "border-muted-foreground/40 bg-background",
          )}
        >
          {isSelected ? <Check className="h-3 w-3" /> : null}
        </span>
        <div className="pointer-events-none flex min-w-0 flex-1 flex-col">{renderedPoll}</div>
      </div>
    );
  }
  const isRecalled = bubble.kind === "recalled";
  const isBareSticker = bubble.kind === "sticker";
  const isGifPhoto = bubble.kind === "photo" && !isAlbum && resolvePhotoMediaUrls(msg).isGif;
  const isBareGif = isGifPhoto && shouldHideMediaCaption(msg) && !msg.reply_to_text;
  const isBareMedia = isBareSticker || isBareGif;
  const isTextOrRich = !isBareMedia;
  const isFlushRichCard = bubble.kind === "rich_card" && !msg.reply_to_text;
  const isFlushMedia =
    (bubble.kind === "photo" ||
      bubble.kind === "video" ||
      bubble.kind === "file" ||
      bubble.kind === "rich_card") &&
    !msg.reply_to_text;
  const isExternalGroupSenderLabel =
    !msg.is_outgoing &&
    thread.is_group &&
    !isGroupedWithPrev &&
    Boolean(senderInfo) &&
    !isRecalled &&
    (isFlushMedia || isBareMedia);
  const handleOpenSenderProfile = () => {
    if (!senderInfo?.id) return;
    useUIStore.getState().setProfileModalUser({
      userId: senderInfo.id,
      name: senderInfo.name,
      avatar: senderInfo.avatar ?? undefined,
    });
  };
  const isFloatingMediaTimestamp =
    isAlbum ||
    ((bubble.kind === "photo" || bubble.kind === "video") &&
      shouldHideMediaCaption(msg) &&
      !isGifPhoto);
  const isInlineTextTimestamp = bubble.kind === "text" && !msg.link_url?.trim();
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
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={`Xem thông tin ${senderInfo.name}`}
            onClick={handleOpenSenderProfile}
            className="mt-0.5 h-8 w-8 shrink-0 cursor-pointer rounded-full p-0 hover:bg-transparent hover:opacity-85"
          >
            <ChatBubbleAvatar
              id={senderInfo.id}
              name={senderInfo.name}
              avatarUrl={senderInfo.avatar}
              size={32}
              className="mt-0"
            />
          </Button>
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
        {isExternalGroupSenderLabel && senderInfo ? (
          <div className="mb-1 px-0.5 text-xs font-medium text-muted-foreground select-none">
            {senderInfo.name}
          </div>
        ) : null}
        <ChatBubbleMessage
          variant={bubbleVariant}
          className={cn(
            isBareMedia && "border-none bg-transparent p-0 shadow-none",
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
          !isRecalled &&
          !isExternalGroupSenderLabel ? (
            <div className="mb-1 text-xs font-semibold text-foreground select-none">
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
            <CallCardMedia
              callCard={bubble.callCard}
              onCallBack={
                canCallBack
                  ? () => void startCall(thread.id, thread.name || null, thread.avatar ?? null)
                  : undefined
              }
            />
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
          ) : isAlbum && albumItems ? (
            <PhotoAlbumGrid
              items={albumItems}
              onOpenViewer={(itemMsg, texKey, fullUrl) =>
                setImageViewerState({
                  texKey,
                  fullUrl,
                  title: itemMsg.link_title ?? "Hình ảnh",
                  sender: senderInfo?.name ?? itemMsg.sender,
                  time: itemMsg.time,
                })
              }
              wrapCell={(itemMsg, cellNode) => (
                <ContextMenu key={itemMsg.id || itemMsg.ts}>
                  <ContextMenuTrigger render={cellNode as React.ReactElement} />
                  <MessageContextMenu
                    msg={itemMsg}
                    thread={thread}
                    onSelectReaction={(emoji) => handleReactionFor(itemMsg, emoji)}
                  />
                </ContextMenu>
              )}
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
          ) : isInlineTextTimestamp && isTextOrRich && !isRecalled ? (
            <div className="flow-root min-w-0">
              <MessageText
                msg={msg}
                mentionNames={mentionNames}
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
            </div>
          ) : (
            <div className="min-w-0">
              {!(
                msg.link_url?.trim() &&
                stripFallbackMediaPrefix(msg.text).trim() === msg.link_url.trim()
              ) ? (
                <MessageText
                  msg={msg}
                  mentionNames={mentionNames}
                  className="wrap-anywhere select-text"
                />
              ) : null}
              <LinkPreviewCard msg={msg} />
            </div>
          )}

          {isTextOrRich && !isRecalled && !isInlineTextTimestamp ? (
            <ChatBubbleTimestamp
              data-theme={isFloatingMediaTimestamp ? "dark" : undefined}
              timestamp={displayTime}
              className={cn(
                isFloatingMediaTimestamp
                  ? "pointer-events-none absolute right-2 bottom-2 z-10 mt-0 rounded-full bg-canvas/75 px-2 py-0.5 text-[11px] text-foreground backdrop-blur-xs"
                  : cn(
                      isFlushMedia && "px-3 pb-2",
                      msg.is_outgoing && !isFlushRichCard
                        ? "justify-end text-bubble-out-foreground/80"
                        : msg.is_outgoing
                          ? "justify-end text-muted-foreground"
                          : "text-muted-foreground",
                    ),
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

        {isBareMedia || isRecalled ? (
          <div className="flex items-center gap-1 px-1 pt-0.5 text-xs text-muted-foreground select-none">
            <span>{msg.time}</span>
            {isPreservedRecalled ? (
              <span className="inline-flex items-center gap-1 rounded-sm bg-muted/70 px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
                <Undo2 className="h-2.5 w-2.5" aria-hidden="true" />
                Đã thu hồi
              </span>
            ) : null}
            {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
            {isBareGif && deliveryBadge ? (
              <span className={deliveryBadge.emphasized ? "opacity-80" : "opacity-60"}>
                {deliveryBadge.label}
              </span>
            ) : null}
          </div>
        ) : null}

        {!isRecalled ? (
          <MessageReactionsChip reactions={mergedAlbumReactions} isOutgoing={msg.is_outgoing} />
        ) : null}
      </div>
    </ChatBubble>
  );

  const renderedBubble =
    isRecalled || isAlbum ? (
      bubbleContent
    ) : (
    <ContextMenu>
      <ContextMenuTrigger render={bubbleContent} />
      <MessageContextMenu
        msg={msg}
        msgKey={msgKey}
        thread={thread}
        onSelectReaction={handleReaction}
      />
    </ContextMenu>
  );

  if (!selectionMode) {
    return renderedBubble;
  }

  return (
    <div
      role="checkbox"
      aria-checked={isSelected}
      aria-label={isSelected ? "Bỏ chọn tin nhắn" : "Chọn tin nhắn"}
      tabIndex={0}
      onClick={() => toggleMsgSelection(msgKey)}
      onKeyDown={(e) => {
        if (e.key === " " || e.key === "Enter") {
          e.preventDefault();
          toggleMsgSelection(msgKey);
        }
      }}
      className={cn(
        "flex w-full cursor-pointer items-start gap-2.5 rounded-lg px-1.5 py-1 transition-colors",
        isSelected ? "bg-primary/10" : "hover:bg-accent/40",
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          "mt-1.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full border transition-colors",
          isSelected
            ? "border-primary bg-primary text-primary-foreground"
            : "border-muted-foreground/40 bg-background",
        )}
      >
        {isSelected ? <Check className="h-3 w-3" /> : null}
      </span>
      <div className="pointer-events-none flex min-w-0 flex-1 flex-col">{renderedBubble}</div>
    </div>
  );
}
