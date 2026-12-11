import { useMemo } from "react";
import { isSelectableMessage } from "@/features/chat/utils/multi-select";
import {
  AlarmClock,
  AlertCircle,
  Check,
  CheckCheck,
  Clock,
  Eye,
  Info,
  Minus,
  Pin,
  Star,
  StickyNote,
  Undo2,
} from "lucide-react";
import { isMessagePinnedInThread } from "@/shared/domain/board";
import { UserAvatar } from "@/shared/ui/user-avatar";
import { RichCardMedia } from "./rich-card";
import { getIpcClient } from "@/shared/api/ipc";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import {
  ChatBubble,
  ChatBubbleAvatar,
  ChatBubbleMessage,
  ChatBubbleTimestamp,
} from "@/shared/ui/chat";
import { cn } from "cn";
import {
  ANTI_PEEKING_BUBBLE_BLUR_CLASS,
  ANTI_PEEKING_ITEM_BLUR_CLASS,
  ANTI_PEEKING_THREAD_BLUR_CLASS,
} from "@/shared/domain/anti-peeking";
import { getGroupMemberRole, isCloudThread } from "@/shared/domain/threads";
import { GroupRoleKeyBadge } from "@/shared/ui/group-role-badge";
import {
  selectAntiPeekingActive,
  useCallStore,
  useChatStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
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
import { PollActivityPill, PollCard } from "@/shared/components/poll-card";
import { isReminderECard, ReminderChatCard } from "./reminder-chat-card";
import type { ResolvedSender } from "./use-sender-lookup";

interface MessageBubbleProps {
  msg: ChatMessage;
  msgKey: string;
  thread: Thread;
  albumItems?: readonly TimelineMessageItem[];
  stickerItems?: readonly TimelineMessageItem[];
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
  showDeliveryBadge?: boolean;
  seenUids?: readonly string[];
  onOpenSeenStatus?: () => void;
}

interface SelectableBubbleRowProps {
  checked: boolean | "mixed";
  ariaLabel: string;
  indicatorTopClass: string;
  onToggle: () => void;
  children: React.ReactNode;
}

function SelectableBubbleRow({
  checked,
  ariaLabel,
  indicatorTopClass,
  onToggle,
  children,
}: SelectableBubbleRowProps) {
  const isHighlighted = checked === true || checked === "mixed";
  return (
    <div
      role="checkbox"
      aria-checked={checked}
      aria-label={ariaLabel}
      tabIndex={0}
      onClick={onToggle}
      onKeyDown={(e) => {
        if (e.key === " " || e.key === "Enter") {
          e.preventDefault();
          onToggle();
        }
      }}
      className={cn(
        "flex w-full cursor-pointer items-start gap-2.5 rounded-lg px-1.5 py-1 transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-1 focus-visible:outline-none",
        isHighlighted ? "bg-primary/10" : "hover:bg-accent/40",
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          indicatorTopClass,
          "flex h-5 w-5 shrink-0 items-center justify-center rounded-full border transition-colors",
          isHighlighted
            ? "border-primary bg-primary text-primary-foreground"
            : "border-muted-foreground/40 bg-background",
        )}
      >
        {checked === true ? (
          <Check className="h-3 w-3" />
        ) : checked === "mixed" ? (
          <Minus className="h-3 w-3" />
        ) : null}
      </span>
      <div inert className="pointer-events-none flex min-w-0 flex-1 flex-col">
        {children}
      </div>
    </div>
  );
}

function DeliveryStatusIcon({
  delivery,
  label,
}: {
  delivery: ChatMessage["delivery"];
  label: string;
}) {
  const cleanLabel = label.replace(/^·\s*/, "");
  let icon: React.ReactNode;
  if (delivery === "Read" || (delivery as string) === "seen") {
    icon = <Eye className="h-3 w-3 opacity-95" aria-hidden="true" />;
  } else if (delivery === "Delivered" || (delivery as string) === "delivered") {
    icon = <CheckCheck className="h-3 w-3 opacity-70" aria-hidden="true" />;
  } else if (delivery === "ServerAccepted" || (delivery as string) === "sent") {
    icon = <Check className="h-3 w-3 opacity-65" aria-hidden="true" />;
  } else if (delivery === "Pending") {
    icon = <Clock className="h-3 w-3 opacity-60" aria-hidden="true" />;
  } else {
    icon = <AlertCircle className="h-3 w-3 text-destructive" aria-hidden="true" />;
  }
  return (
    <span className="inline-flex items-center" title={cleanLabel} aria-label={cleanLabel}>
      {icon}
    </span>
  );
}

export function MessageBubble({
  msg,
  msgKey,
  thread,
  albumItems,
  stickerItems,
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
  showDeliveryBadge = true,
  seenUids,
  onOpenSeenStatus,
}: MessageBubbleProps) {
  const downloadDir = useSettingsStore((s) => s.settings?.download_dir ?? "");
  const preserveRecalledMessages = useSettingsStore(
    (s) => s.settings?.preserve_recalled_messages ?? true,
  );
  const reactToMessage = useChatStore((s) => s.reactToMessage);
  const isAlbum = Boolean(albumItems && albumItems.length >= 2);
  const isStickerGroup = Boolean(stickerItems && stickerItems.length >= 2);
  const groupedItems = isAlbum ? albumItems : isStickerGroup ? stickerItems : undefined;
  const selectionKeys = groupedItems ? groupedItems.map((item) => item.msgKey) : [msgKey];
  const selectionMode = useChatStore((s) => s.selectionMode);
  const selectedKeyCount = useChatStore((s) => {
    if (!s.selectionMode) return 0;
    let count = 0;
    for (const key of selectionKeys) {
      if (s.selectedMsgKeys.includes(key)) count += 1;
    }
    return count;
  });
  const selectionChecked: boolean | "mixed" =
    selectedKeyCount === 0 ? false : selectedKeyCount === selectionKeys.length ? true : "mixed";
  const toggleMsgSelection = useChatStore((s) => s.toggleMsgSelection);
  const toggleMsgKeys = useChatStore((s) => s.toggleMsgKeys);
  const handleToggleSelection = () => {
    if (selectionKeys.length > 1) {
      toggleMsgKeys(selectionKeys);
    } else {
      toggleMsgSelection(msgKey);
    }
  };
  const inlineVideoSupported = useUIStore((s) => s.inlineVideoSupported);
  const inlineVideoReason = useUIStore((s) => s.inlineVideoReason);
  const showToast = useUIStore((s) => s.showToast);
  const setImageViewerState = useUIStore((s) => s.setImageViewerState);
  const setVideoViewerState = useUIStore((s) => s.setVideoViewerState);
  const setStatusMessage = useUIStore((s) => s.setStatusMessage);
  const startCall = useCallStore((s) => s.startCall);
  const canCallBack = !thread.is_group && !isCloudThread(thread);
  const antiPeekingActive = useUIStore(selectAntiPeekingActive);
  const inChatSearchHighlight = useUIStore((s) => (s.inChatSearchOpen ? s.inChatSearchQuery : ""));

  const lastAlbumMsg = groupedItems ? (groupedItems[groupedItems.length - 1]?.msg ?? msg) : msg;
  const displayTime = lastAlbumMsg.time;
  const mergedAlbumReactions = groupedItems
    ? groupedItems.flatMap((item) => item.msg.reactions ?? [])
    : (msg.reactions ?? []);

  const handleReactionFor = (targetMsg: ChatMessage, reaction: string) => {
    reactToMessage(thread.id, targetMsg.id, targetMsg.ts, reaction, false);
    setStatusMessage("Đã thả cảm xúc");
    void getIpcClient().reactMessage(thread.id, thread.is_group, targetMsg, reaction);
  };
  const handleReaction = (reaction: string) => {
    handleReactionFor(msg, reaction);
  };

  const bubble = classifyMessageBubble(msg, { preserveRecalledMessages });
  const isPreservedRecalled = isPreservedRecalledMessage(msg, preserveRecalledMessages);
  if (bubble.kind === "poll" && isPollActivityOnly) {
    return (
      <div
        ref={setRef}
        tabIndex={antiPeekingActive ? 0 : undefined}
        className={cn(antiPeekingActive && ANTI_PEEKING_BUBBLE_BLUR_CLASS)}
      >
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
  if (bubble.kind === "rich_card" && bubble.card.kind === "info_chat") {
    const infoCard = bubble.card;
    const titleText = infoCard.title || infoCard.description || "Thông báo hội thoại";
    const isBoardNotification =
      /ghi chú|nhắc hẹn/i.test(titleText) ||
      infoCard.actions.some((a) => a.action_id === "action.open.reminder");
    return (
      <div
        ref={setRef}
        tabIndex={antiPeekingActive ? 0 : undefined}
        className={cn(
          "my-1 flex w-full justify-center px-3",
          antiPeekingActive && ANTI_PEEKING_ITEM_BLUR_CLASS,
        )}
      >
        <div
          className={cn(
            "inline-flex max-w-md flex-wrap items-center justify-center gap-1.5 rounded-full border border-border/60 bg-muted/60 px-3.5 py-1 text-center text-xs text-muted-foreground",
            highlighted && "ring-2 ring-primary/60",
          )}
        >
          {/ghi chú/i.test(titleText) ? (
            <StickyNote className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
          ) : /nhắc hẹn/i.test(titleText) ? (
            <AlarmClock className="h-3.5 w-3.5 shrink-0 text-destructive" aria-hidden="true" />
          ) : (
            <Info className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          )}
          <span>{titleText}</span>
          {isBoardNotification ? (
            <Button
              type="button"
              variant="link"
              size="xs"
              onClick={() => {
                if (!useChatStore.getState().infoDrawerOpen) {
                  useChatStore.getState().toggleInfoDrawer();
                }
                useUIStore.getState().setInfoDrawerView("board");
              }}
              className="h-auto px-0 py-0 text-xs font-medium"
            >
              Xem
            </Button>
          ) : null}
        </div>
      </div>
    );
  }
  if (
    bubble.kind === "rich_card" &&
    bubble.card.kind === "e_card" &&
    isReminderECard(bubble.card)
  ) {
    const centeredReminder = (
      <div ref={setRef} className="my-1.5 flex w-full flex-col items-center px-3">
        <div
          tabIndex={antiPeekingActive ? 0 : undefined}
          className={cn(
            "w-full max-w-sm rounded-xl border border-border bg-card text-card-foreground shadow-xs",
            highlighted && "ring-2 ring-primary/60",
            antiPeekingActive && ANTI_PEEKING_BUBBLE_BLUR_CLASS,
          )}
        >
          <ReminderChatCard card={bubble.card} thread={thread} />
        </div>
        <MessageReactionsChip reactions={msg.reactions} isOutgoing={false} />
      </div>
    );
    const renderedReminder = (
      <ContextMenu>
        <ContextMenuTrigger render={centeredReminder} />
        <MessageContextMenu
          msg={msg}
          msgKey={msgKey}
          thread={thread}
          onSelectReaction={handleReaction}
          onViewSeenStatus={onOpenSeenStatus}
        />
      </ContextMenu>
    );
    if (!selectionMode) return renderedReminder;
    return (
      <SelectableBubbleRow
        checked={selectionChecked}
        ariaLabel={selectionChecked === true ? "Bỏ chọn nhắc hẹn" : "Chọn nhắc hẹn"}
        indicatorTopClass="mt-3"
        onToggle={handleToggleSelection}
      >
        {renderedReminder}
      </SelectableBubbleRow>
    );
  }
  if (bubble.kind === "poll") {
    const centeredPoll = (
      <div ref={setRef} className="my-1.5 flex w-full flex-col items-center px-3">
        <div
          tabIndex={antiPeekingActive ? 0 : undefined}
          className={cn(
            "w-full max-w-sm rounded-xl border border-border bg-card px-4 py-3 text-card-foreground shadow-xs",
            highlighted && "ring-2 ring-primary/60",
            antiPeekingActive && ANTI_PEEKING_BUBBLE_BLUR_CLASS,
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
          onViewSeenStatus={onOpenSeenStatus}
        />
      </ContextMenu>
    );
    if (!selectionMode) return renderedPoll;
    return (
      <SelectableBubbleRow
        checked={selectionChecked}
        ariaLabel={selectionChecked === true ? "Bỏ chọn bình chọn" : "Chọn bình chọn"}
        indicatorTopClass="mt-3"
        onToggle={handleToggleSelection}
      >
        {renderedPoll}
      </SelectableBubbleRow>
    );
  }
  const isRecalled = bubble.kind === "recalled";
  const isBareSticker = bubble.kind === "sticker" || isStickerGroup;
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
  const isPinned = isMessagePinnedInThread(thread, msg);
  const deliveryBadge =
    showDeliveryBadge || msg.delivery === "Failed" ? resolveDeliveryLabel(msg) : null;
  const isReadState =
    Boolean(deliveryBadge) && (msg.delivery === "Read" || (msg.delivery as string) === "seen");
  const groupSeenViewers = useMemo(() => {
    if (!isReadState || !thread.is_group || !seenUids?.length) return [];
    const membersById = new Map(thread.presentation.members.map((m) => [m.id, m]));
    return seenUids.map((uid) => {
      const m = membersById.get(uid);
      return {
        id: uid,
        name: m?.name || `Người dùng ${uid}`,
        avatar: m?.avatar ?? null,
      };
    });
  }, [isReadState, thread.is_group, thread.presentation.members, seenUids]);
  const showSeenAvatarBelow = isReadState && (!thread.is_group || groupSeenViewers.length > 0);
  const showInlineDeliveryIcon = Boolean(deliveryBadge) && !showSeenAvatarBelow;
  const bubbleVariant = msg.is_outgoing ? "sent" : "received";
  const senderRole =
    thread.is_group && senderInfo ? getGroupMemberRole(thread, senderInfo.id) : "member";
  const showAdminBadge = Boolean(
    thread.is_group &&
    senderRole !== "member" &&
    (thread.presentation.group_settings?.sign_admin_msg ?? true),
  );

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
            className="group/thread relative mt-0.5 h-8 w-8 shrink-0 cursor-pointer rounded-full p-0 hover:bg-transparent hover:opacity-85"
          >
            <ChatBubbleAvatar
              id={senderInfo.id}
              name={senderInfo.name}
              avatarUrl={senderInfo.avatar}
              size={32}
              className={cn("mt-0", antiPeekingActive && ANTI_PEEKING_THREAD_BLUR_CLASS)}
            />
            {showAdminBadge ? (
              <GroupRoleKeyBadge
                role={senderRole}
                className="pointer-events-none absolute -right-0.5 -bottom-0.5"
              />
            ) : null}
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
          <div
            tabIndex={antiPeekingActive ? 0 : undefined}
            className={cn(
              "mb-1 px-0.5 text-xs font-medium text-muted-foreground select-none",
              antiPeekingActive && ANTI_PEEKING_ITEM_BLUR_CLASS,
            )}
          >
            {senderInfo.name}
          </div>
        ) : null}
        <ChatBubbleMessage
          variant={bubbleVariant}
          tabIndex={antiPeekingActive ? 0 : undefined}
          className={cn(
            isBareMedia && "border-none bg-transparent p-0 shadow-none",
            isFlushMedia && "overflow-hidden p-0",
            isFlushRichCard && "border-border bg-card text-card-foreground",
            isRecalled && "italic opacity-70",
            isPreservedRecalled && "border border-dashed border-border/80 opacity-90",
            antiPeekingActive && ANTI_PEEKING_BUBBLE_BLUR_CLASS,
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
          ) : isStickerGroup && stickerItems ? (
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
                    onSelectReaction={(emoji) => handleReactionFor(item.msg, emoji)}
                  />
                </ContextMenu>
              ))}
            </div>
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
                    msgKey={albumItems.find((it) => it.msg === itemMsg)?.msgKey ?? msgKey}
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
                {isPreservedRecalled ? (
                  <span className="inline-flex items-center gap-1 rounded-sm bg-muted/70 px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
                    <Undo2 className="h-2.5 w-2.5" aria-hidden="true" />
                    Đã thu hồi
                  </span>
                ) : null}
                {isPinned ? (
                  <Pin className="h-3 w-3 text-primary" aria-label="Tin nhắn đã ghim" />
                ) : null}
                {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
                {showInlineDeliveryIcon && deliveryBadge ? (
                  <DeliveryStatusIcon delivery={msg.delivery} label={deliveryBadge.label} />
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
                  highlightQuery={inChatSearchHighlight}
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
              {isPinned ? (
                <Pin className="h-3 w-3 text-primary" aria-label="Tin nhắn đã ghim" />
              ) : null}
              {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
              {showInlineDeliveryIcon && deliveryBadge ? (
                <DeliveryStatusIcon delivery={msg.delivery} label={deliveryBadge.label} />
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
            {isPinned ? (
              <Pin className="h-3 w-3 text-primary" aria-label="Tin nhắn đã ghim" />
            ) : null}
            {msg.is_starred ? <Star className="h-3 w-3 text-warning" /> : null}
            {isBareGif && showInlineDeliveryIcon && deliveryBadge ? (
              <DeliveryStatusIcon delivery={msg.delivery} label={deliveryBadge.label} />
            ) : null}
          </div>
        ) : null}

        {!isRecalled ? (
          <MessageReactionsChip reactions={mergedAlbumReactions} isOutgoing={msg.is_outgoing} />
        ) : null}

        {showSeenAvatarBelow ? (
          thread.is_group ? (
            <div className="mt-1 flex justify-end pr-0.5">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={onOpenSeenStatus}
                className="h-auto gap-0.5 rounded-full px-1 py-0.5 hover:bg-muted/60"
                title={`Đã xem: ${groupSeenViewers.map((v) => v.name).join(", ")}`}
                aria-label={`Đã xem bởi ${groupSeenViewers.length} người`}
              >
                {groupSeenViewers.slice(0, 5).map((viewer) => (
                  <UserAvatar
                    key={viewer.id}
                    id={viewer.id}
                    name={viewer.name}
                    avatarUrl={viewer.avatar}
                    size={16}
                    className="ring-1 ring-background"
                  />
                ))}
                {groupSeenViewers.length > 5 ? (
                  <span className="ml-0.5 text-[10px] font-medium text-muted-foreground tabular-nums">
                    +{groupSeenViewers.length - 5}
                  </span>
                ) : null}
              </Button>
            </div>
          ) : (
            <div className="mt-1 flex justify-end pr-0.5" title="Đã xem" aria-label="Đã xem">
              <UserAvatar id={thread.id} name={thread.name} avatarUrl={thread.avatar} size={16} />
            </div>
          )
        ) : null}
      </div>
    </ChatBubble>
  );

  const renderedBubble =
    isRecalled || isAlbum || isStickerGroup ? (
      bubbleContent
    ) : (
      <ContextMenu>
        <ContextMenuTrigger render={bubbleContent} />
        <MessageContextMenu
          msg={msg}
          msgKey={msgKey}
          thread={thread}
          onSelectReaction={handleReaction}
          onViewSeenStatus={onOpenSeenStatus}
        />
      </ContextMenu>
    );

  const canSelect = isSelectableMessage(msg, { preserveRecalledMessages });
  if (!selectionMode || !canSelect) {
    return renderedBubble;
  }

  return (
    <SelectableBubbleRow
      checked={selectionChecked}
      ariaLabel={selectionChecked === true ? "Bỏ chọn tin nhắn" : "Chọn tin nhắn"}
      indicatorTopClass="mt-1.5"
      onToggle={handleToggleSelection}
    >
      {renderedBubble}
    </SelectableBubbleRow>
  );
}
