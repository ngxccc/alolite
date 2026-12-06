import { buildPollTimelineProjection, extractPollIdFromMessage } from "@/shared/domain/polls";
import { shouldRefreshPeerPresence } from "@/shared/domain/presence";
import { isOaMessage, isRecalledMessage, resolveMessageDomKey } from "@/shared/domain/messages";
import { ArrowUp, CheckSquare, Download, Forward, Trash2, X } from "lucide-react";
import { isCloudThread } from "@/shared/domain/threads";
import { useCallback, useEffect, useMemo, useRef } from "react";
import type { Thread } from "@/shared/types/ipc.generated";
import { cn } from "cn";
import { dayKey, matchesVnQuery } from "@/shared/utils/text";
import { checkFriendStatus, deleteForMe, downloadFile, loadGroupHistory } from "@/shared/commands";
import { Button } from "@/shared/ui/button";
import { ChatMessageList } from "@/shared/ui/chat";
import { ReactionBadge } from "./message-reactions";
import {
  useAuthStore,
  useChatStore,
  useContactsStore,
  useSettingsStore,
  useUIStore,
} from "@/stores";
import { Composer } from "./composer";
import { ChatHeader } from "./chat-header";
import { PinnedBar } from "./pinned-bar";
import { DateDivider } from "./date-divider";
import { ChatHistoryBanners } from "./chat-history-banners";
import { collectThreadMentionNames } from "@/features/chat/utils/mentions";
import { buildChatTimelineEntries } from "@/features/chat/utils/photo-albums";
import { orderSelectedMessages, summarizeSelection } from "@/features/chat/utils/multi-select";
import { MessageBubble } from "./message-bubble";
import { useChatScroll } from "./use-chat-scroll";
import { useReactionJump } from "./use-reaction-jump";
import { useSenderLookup } from "./use-sender-lookup";

