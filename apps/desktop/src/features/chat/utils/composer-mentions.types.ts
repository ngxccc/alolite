import type { MENTION_TYPE_ALL, MENTION_TYPE_USER } from "./composer-mentions.constants";
export interface MentionCandidate {
  readonly uid: string;
  readonly name: string;
  readonly avatar: string | null;
  readonly isAll: boolean;
}

export interface ActiveMentionTrigger {
  readonly start: number;
  readonly end: number;
  readonly query: string;
}

export interface PendingComposerMention {
  readonly uid: string;
  readonly label: string;
  readonly start: number;
  readonly end: number;
  readonly type: typeof MENTION_TYPE_USER | typeof MENTION_TYPE_ALL;
}
