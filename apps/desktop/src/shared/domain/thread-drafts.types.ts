import type { ChatMessage } from "@/shared/types/ipc.generated";

export interface ThreadDraftMention {
  readonly uid: string;
  readonly label: string;
  readonly start: number;
  readonly end: number;
  readonly type: 0 | 1;
}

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
