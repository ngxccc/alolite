import { buildPollTimelineProjection, extractPollIdFromMessage } from "@/shared/domain/polls";
import { shouldRefreshPeerPresence } from "@/shared/domain/presence";
import { isOaMessage, isRecalledMessage, resolveMessageDomKey } from "@/shared/domain/messages";
import { ArrowUp } from "lucide-react";
import { isCloudThread } from "@/shared/domain/threads";
import { useCallback, useEffect, useMemo, useRef } from "react";
import type { Thread } from "@/shared/types/ipc.generated";
import { cn } from "cn";
import { dayKey, matchesVnQuery } from "@/shared/utils/text";
import { checkFriendStatus, loadGroupHistory } from "@/shared/commands";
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
import { formatTypingLabel } from "@/features/chat/utils/typing-indicator";
import type { TypingEntry } from "@/stores/use-chat-store";
import { MessageBubble } from "./message-bubble";
import { useChatScroll } from "./use-chat-scroll";
import { useReactionJump } from "./use-reaction-jump";
import { useSenderLookup } from "./use-sender-lookup";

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
  const pruneExpiredTyping = useChatStore((s) => s.pruneExpiredTyping);
  const typingEntries = useChatStore(
    (s) => s.typingByThread[thread?.id ?? ""] ?? EMPTY_TYPING_ENTRIES,
  );
  const inChatSearchOpen = useUIStore((s) => s.inChatSearchOpen);
  const inChatSearchQuery = useUIStore((s) => s.inChatSearchQuery);
  const setInChatSearchQuery = useUIStore((s) => s.setInChatSearchQuery);
  const setInChatSearchOpen = useUIStore((s) => s.setInChatSearchOpen);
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
    if (typingEntries.length === 0) return;
    const now = Date.now();
    let earliest = Number.POSITIVE_INFINITY;
    for (const entry of typingEntries) {
      if (entry.expiresAt < earliest) {
        earliest = entry.expiresAt;
      }
    }
    const delay = Math.max(0, earliest - now);
    const timer = window.setTimeout(() => {
      pruneExpiredTyping(Date.now());
    }, delay);
    return () => window.clearTimeout(timer);
  }, [typingEntries, pruneExpiredTyping]);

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

      {typingLabel ? (
        <div className="flex items-center gap-2 px-4 py-1 text-xs text-muted-foreground select-none">
          <span className="inline-flex items-center gap-0.5" aria-hidden="true">
            <span className="h-1.5 w-1.5 animate-bounce rounded-full bg-primary [animation-delay:0ms]" />
            <span className="h-1.5 w-1.5 animate-bounce rounded-full bg-primary [animation-delay:150ms]" />
            <span className="h-1.5 w-1.5 animate-bounce rounded-full bg-primary [animation-delay:300ms]" />
          </span>
          <span className="truncate">{typingLabel}</span>
        </div>
      ) : null}

      <Composer key={thread.id} thread={thread} />
    </main>
  );
}
