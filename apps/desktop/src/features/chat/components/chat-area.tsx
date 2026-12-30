import { buildPollTimelineProjection, extractPollIdFromMessage } from "@/shared/domain/polls";
import { shouldRefreshPeerPresence } from "@/shared/domain/presence";
import {
  isOaMessage,
  isRecalledMessage,
  resolveDeliveryLabel,
  resolveMessageDomKey,
} from "@/shared/domain/messages";
import { ArrowUp } from "lucide-react";
import { compareNumericIds, isCloudThread } from "@/shared/domain/threads";
import { canPinThreadMessages, resolvePinnedBoardKind } from "@/shared/domain/board";
import { getIpcClient } from "@/shared/api/ipc";
import type { GroupBoardTab } from "@/stores/types";
import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { cn } from "cn";
import { dayKey, matchesVnQuery } from "@/shared/utils/text";
import { Button } from "@/shared/ui/button";
import { ChatMessageList } from "@/shared/ui/chat";
import { ReactionBadge } from "./message-reactions";
import {
  useAuthStore,
  useChatStore,
  useContactsStore,
  useSettingsStore,
  useUIStore,
  unpinMessage,
} from "@/stores";
const Composer = lazy(() => import("./composer").then((m) => ({ default: m.Composer })));
import { ChatHeader } from "./chat-header";
import { PinnedBar } from "./pinned-bar";
import { DateDivider } from "./date-divider";
import { ChatHistoryBanners } from "./chat-history-banners";
import { collectThreadMentionNames } from "@/features/chat/utils/mentions";
import { buildChatTimelineEntries } from "@/features/chat/utils/photo-albums";
import {
  estimateTimelineEntrySize,
  findTimelineEntryIndex,
  getTimelineEntryKey,
} from "@/features/chat/utils/timeline-virtualization";
import {
  isSelectableMessage,
  orderSelectedMessages,
  summarizeSelection,
} from "@/features/chat/utils/multi-select";
import { MultiSelectBar } from "./multi-select-bar";
import { formatTypingLabel } from "@/features/chat/utils/typing-indicator";
import type { TypingEntry } from "@/shared/domain/typing";
import { TypingDots } from "@/shared/ui/chat/chat-bubble";
import { MessageBubble } from "./message-bubble";
import { SeenStatusDialog } from "./seen-status-dialog";
import { useChatScroll } from "./use-chat-scroll";
import { useReactionJump } from "./use-reaction-jump";
import { useSenderLookup } from "./use-sender-lookup";
import { ChatWallpaperLayer } from "./chat-wallpaper-layer";

const EMPTY_MENTION_NAMES: readonly string[] = [];
const EMPTY_TYPING_ENTRIES: readonly TypingEntry[] = [];

