import type { ChatMessage, Thread, UnreadReactionState } from "@/shared/types/ipc.generated";
import { resolveMessageDomKey } from "@/shared/domain/messages";
import { compareNumericIds } from "@/shared/domain/threads";

export const REACTION_JUMP_AUTO_DISMISS_MS = 10_000;

export interface ReactionJumpTarget {
  readonly index: number;
  readonly msgKey: string;
  readonly msgId: string;
  readonly clientMsgId: string;
  readonly reactionId: string;
  readonly reactIcon: string;
  readonly senderName: string | null;
}

export function isNewerReactionId(
  reactionId: string | null | undefined,
  lastSeenReactId: string | null | undefined,
): boolean {
  const candidate = (reactionId ?? "").trim();
  if (!candidate) return false;
  const seen = (lastSeenReactId ?? "").trim();
  if (!seen) return true;
  const cmp = compareNumericIds(candidate, seen);
  return cmp !== null ? cmp > 0 : candidate !== seen;
}

export function findReactionTargetMessageIndex(
  messages: readonly ChatMessage[],
  candidate: Pick<UnreadReactionState, "msg_id" | "client_msg_id">,
): number {
  const targetMsgId = (candidate.msg_id ?? "").trim();
  const targetClientId = (candidate.client_msg_id ?? "").trim();
  if (!targetMsgId && !targetClientId) {
    return -1;
  }
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const msg = messages[i];
    if (!msg) continue;
    if (msg.kind === "recall" || msg.kind === "delete") {
      if (
        (targetMsgId && msg.id === targetMsgId) ||
        (targetClientId && msg.client_message_id === targetClientId)
      ) {
        return -1;
      }
      continue;
    }
    if (targetMsgId && msg.id === targetMsgId) {
      return i;
    }
    if (targetClientId && msg.client_message_id === targetClientId) {
      return i;
    }
  }
  return -1;
}

export function resolveUnreadReactionJumpTarget(
  thread: Pick<Thread, "messages" | "unread"> | undefined,
  dismissedReactionIds?: ReadonlySet<string>,
): ReactionJumpTarget | null {
  const candidate = thread?.unread.unread_reaction;
  if (!thread || !candidate) return null;
  const reactionId = (candidate.reaction_id ?? "").trim();
  if (!reactionId) return null;
  if (dismissedReactionIds?.has(reactionId)) return null;
  if (!isNewerReactionId(reactionId, thread.unread.last_seen_react_id)) return null;

  const index = findReactionTargetMessageIndex(thread.messages, candidate);
  if (index < 0) return null;
  const msg = thread.messages[index];
  if (!msg) return null;

  return {
    index,
    msgKey: resolveMessageDomKey(msg, index),
    msgId: msg.id || (candidate.msg_id ?? ""),
    clientMsgId: msg.client_message_id || (candidate.client_msg_id ?? ""),
    reactionId,
    reactIcon: (candidate.react_icon ?? "").trim() || "/-heart",
    senderName: candidate.sender_name ?? null,
  };
}

export interface ReactionJumpVisibilityInput {
  readonly hasTarget: boolean;
  readonly unreadJumpVisible: boolean;
  readonly targetAlreadyVisible: boolean;
}

export function shouldShowReactionJumpButton(input: ReactionJumpVisibilityInput): boolean {
  return input.hasTarget && !input.unreadJumpVisible && !input.targetAlreadyVisible;
}
