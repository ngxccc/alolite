import type { Thread } from "@/shared/types/ipc.generated";

export interface GroupBoardPermissionContext {
  currentUserUin: string;
  thread?: Pick<Thread, "presentation"> | null;
}

export type PinnedBoardItemKind = "note" | "reminder" | "poll" | "message";