export function ChatArea() {
  const thread: Thread | undefined = useChatStore((s) =>
    s.selectedThreadId ? s.threadsById[s.selectedThreadId] : undefined,
  );
  const filterStarredOnly = useChatStore((s) => s.filterStarredOnly);
  const toggleFilterStarredOnly = useChatStore((s) => s.toggleFilterStarredOnly);
  const renderLimitByThread = useChatStore((s) => s.renderLimitByThread);
  const historyReachedStart = useChatStore((s) => s.historyReachedStart);
  const localHistoryPageByThread = useChatStore((s) => s.localHistoryPageByThread);
  const quoteHighlightId = useChatStore((s) => s.quoteHighlightId);
  const toggleInfoDrawer = useChatStore((s) => s.toggleInfoDrawer);
  const selectionMode = useChatStore((s) => s.selectionMode);
  const selectedMsgKeys = useChatStore((s) => s.selectedMsgKeys);
  const clearSelectionMode = useChatStore((s) => s.clearSelectionMode);
  const typingEntries = useChatStore(
    (s) => s.typingByThread[thread?.id ?? ""] ?? EMPTY_TYPING_ENTRIES,
  );
  const seenEntry = useChatStore((s) => s.seenByThread[thread?.id ?? ""]);
  const memberDeliveryMap = useChatStore((s) => s.memberDeliveryByThread[thread?.id ?? ""]);
  const [seenStatusMsg, setSeenStatusMsg] = useState<ChatMessage | null>(null);
  const inChatSearchOpen = useUIStore((s) => s.inChatSearchOpen);
  const inChatSearchQuery = useUIStore((s) => s.inChatSearchQuery);
  const setInChatSearchQuery = useUIStore((s) => s.setInChatSearchQuery);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const friendStatusByUid = useContactsStore((s) => s.friendStatusByUid);
  const threadGeneration = useChatStore((s) => s.threadGeneration);
  const hydratedGenByThreadRef = useRef<Map<string, number>>(new Map());
  const lastPresenceCheckAtRef = useRef<Map<string, number>>(new Map());

  const pinnedMessages = useMemo(
    () =>
      thread?.pinned_messages.length
        ? thread.pinned_messages
        : (thread?.messages.filter((m) => m.is_pinned) ?? []),
    [thread],
  );

  const { resolveSender, resolveReplySenderName } = useSenderLookup();
  const currentUserName = useAuthStore((s) => s.displayName);
  const currentUserUin = useAuthStore((s) => s.uin);
  const showTypingIndicator = useSettingsStore((s) => s.settings?.show_typing_indicator ?? true);
  const preserveRecalledMessages = useSettingsStore(
    (s) => s.settings?.preserve_recalled_messages ?? true,
  );
  const mentionNames = useMemo(
    () => (thread ? collectThreadMentionNames(thread, currentUserName) : EMPTY_MENTION_NAMES),
    [thread, currentUserName],
  );

  const renderLimit = thread ? (renderLimitByThread[thread.id] ?? 150) : 150;
  const visibleMessages = useMemo(() => {
    let list = thread?.messages ?? [];
    if (filterStarredOnly) {
      list = list.filter((m) => Boolean(m.is_starred));
    }
    if (inChatSearchOpen && inChatSearchQuery.trim()) {
      list = list.filter(
        (m) =>
          (!isRecalledMessage(m) || preserveRecalledMessages) &&
          !isOaMessage(m) &&
          matchesVnQuery(m.text, inChatSearchQuery),
      );
    }
    if (list.length > renderLimit) {
      list = list.slice(-renderLimit);
    }
    return list;
  }, [
    thread?.messages,
    filterStarredOnly,
    inChatSearchOpen,
    inChatSearchQuery,
    preserveRecalledMessages,
    renderLimit,
  ]);

  useEffect(() => {
    if (!thread) return;
    if (hydratedGenByThreadRef.current.get(thread.id) !== threadGeneration) {
      hydratedGenByThreadRef.current.set(thread.id, threadGeneration);
      void (getIpcClient().isTauriRuntime()
        ? getIpcClient().loadGroupHistory(thread.id, thread.is_group, thread.messages.length, false)
        : Promise.resolve());
    }
    if (!thread.is_group && !isCloudThread(thread)) {
      const nowMs = Date.now();
      const lastCheckedAt = lastPresenceCheckAtRef.current.get(thread.id);
      if (!friendStatusByUid[thread.id] || shouldRefreshPeerPresence(lastCheckedAt, nowMs)) {
        lastPresenceCheckAtRef.current.set(thread.id, nowMs);
        void (getIpcClient().isTauriRuntime()
          ? getIpcClient().checkFriendStatus(thread.id)
          : Promise.resolve());
      }
    }
  }, [thread, threadGeneration, friendStatusByUid]);

  const syncTargetInViewportRef = useRef<(() => void) | null>(null);
  const scrollToVirtualKeyRef = useRef<
    ((targetKey: string, fallbackIds: readonly string[]) => boolean) | null
  >(null);

  const {
    scrollRef,
    contentRef,
    msgRefs,
    isAtBottom,
    newMessagesBelowCount,
    handleScroll,
    scrollToBottom,
    jumpToMessageKey,
    jumpToQuoted,
    jumpToMessageById,
    isMessageVisibleInViewport,
  } = useChatScroll({
    thread,
    visibleMessages,
    quoteHighlightId,
    onViewportLayoutChange: () => syncTargetInViewportRef.current?.(),
    scrollToKey: (targetKey, fallbackIds) =>
      scrollToVirtualKeyRef.current?.(targetKey, fallbackIds) ?? false,
  });

  const { reactionJumpTarget, showReactionJump, dismissReactionJump, syncTargetInViewport } =
    useReactionJump({
      thread,
      visibleMessages,
      newMessagesBelowCount,
      isMessageVisibleInViewport,
    });
  syncTargetInViewportRef.current = syncTargetInViewport;

  const handleChatScroll = useCallback(() => {
    handleScroll();
    syncTargetInViewport();
  }, [handleScroll, syncTargetInViewport]);

  useEffect(() => {
    if (!selectionMode) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const chatState = useChatStore.getState();
      if (chatState.forwardBatch.length > 0 || chatState.forwardMsg !== null) return;
      if (useUIStore.getState().inChatSearchOpen) return;
      if (document.querySelector('[role="dialog"], [data-slot="dialog-content"]')) return;
      clearSelectionMode();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selectionMode, clearSelectionMode]);

  const typingLabel = useMemo(() => {
    if (!thread || !showTypingIndicator || typingEntries.length === 0) return null;
    return formatTypingLabel(typingEntries, thread.is_group, (senderId) => {
      const member = thread.presentation.members.find((m) => m.id === senderId);
      if (member?.name) return member.name;
      return resolveReplySenderName(senderId);
    });
  }, [thread, showTypingIndicator, typingEntries, resolveReplySenderName]);

  const { primaryPollKeys, hiddenPollActivityKeys, pollActivitySummaryByKey, pollCountByPollId } =
    useMemo(() => buildPollTimelineProjection(visibleMessages, dayKey), [visibleMessages]);
  const timelineEntries = useMemo(
    () =>
      buildChatTimelineEntries(
        visibleMessages,
        hiddenPollActivityKeys,
        resolveMessageDomKey,
        dayKey,
      ),
    [visibleMessages, hiddenPollActivityKeys],
  );

  const getScrollElement = useCallback(() => scrollRef.current, [scrollRef]);
  const getTimelineItemKey = useCallback(
    (index: number) => {
      const entry = timelineEntries[index];
      return entry ? getTimelineEntryKey(entry) : index;
    },
    [timelineEntries],
  );
  const estimateTimelineRowSize = useCallback(
    (index: number) => {
      const entry = timelineEntries[index];
      return entry ? estimateTimelineEntrySize(entry) : 64;
    },
    [timelineEntries],
  );

  const rowVirtualizer = useVirtualizer({
    count: timelineEntries.length,
    getScrollElement,
    estimateSize: estimateTimelineRowSize,
    getItemKey: getTimelineItemKey,
    overscan: 8,
  });

  scrollToVirtualKeyRef.current = (targetKey, fallbackIds) => {
    const idx = findTimelineEntryIndex(timelineEntries, targetKey, fallbackIds);
    if (idx < 0) return false;
    rowVirtualizer.scrollToIndex(idx, { align: "center", behavior: "auto" });
    return true;
  };
  const lastOutgoingDeliveryKey = useMemo(() => {
    for (let i = timelineEntries.length - 1; i >= 0; i -= 1) {
      const entry = timelineEntries[i];
      if (!entry) continue;
      const item =
        entry.kind === "album" || entry.kind === "sticker_group" ? entry.items[0] : entry;
      if (!item) continue;
      if (item.msg.is_outgoing && !item.msg.is_recalled && resolveDeliveryLabel(item.msg)) {
        return item.msgKey;
      }
    }
    return null;
  }, [timelineEntries]);

  const selectableKeys = useMemo(() => {
    const keys: string[] = [];
    for (let i = 0; i < visibleMessages.length; i += 1) {
      const m = visibleMessages[i];
      if (!m) continue;
      const key = resolveMessageDomKey(m, i);
      if (hiddenPollActivityKeys.has(key)) continue;
      const msgPollId = extractPollIdFromMessage(m);
      const primaryKey = msgPollId !== null ? primaryPollKeys.get(msgPollId) : undefined;
      const isPollActivityOnly = Boolean(primaryKey && primaryKey !== key);
      if (isSelectableMessage(m, { isPollActivityOnly, preserveRecalledMessages })) {
        keys.push(key);
      }
    }
    return keys;
  }, [visibleMessages, hiddenPollActivityKeys, primaryPollKeys, preserveRecalledMessages]);

  const selectedSet = useMemo(() => new Set(selectedMsgKeys), [selectedMsgKeys]);

  const selectionSummary = useMemo(() => {
    if (!selectionMode) return null;
    const ordered = orderSelectedMessages(visibleMessages, selectedMsgKeys, resolveMessageDomKey);
    return summarizeSelection(ordered);
  }, [selectionMode, visibleMessages, selectedMsgKeys]);

  if (!thread) {
    return (
      <main className="grid flex-1 place-items-center bg-canvas p-6">
        <div className="max-w-sm text-center text-muted-foreground">
          <div className="mb-1.5 text-lg font-bold text-foreground">Chào mừng đến với AloLite</div>
          <div className="text-sm">
            Chọn một hội thoại bên trái để bắt đầu trò chuyện hoặc tra cứu số điện thoại mới.
          </div>
        </div>
      </main>
    );
  }

  const totalCount = thread.messages.length;
  const canShowMoreLocal = totalCount > renderLimit;
  const localHistoryPage = localHistoryPageByThread[thread.id];
  const reachedStart = Boolean(historyReachedStart[thread.id]);

  const handleJumpToPinned = (pm: ChatMessage) => {
    const openGroupBoardTab = (tab: GroupBoardTab) => {
      useUIStore.getState().setGroupBoardTab(tab);
      if (!useChatStore.getState().infoDrawerOpen) {
        toggleInfoDrawer();
      }
      useUIStore.getState().setInfoDrawerView("board");
    };

    const boardKind = resolvePinnedBoardKind(pm);
    if (boardKind === "note") {
      if (thread.is_group) openGroupBoardTab("notes");
      return;
    }
    if (boardKind === "reminder") {
      if (thread.is_group) openGroupBoardTab("reminders");
      return;
    }
    if (boardKind === "poll") {
      const pollTarget = pm.poll_id
        ? thread.messages.find((m) => m.poll_id === pm.poll_id)
        : undefined;
      if (pollTarget) {
        jumpToMessageById(pollTarget.id, pollTarget.client_message_id);
        return;
      }
      if (thread.is_group) {
        openGroupBoardTab("polls");
      } else {
        jumpToMessageById(pm.id, pm.client_message_id);
      }
      return;
    }
    jumpToMessageById(pm.id, pm.client_message_id);
  };

  return (
    <main className="relative flex min-w-0 flex-1 flex-col overflow-hidden bg-canvas">
      <ChatWallpaperLayer threadId={thread.id} peerAvatarUrl={thread.avatar} />
      <div className="relative z-10 flex min-h-0 min-w-0 flex-1 flex-col">
        <ChatHeader thread={thread} />

        <PinnedBar
          pinnedMessages={pinnedMessages}
          onJumpToPinned={handleJumpToPinned}
          onToggleInfoDrawer={toggleInfoDrawer}
          canManagePins={canPinThreadMessages(thread, currentUserUin)}
          onUnpin={(pm) => {
            void unpinMessage(thread.id, thread.is_group, pm).catch(() => undefined);
          }}
        />

        <ChatMessageList
          ref={scrollRef}
          contentRef={contentRef}
          onScroll={handleChatScroll}
          isAtBottom={isAtBottom}
          newMessagesCount={newMessagesBelowCount}
          onScrollToBottom={() => scrollToBottom(true)}
          floatingActions={
            showReactionJump && reactionJumpTarget ? (
              <Button
                type="button"
                size="sm"
                variant="outline"
                aria-label="Nhảy tới cảm xúc mới"
                onClick={() => {
                  jumpToMessageById(reactionJumpTarget.msgId, reactionJumpTarget.clientMsgId);
                  dismissReactionJump(reactionJumpTarget.reactionId);
                }}
                className="h-8 gap-1.5 rounded-full border-border bg-popover/95 px-3 text-xs font-medium text-foreground shadow-md backdrop-blur-xs transition-colors duration-150 hover:bg-popover"
              >
                <ArrowUp className="h-3.5 w-3.5" aria-hidden="true" />
                <ReactionBadge raw={reactionJumpTarget.reactIcon} />
                <span>Cảm xúc mới</span>
              </Button>
            ) : null
          }
        >
          <ChatHistoryBanners
            thread={thread}
            canShowMoreLocal={canShowMoreLocal}
            localHistoryPage={localHistoryPage}
            reachedStart={reachedStart}
          />

          {visibleMessages.length === 0 ? (
            <div className="my-auto flex flex-col items-center justify-center gap-2 py-12 text-center text-sm text-muted-foreground">
              <span>
                {filterStarredOnly || (inChatSearchOpen && inChatSearchQuery.trim())
                  ? "Không có tin nhắn nào khớp bộ lọc hiện tại"
                  : "Chưa có tin nhắn nào trong cuộc trò chuyện này"}
              </span>
              {filterStarredOnly || (inChatSearchOpen && inChatSearchQuery.trim()) ? (
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() => {
                    if (filterStarredOnly) toggleFilterStarredOnly();
                    setInChatSearchQuery("");
                    setInChatSearchOpen(false);
                  }}
                >
                  Xóa bộ lọc
                </Button>
              ) : null}
            </div>
          ) : null}

          {timelineEntries.length > 0 ? (
            <div
              className="relative w-full"
              style={{ height: `${rowVirtualizer.getTotalSize()}px` }}
            >
              {rowVirtualizer.getVirtualItems().map((virtualRow) => {
                const entry = timelineEntries[virtualRow.index];
                if (!entry) return null;

                if (entry.kind === "album" || entry.kind === "sticker_group") {
                  const first = entry.items[0];
                  if (!first) return null;
                  const highlighted = entry.items.some((item) => item.msgKey === quoteHighlightId);
                  const senderInfo = !first.msg.is_outgoing
                    ? resolveSender(first.msg, thread)
                    : null;
                  const hasLastOutgoingDelivery = entry.items.some(
                    (item) => item.msgKey === lastOutgoingDeliveryKey,
                  );
                  return (
                    <div
                      key={virtualRow.key}
                      data-index={virtualRow.index}
                      ref={rowVirtualizer.measureElement}
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        transform: `translateY(${virtualRow.start}px)`,
                      }}
                      className={cn(
                        "flex min-w-0 flex-col pb-0.5",
                        entry.isGroupedWithPrev ? "pt-0.5" : "pt-2",
                      )}
                    >
                      {entry.showDivider ? <DateDivider ts={first.msg.ts} /> : null}
                      <MessageBubble
                        msg={first.msg}
                        msgKey={first.msgKey}
                        albumItems={entry.kind === "album" ? entry.items : undefined}
                        stickerItems={entry.kind === "sticker_group" ? entry.items : undefined}
                        thread={thread}
                        isGroupedWithPrev={entry.isGroupedWithPrev}
                        highlighted={highlighted}
                        senderInfo={senderInfo}
                        mentionNames={mentionNames}
                        jumpToQuoted={jumpToQuoted}
                        resolveReplySenderName={resolveReplySenderName}
                        showDeliveryBadge={hasLastOutgoingDelivery}
                        seenUids={hasLastOutgoingDelivery ? seenEntry?.uids : undefined}
                        onOpenSeenStatus={() => setSeenStatusMsg(first.msg)}
                        setRef={(el) => {
                          for (const item of entry.items) {
                            msgRefs.current[item.msgKey] = el;
                          }
                        }}
                      />
                    </div>
                  );
                }

                const { msg, msgKey, showDivider, isGroupedWithPrev } = entry;
                const pollSummary = pollActivitySummaryByKey.get(msgKey);
                const highlighted = quoteHighlightId === msgKey;
                const senderInfo = !msg.is_outgoing ? resolveSender(msg, thread) : null;
                const msgPollId = extractPollIdFromMessage(msg);
                const primaryKey = msgPollId !== null ? primaryPollKeys.get(msgPollId) : undefined;
                const isPollActivityOnly = Boolean(primaryKey && primaryKey !== msgKey);

                return (
                  <div
                    key={virtualRow.key}
                    data-index={virtualRow.index}
                    ref={rowVirtualizer.measureElement}
                    style={{
                      position: "absolute",
                      top: 0,
                      left: 0,
                      width: "100%",
                      transform: `translateY(${virtualRow.start}px)`,
                    }}
                    className={cn(
                      "flex min-w-0 flex-col pb-0.5",
                      isGroupedWithPrev ? "pt-0.5" : "pt-2",
                    )}
                  >
                    {showDivider ? <DateDivider ts={msg.ts} /> : null}
                    <MessageBubble
                      msg={msg}
                      msgKey={msgKey}
                      thread={thread}
                      isGroupedWithPrev={isGroupedWithPrev}
                      highlighted={highlighted}
                      senderInfo={senderInfo}
                      mentionNames={mentionNames}
                      jumpToQuoted={jumpToQuoted}
                      resolveReplySenderName={resolveReplySenderName}
                      showDeliveryBadge={msgKey === lastOutgoingDeliveryKey}
                      seenUids={msgKey === lastOutgoingDeliveryKey ? seenEntry?.uids : undefined}
                      onOpenSeenStatus={() => setSeenStatusMsg(msg)}
                      isPollActivityOnly={isPollActivityOnly}
                      pollCollapsedCount={pollSummary?.count ?? 1}
                      pollCollapsedMultipleActors={pollSummary?.multipleActors ?? false}
                      pollRevisionCount={
                        msgPollId !== null ? (pollCountByPollId.get(msgPollId) ?? 1) : 1
                      }
                      onJumpToPrimaryPoll={
                        primaryKey ? () => jumpToMessageKey(primaryKey) : undefined
                      }
                      setRef={(el) => {
                        msgRefs.current[msgKey] = el;
                      }}
                    />
                  </div>
                );
              })}
            </div>
          ) : null}
        </ChatMessageList>

        {typingLabel ? (
          <div
            role="status"
            aria-live="polite"
            className="flex items-center gap-2 px-4 py-1 text-xs text-muted-foreground select-none"
          >
            <TypingDots />
            <span className="truncate">{typingLabel}</span>
          </div>
        ) : null}

        {selectionMode && selectionSummary ? (
          <MultiSelectBar
            thread={thread}
            selectableKeys={selectableKeys}
            selectedSet={selectedSet}
            selectionSummary={selectionSummary}
          />
        ) : (
          <Suspense
            fallback={
              <div
                className="h-22 shrink-0 border-t border-border/60 bg-background/80"
                aria-hidden="true"
              />
            }
          >
            <Composer thread={thread} />
          </Suspense>
        )}
        {seenStatusMsg ? (
          <SeenStatusDialog
            open
            onOpenChange={(open) => {
              if (!open) setSeenStatusMsg(null);
            }}
            msg={seenStatusMsg}
            thread={thread}
            seenUids={(() => {
              if (!seenStatusMsg.id) return [];
              const seen: string[] = [];
              if (memberDeliveryMap) {
                for (const [uid, mark] of Object.entries(memberDeliveryMap)) {
                  if (mark.seenMsgId) {
                    const cmp = compareNumericIds(seenStatusMsg.id, mark.seenMsgId);
                    if (cmp !== null && cmp <= 0) seen.push(uid);
                  }
                }
              } else if (!thread.is_group && seenStatusMsg.delivery === "Read") {
                seen.push(thread.id);
              }
              return seen;
            })()}
            deliveredUids={(() => {
              if (!seenStatusMsg.id) return [];
              const delivered: string[] = [];
              if (memberDeliveryMap) {
                for (const [uid, mark] of Object.entries(memberDeliveryMap)) {
                  const seenCmp = mark.seenMsgId
                    ? compareNumericIds(seenStatusMsg.id, mark.seenMsgId)
                    : null;
                  if (seenCmp !== null && seenCmp <= 0) continue;
                  if (mark.deliveredMsgId) {
                    const cmp = compareNumericIds(seenStatusMsg.id, mark.deliveredMsgId);
                    if (cmp !== null && cmp <= 0) delivered.push(uid);
                  }
                }
              } else if (!thread.is_group && seenStatusMsg.delivery === "Delivered") {
                delivered.push(thread.id);
              }
              return delivered;
            })()}
          />
        ) : null}
      </div>
    </main>
  );
}
