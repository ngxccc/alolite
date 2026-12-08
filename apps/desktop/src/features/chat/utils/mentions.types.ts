import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";

export type MessageTextSegment =
  | {
      readonly kind: "text";
      readonly text: string;
    }
  | {
      readonly kind: "mention";
      readonly text: string;
      readonly uid?: string;
      readonly isAll: boolean;
    };

export type MentionSourceMessage = Pick<ChatMessage, "text" | "wire_ref" | "history_source">;

export type MentionThreadContext = Pick<Thread, "is_group" | "name" | "presentation" | "messages">;
