import type { ChatMessage } from "@/shared/types/ipc.generated";

export interface TimelineMessageItem {
  readonly msg: ChatMessage;
  readonly msgKey: string;
}

export type ChatTimelineEntry =
  | {
      readonly kind: "single";
      readonly msg: ChatMessage;
      readonly msgKey: string;
      readonly showDivider: boolean;
      readonly isGroupedWithPrev: boolean;
    }
  | {
      readonly kind: "album";
      readonly items: readonly TimelineMessageItem[];
      readonly key: string;
      readonly showDivider: boolean;
      readonly isGroupedWithPrev: boolean;
    }
  | {
      readonly kind: "sticker_group";
      readonly items: readonly TimelineMessageItem[];
      readonly key: string;
      readonly showDivider: boolean;
      readonly isGroupedWithPrev: boolean;
    };
