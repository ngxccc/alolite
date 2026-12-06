import {
  computePollActivityCollapseMap,
  extractPollIdFromMessage,
  resolvePrimaryPollMessageKeys,
} from "@/shared/domain/polls";
import { shouldRefreshPeerPresence } from "@/shared/domain/presence";
import { isRecalledMessage } from "@/shared/domain/messages";
import { ArrowUp } from "lucide-react";
import {
  REACTION_JUMP_AUTO_DISMISS_MS,
  resolveUnreadReactionJumpTarget,
  shouldShowReactionJumpButton,
} from "@/shared/domain/reaction-jump";
import { isCloudThread } from "@/shared/domain/threads";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Thread } from "@/shared/types/ipc.generated";
import { cn } from "cn";
import { dayKey, matchesVnQuery } from "@/shared/utils/text";
import { checkFriendStatus, loadGroupHistory, sendReactSeen } from "@/shared/commands";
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
import { MessageBubble } from "./message-bubble";
import { useChatScroll } from "./use-chat-scroll";
import { useSenderLookup } from "./use-sender-lookup";

const EMPTY_MENTION_NAMES: readonly string[] = [];

export function ChatArea() {
  const thread: Thread | undefined = useChatStore((s) =>
    s.selectedThreadId ? s.threadsById[s.selectedThreadId] : undefined,
  );
  const filterStarredOnly = useChatStore((s) => s.filterStarredOnly);
  const renderLimitByThread = useChatStore((s) => s.renderLimitByThread);
  const historyReachedStart = useChatStore((s) => s.historyReachedStart);
  const localHistoryPageByThread = useChatStore((s) => s.localHistoryPageByThread);
  const quoteHighlightId = useChatStore((s) => s.quoteHighlightId);
  const toggleInfoDrawer = useChatStore((s) => s.toggleInfoDrawer);
  const clearUnreadReactionLocal = useChatStore((s) => s.clearUnreadReactionLocal);
  const inChatSearchOpen = useUIStore((s) => s.inChatSearchOpen);
  const inChatSearchQuery = useUIStore((s) => s.inChatSearchQuery);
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
    (s) => s.settings?.preserve_recalled_messages ?? false,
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

  const {
    scrollRef,
    msgRefs,
    jumpToQuoted,
    jumpToMessageById,
    isMessageVisibleInViewport,
    handleScroll,
    stickToBottomSignal,
    newMessagesBelowCount,
    clearNewMessagesBelow,
  } = useChatScroll({
    thread,
    visibleMessages,
    quoteHighlightId,
  });

  const [dismissedReactionIds, setDismissedReactionIds] = useState<Set<string>>(() => new Set());
  const reactionJumpTarget = useMemo(
    () => resolveUnreadReactionJumpTarget(thread, dismissedReactionIds),
    [thread, dismissedReactionIds],
  );
  const [targetInViewport, setTargetInViewport] = useState(false);

  const dismissReactionJump = useCallback(
    (reactionId: string) => {
      setDismissedReactionIds((prev) => {
        if (prev.has(reactionId)) return prev;
        const next = new Set(prev);
        next.add(reactionId);
        return next;
      });
      if (thread) {
        clearUnreadReactionLocal(thread.id, reactionId);
        void sendReactSeen(thread.id, thread.is_group, [reactionId]);
      }
    },
    [thread, clearUnreadReactionLocal],
  );

  const dismissReactionJumpRef = useRef(dismissReactionJump);
  dismissReactionJumpRef.current = dismissReactionJump;

  const reactionTargetId = reactionJumpTarget?.reactionId ?? null;
  const reactionTargetKey = reactionJumpTarget?.msgKey ?? null;

  useEffect(() => {
    if (!reactionTargetKey) {
      setTargetInViewport(false);
      return;
    }
    setTargetInViewport(isMessageVisibleInViewport(reactionTargetKey));
  }, [reactionTargetKey, isMessageVisibleInViewport]);

  const handleChatScroll = useCallback(() => {
    handleScroll();
    if (reactionTargetKey) {
      setTargetInViewport(isMessageVisibleInViewport(reactionTargetKey));
    }
  }, [handleScroll, reactionTargetKey, isMessageVisibleInViewport]);

  const showReactionJump = shouldShowReactionJumpButton({
    hasTarget: Boolean(reactionTargetId),
    unreadJumpVisible: newMessagesBelowCount > 0,
    targetAlreadyVisible: targetInViewport,
  });

  useEffect(() => {
    if (!showReactionJump || !reactionTargetId) return;
    const timer = window.setTimeout(() => {
      dismissReactionJumpRef.current(reactionTargetId);
    }, REACTION_JUMP_AUTO_DISMISS_MS);
    return () => window.clearTimeout(timer);
  }, [showReactionJump, reactionTargetId]);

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

  let prevDay = "";

  const primaryPollKeys = resolvePrimaryPollMessageKeys(visibleMessages);
  const { hiddenKeys: hiddenPollActivityKeys, summaryByKey: pollActivitySummaryByKey } =
    computePollActivityCollapseMap(visibleMessages, primaryPollKeys, dayKey);
  const pollCountByPollId = new Map<number, number>();
  for (const m of visibleMessages) {
    const pid = extractPollIdFromMessage(m);
    if (pid !== null) {
      pollCountByPollId.set(pid, (pollCountByPollId.get(pid) ?? 0) + 1);
    }
  }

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
        onScroll={handleChatScroll}
        stickToBottomSignal={stickToBottomSignal}
        suspendAutoStick={Boolean(quoteHighlightId)}
        newMessagesCount={newMessagesBelowCount}
        onScrollToBottom={clearNewMessagesBelow}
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
              className="h-8 gap-1.5 rounded-full border-border bg-popover/95 px-3 text-xs font-medium text-foreground shadow-md backdrop-blur-xs transition-all duration-150 hover:bg-popover"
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

        {visibleMessages.map((msg, idx) => {
          const msgKey = msg.id || msg.client_message_id || `${msg.ts}_${idx}`;
          if (hiddenPollActivityKeys.has(msgKey)) return null;

          const dk = dayKey(msg.ts);
          const showDivider = Boolean(dk && dk !== prevDay);
          if (dk) prevDay = dk;

          const prevMsg = !showDivider && idx > 0 ? visibleMessages.at(idx - 1) : undefined;
          const isGroupedWithPrev =
            prevMsg?.is_outgoing === msg.is_outgoing && prevMsg.sender === msg.sender;
          const pollSummary = pollActivitySummaryByKey.get(msgKey);
          const highlighted = quoteHighlightId === msgKey;
          const senderInfo = !msg.is_outgoing ? resolveSender(msg, thread) : null;

          return (
            <div
              key={msgKey}
              ref={(el) => {
                msgRefs.current[msgKey] = el;
              }}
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
                      primaryKey
                        ? () => {
                            const target = msgRefs.current[primaryKey];
                            target?.scrollIntoView({ behavior: "smooth", block: "center" });
                          }
                        : undefined
                    }
                    setRef={(el) => {
                      if (el) {
                        msgRefs.current[msgKey] = el;
                      }
                    }}
                  />
                );
              })()}
            </div>
          );
        })}
      </ChatMessageList>

      <Composer thread={thread} />
    </main>
  );
}
