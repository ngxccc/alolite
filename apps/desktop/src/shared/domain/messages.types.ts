import type { CallOutcome, ChatMessage, RichCardPayload } from "@/shared/types/ipc.generated";

export interface CallCardMeta {
  title: string;
  subtitle: string;
  isMissedOrFailed: boolean;
  isVideo: boolean;
  outcome?: CallOutcome;
  isOutgoing?: boolean;
}

export type MessageBubbleClassification =
  | { kind: "recalled" }
  | { kind: "sticker" }
  | { kind: "poll"; pollId: number | null }
  | { kind: "rich_card"; card: RichCardPayload }
  | { kind: "call"; callCard: CallCardMeta }
  | { kind: "video" }
  | { kind: "photo" }
  | { kind: "file" }
  | { kind: "text" };

export interface ThreadSharedMedia {
  photos: ChatMessage[];
  files: ChatMessage[];
  links: ChatMessage[];
}

export interface PhotoMediaUrls {
  rawUrl: string;
  isGif: boolean;
  isHd: boolean;
  initialSrc: string;
  fallbackSrc: string;
  fullUrl: string;
}
