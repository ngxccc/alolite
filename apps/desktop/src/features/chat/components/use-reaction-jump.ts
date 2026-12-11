import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { getIpcClient } from "@/shared/api/ipc";
import {
  REACTION_JUMP_AUTO_DISMISS_MS,
  resolveUnreadReactionJumpTarget,
  shouldShowReactionJumpButton,
} from "@/shared/domain/reaction-jump";
import { useChatStore } from "@/stores";

interface UseReactionJumpOptions {
  thread: Thread | undefined;
  visibleMessages: readonly ChatMessage[];
  newMessagesBelowCount: number;
  isMessageVisibleInViewport: (msgKey: string, fallbackIds?: readonly string[]) => boolean;
}

export function useReactionJump({
  thread,
  visibleMessages,
  newMessagesBelowCount,
  isMessageVisibleInViewport,
}: UseReactionJumpOptions) {
  const clearUnreadReactionLocal = useChatStore((s) => s.clearUnreadReactionLocal);
  const [dismissedReactionIds, setDismissedReactionIds] = useState<Set<string>>(() => new Set());
  const [targetInViewport, setTargetInViewport] = useState(false);

  const reactionJumpTarget = useMemo(
    () => resolveUnreadReactionJumpTarget(thread, dismissedReactionIds),
    [thread, dismissedReactionIds],
  );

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
        void getIpcClient().sendReactSeen(thread.id, thread.is_group, [reactionId]);
      }
    },
    [thread, clearUnreadReactionLocal],
  );

  const dismissReactionJumpRef = useRef(dismissReactionJump);
  dismissReactionJumpRef.current = dismissReactionJump;

  const reactionTargetId = reactionJumpTarget?.reactionId ?? null;
  const reactionTargetKey = reactionJumpTarget?.msgKey ?? null;
  const reactionTargetFallbackIds = useMemo(
    () =>
      reactionJumpTarget
        ? [reactionJumpTarget.msgId, reactionJumpTarget.clientMsgId].filter(Boolean)
        : [],
    [reactionJumpTarget],
  );

  const syncTargetInViewport = useCallback(() => {
    if (!reactionTargetKey) {
      setTargetInViewport(false);
      return;
    }
    setTargetInViewport(isMessageVisibleInViewport(reactionTargetKey, reactionTargetFallbackIds));
  }, [reactionTargetKey, reactionTargetFallbackIds, isMessageVisibleInViewport]);

  useEffect(() => {
    syncTargetInViewport();
  }, [syncTargetInViewport, visibleMessages.length]);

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

  return {
    reactionJumpTarget,
    showReactionJump,
    dismissReactionJump,
    syncTargetInViewport,
  };
}
