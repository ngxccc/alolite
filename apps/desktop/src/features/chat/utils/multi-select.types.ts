import type { ChatMessage } from "@/shared/types/ipc.generated";

export interface SelectableMessageOptions {
  isPollActivityOnly?: boolean;
  preserveRecalledMessages?: boolean;
}

export interface SelectionSummary {
  total: number;
  forwardable: ChatMessage[];
  downloadable: { msg: ChatMessage; url: string; fileName: string }[];
  deletable: ChatMessage[];
}

export interface SequentialBatchResult {
  succeeded: number;
  failed: number;
  aborted: boolean;
  lastError: string | null;
}