const EMPTY_MENTION_NAMES: readonly string[] = [];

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
  const selectAllMsgKeys = useChatStore((s) => s.selectAllMsgKeys);
  const clearSelectionMode = useChatStore((s) => s.clearSelectionMode);
  const setForwardBatch = useChatStore((s) => s.setForwardBatch);
  const inChatSearchOpen = useUIStore((s) => s.inChatSearchOpen);
  const inChatSearchQuery = useUIStore((s) => s.inChatSearchQuery);
  const setInChatSearchQuery = useUIStore((s) => s.setInChatSearchQuery);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
  const showToast = useUIStore((s) => s.showToast);
  const friendStatusByUid = useContactsStore((s) => s.friendStatusByUid);
  const hydratedThreadIdsRef = useRef<Set<string>>(new Set());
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
  const preserveRecalledMessages = useSettingsStore(
    (s) => s.settings?.preserve_recalled_messages ?? true,
  );
  const downloadDir = useSettingsStore((s) => s.settings?.download_dir ?? "");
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
    if (!hydratedThreadIdsRef.current.has(thread.id)) {
      hydratedThreadIdsRef.current.add(thread.id);
      void loadGroupHistory(thread.id, thread.is_group, thread.messages.length, false);
    }
    if (!thread.is_group && !isCloudThread(thread)) {
      const nowMs = Date.now();
      const lastCheckedAt = lastPresenceCheckAtRef.current.get(thread.id);
      if (!friendStatusByUid[thread.id] || shouldRefreshPeerPresence(lastCheckedAt, nowMs)) {
        lastPresenceCheckAtRef.current.set(thread.id, nowMs);
        void checkFriendStatus(thread.id);
      }
    }
  }, [thread, friendStatusByUid]);

  const syncTargetInViewportRef = useRef<(() => void) | null>(null);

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
      if (e.key === "Escape") {
        clearSelectionMode();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selectionMode, clearSelectionMode]);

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

  const selectableKeys = useMemo(() => {
    const keys: string[] = [];
    for (let i = 0; i < visibleMessages.length; i += 1) {
      const m = visibleMessages[i];
      if (!m) continue;
      const key = resolveMessageDomKey(m, i);
      if (!hiddenPollActivityKeys.has(key)) {
        keys.push(key);
      }
    }
    return keys;
  }, [visibleMessages, hiddenPollActivityKeys]);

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

  return (
    <main className="flex min-w-0 flex-1 flex-col bg-canvas">
      <ChatHeader thread={thread} />

      <PinnedBar
        pinnedMessages={pinnedMessages}
        onJumpToPinned={jumpToQuoted}
        onToggleInfoDrawer={toggleInfoDrawer}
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

        {timelineEntries.map((entry) => {
          if (entry.kind === "album") {
            const first = entry.items[0];
            if (!first) return null;
            const highlighted = entry.items.some((item) => item.msgKey === quoteHighlightId);
            const senderInfo = !first.msg.is_outgoing ? resolveSender(first.msg, thread) : null;
            return (
              <div
                key={entry.key}
                className={cn("flex min-w-0 flex-col", entry.isGroupedWithPrev ? "mt-0.5" : "mt-2")}
              >
                {entry.showDivider ? <DateDivider ts={first.msg.ts} /> : null}
                <MessageBubble
                  msg={first.msg}
                  albumItems={entry.items}
                  thread={thread}
                  isGroupedWithPrev={entry.isGroupedWithPrev}
                  highlighted={highlighted}
                  senderInfo={senderInfo}
                  mentionNames={mentionNames}
                  jumpToQuoted={jumpToQuoted}
                  resolveReplySenderName={resolveReplySenderName}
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

          return (
            <div
              key={msgKey}
              className={cn("flex min-w-0 flex-col", isGroupedWithPrev ? "mt-0.5" : "mt-2")}
            >
              {showDivider ? <DateDivider ts={msg.ts} /> : null}

              {(() => {
                const msgPollId = extractPollIdFromMessage(msg);
                const primaryKey = msgPollId !== null ? primaryPollKeys.get(msgPollId) : undefined;
                const isPollActivityOnly = Boolean(primaryKey && primaryKey !== msgKey);
                return (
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
                );
              })()}
            </div>
          );
        })}
      </ChatMessageList>

      {selectionMode && selectionSummary ? (
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border bg-card px-4 py-3">
          <div className="flex items-center gap-2">
            <span className="text-sm font-medium text-foreground">
              Đã chọn {selectionSummary.total} tin
            </span>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => {
                if (selectableKeys.length > 0 && selectableKeys.every((k) => selectedSet.has(k))) {
                  selectAllMsgKeys([]);
                } else {
                  selectAllMsgKeys(selectableKeys);
                }
              }}
              className="h-8 gap-1.5 text-xs"
            >
              <CheckSquare className="h-3.5 w-3.5" aria-hidden="true" />
              {selectableKeys.length > 0 && selectableKeys.every((k) => selectedSet.has(k))
                ? "Bỏ chọn tất cả"
                : "Chọn tất cả"}
            </Button>
          </div>
          <div className="flex items-center gap-1.5">
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={selectionSummary.forwardable.length === 0}
              onClick={() => setForwardBatch(selectionSummary.forwardable)}
              className="h-8 gap-1.5 text-xs"
            >
              <Forward className="h-3.5 w-3.5" aria-hidden="true" />
              Chuyển tiếp
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={selectionSummary.downloadable.length === 0}
              onClick={() => {
                const items = selectionSummary.downloadable;
                clearSelectionMode();
                void (async () => {
                  let failed = 0;
                  for (const item of items) {
                    try {
                      await downloadFile(item.url, item.fileName, downloadDir);
                    } catch {
                      failed += 1;
                    }
                  }
                  if (failed > 0) {
                    showToast(`Không thể tải ${failed}/${items.length} tệp`, "error");
                  } else {
                    showToast(`Đã tải ${items.length} tệp`);
                  }
                })();
              }}
              className="h-8 gap-1.5 text-xs"
            >
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
              Tải xuống
            </Button>
            <Button
              type="button"
              size="sm"
              variant="destructive"
              disabled={selectionSummary.deletable.length === 0}
              onClick={() => {
                const items = selectionSummary.deletable;
                clearSelectionMode();
                void (async () => {
                  let failed = 0;
                  for (const item of items) {
                    try {
                      await deleteForMe(thread.id, thread.is_group, item);
                    } catch {
                      failed += 1;
                    }
                  }
                  if (failed > 0) {
                    showToast(`Không thể xóa ${failed}/${items.length} tin nhắn`, "error");
                  } else {
                    showToast(`Đã xóa ${items.length} tin nhắn`);
                  }
                })();
              }}
              className="h-8 gap-1.5 text-xs"
            >
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              Xóa phía tôi
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={clearSelectionMode}
              className="h-8 gap-1 text-xs"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
              Hủy
            </Button>
          </div>
        </div>
      ) : (
        <Composer key={thread.id} thread={thread} />
      )}
    </main>
  );
}
