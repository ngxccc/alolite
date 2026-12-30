import { useMemo } from "react";
import { isSelectableMessage } from "@/features/chat/utils/multi-select";
import { isMessagePinnedInThread } from "@/shared/domain/board";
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
} from "@/shared/domain/messages";
import type { TimelineMessageItem } from "@/features/chat/utils/photo-albums";
import { ContextMenu, ContextMenuTrigger } from "@/shared/ui/context-menu";
import { MessageReactionsChip } from "./message-reactions";
import { MessageContextMenu } from "./message-actions";
import { PollActivityPill } from "@/shared/components/poll-card";
import { isReminderECard } from "./reminder-chat-card";
import type { ResolvedSender } from "./use-sender-lookup";
import { MessageBubbleContent } from "./message-bubble-content";
import {
  BubbleTimestampBadges,
  CenteredPollBubble,
  CenteredReminderBubble,
  InfoChatPill,
  SeenStatusAvatars,
  SelectableBubbleRow,
} from "./message-bubble-parts";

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
    return (
      <InfoChatPill
        card={bubble.card}
        highlighted={highlighted}
        antiPeekingActive={antiPeekingActive}
        setRef={setRef}
      />
    );
  }
  if (
    bubble.kind === "rich_card" &&
    bubble.card.kind === "e_card" &&
    isReminderECard(bubble.card)
  ) {
    return (
      <CenteredReminderBubble
        card={bubble.card}
        msg={msg}
        msgKey={msgKey}
        thread={thread}
        highlighted={highlighted}
        antiPeekingActive={antiPeekingActive}
        selectionMode={selectionMode}
        selectionChecked={selectionChecked}
        onToggleSelection={handleToggleSelection}
        onSelectReaction={handleReaction}
        onOpenSeenStatus={onOpenSeenStatus}
        setRef={setRef}
      />
    );
  }
  if (bubble.kind === "poll") {
    return (
      <CenteredPollBubble
        pollId={bubble.pollId}
        senderName={senderInfo?.name ?? msg.sender}
        pollRevisionCount={pollRevisionCount}
        isPreservedRecalled={isPreservedRecalled}
        msg={msg}
        msgKey={msgKey}
        thread={thread}
        highlighted={highlighted}
        antiPeekingActive={antiPeekingActive}
        selectionMode={selectionMode}
        selectionChecked={selectionChecked}
        onToggleSelection={handleToggleSelection}
        onSelectReaction={handleReaction}
        onOpenSeenStatus={onOpenSeenStatus}
        setRef={setRef}
      />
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

          <MessageBubbleContent
            bubble={bubble}
            msg={msg}
            msgKey={msgKey}
            thread={thread}
            senderInfo={senderInfo}
            mentionNames={mentionNames}
            albumItems={albumItems}
            stickerItems={stickerItems}
            isAlbum={isAlbum}
            isStickerGroup={isStickerGroup}
            isFlushMedia={isFlushMedia}
            isInlineTextTimestamp={isInlineTextTimestamp}
            isTextOrRich={isTextOrRich}
            isRecalled={isRecalled}
            isPreservedRecalled={isPreservedRecalled}
            isPinned={isPinned}
            showInlineDeliveryIcon={showInlineDeliveryIcon}
            deliveryLabel={deliveryBadge?.label}
            downloadDir={downloadDir}
            inlineVideoSupported={inlineVideoSupported}
            inlineVideoReason={inlineVideoReason}
            canCallBack={canCallBack}
            inChatSearchHighlight={inChatSearchHighlight}
            onReactionFor={handleReactionFor}
            onNotify={(message) => showToast(message)}
            onStartCall={(threadId, name, avatar) => void startCall(threadId, name, avatar)}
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
            onOpenImage={(itemMsg, texKey, fullUrl) =>
              setImageViewerState({
                texKey,
                fullUrl,
                title: itemMsg.link_title ?? "Hình ảnh",
                sender: senderInfo?.name ?? itemMsg.sender,
                time: itemMsg.time,
              })
            }
          />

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
              <BubbleTimestampBadges
                isPreservedRecalled={isPreservedRecalled}
                isPinned={isPinned}
                isStarred={Boolean(msg.is_starred)}
                showDeliveryIcon={showInlineDeliveryIcon}
                delivery={msg.delivery}
                deliveryLabel={deliveryBadge?.label}
              />
            </ChatBubbleTimestamp>
          ) : null}
        </ChatBubbleMessage>

        {isBareMedia || isRecalled ? (
          <div className="flex items-center gap-1 px-1 pt-0.5 text-xs text-muted-foreground select-none">
            <span>{msg.time}</span>
            <BubbleTimestampBadges
              isPreservedRecalled={isPreservedRecalled}
              isPinned={isPinned}
              isStarred={Boolean(msg.is_starred)}
              showDeliveryIcon={isBareGif && showInlineDeliveryIcon}
              delivery={msg.delivery}
              deliveryLabel={deliveryBadge?.label}
            />
          </div>
        ) : null}

        {!isRecalled ? (
          <MessageReactionsChip reactions={mergedAlbumReactions} isOutgoing={msg.is_outgoing} />
        ) : null}

        {showSeenAvatarBelow ? (
          <SeenStatusAvatars
            thread={thread}
            groupSeenViewers={groupSeenViewers}
            onOpenSeenStatus={onOpenSeenStatus}
          />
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
