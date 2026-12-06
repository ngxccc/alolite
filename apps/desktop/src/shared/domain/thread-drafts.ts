export interface ThreadDraftMention {
  readonly uid: string;
  readonly label: string;
  readonly start: number;
  readonly end: number;
  readonly type: 0 | 1;
}

import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";

export interface ThreadDraft {
  readonly text: string;
  readonly replyToId: string | null;
  readonly replyTo: ChatMessage | null;
  pendingMentions: ThreadDraftMention[];
  readonly updatedAt: number;
}

export interface ThreadDraftInput {
  readonly text: string;
  readonly replyToId: string | null;
  readonly replyTo: ChatMessage | null;
  readonly pendingMentions: readonly ThreadDraftMention[];
}

export function hasNonEmptyDraftText(text: string): boolean {
  return text.trim().length > 0;
}

export function hasVisibleDraftIndicator(draft: ThreadDraft | null | undefined): boolean {
  return Boolean(draft && hasNonEmptyDraftText(draft.text));
}

export function isDraftEmpty(draft: Pick<ThreadDraft, "text" | "replyTo">): boolean {
  return !hasNonEmptyDraftText(draft.text) && draft.replyTo === null;
}

export function normalizeThreadDraft(
  draft: ThreadDraftInput,
  updatedAt = Date.now(),
): ThreadDraft | null {
  if (isDraftEmpty(draft)) {
    return null;
  }
  const replyTo = draft.replyTo && !draft.replyTo.is_recalled ? draft.replyTo : null;
  const replyToId = replyTo ? (draft.replyToId ?? replyTo.id) : null;
  return {
    text: draft.text,
    replyToId,
    replyTo,
    pendingMentions: hasNonEmptyDraftText(draft.text) ? [...draft.pendingMentions] : [],
    updatedAt,
  };
}

export function resolveDraftReplyTarget(
  thread: Pick<Thread, "messages"> | null | undefined,
  draft: ThreadDraft | null | undefined,
): ChatMessage | null {
  if (!draft?.replyToId) {
    return null;
  }
  if (thread) {
    const liveMatch = thread.messages.find((m) => m.id === draft.replyToId);
    if (liveMatch) {
      return liveMatch.is_recalled ? null : liveMatch;
    }
  }
  if (draft.replyTo && !draft.replyTo.is_recalled) {
    return draft.replyTo;
  }
  return null;
}
