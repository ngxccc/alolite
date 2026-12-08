import { isRecalledMessage } from "@/shared/domain/messages";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { normalizeTsMs } from "@/shared/utils/text";

export function isSyntheticMessageId(id: string | null | undefined): boolean {
  const trimmed = (id ?? "").trim();
  return !trimmed || trimmed === "0" || trimmed.startsWith("out_") || trimmed.startsWith("local_");
}

export const GROUP_ADMIN_DELETE_WINDOW_MS = 24 * 60 * 60 * 1000;

export function canAdminDeleteMessage(
  thread: Thread,
  currentUserId: string,
  msg: ChatMessage,
  nowMs = Date.now(),
): boolean {
  const actor = currentUserId.trim();
  if (
    !thread.is_group ||
    !actor ||
    actor === "0" ||
    isRecalledMessage(msg) ||
    isSyntheticMessageId(msg.id)
  ) {
    return false;
  }
  const msgTs = normalizeTsMs(msg.ts);
  if (msgTs > 0 && nowMs - msgTs > GROUP_ADMIN_DELETE_WINDOW_MS) {
    return false;
  }

  const creator = (thread.presentation.creator_id ?? "").trim();
  const adminIds = (thread.presentation.admin_ids ?? []).map((id) => id.trim()).filter(Boolean);
  if (creator && creator !== "0" && creator === actor) {
    return true;
  }
  if (!adminIds.includes(actor)) {
    return false;
  }

  const sender = msg.is_outgoing ? actor : (msg.sender_id ?? "").trim();
  if (sender && creator && sender === creator) {
    return false;
  }
  if (sender && sender !== actor && adminIds.includes(sender)) {
    return false;
  }
  return true;
}

export type GroupMemberRole = "owner" | "admin" | "member";

export function getGroupMemberRole(
  thread: Pick<Thread, "is_group" | "presentation">,
  userId: string | null | undefined,
): GroupMemberRole {
  const uid = (userId ?? "").trim();
  if (!thread.is_group || !uid) return "member";
  const creator = (thread.presentation.creator_id ?? "").trim();
  if (creator && creator !== "0" && creator === uid) {
    return "owner";
  }
  const admins = thread.presentation.admin_ids ?? [];
  if (admins.some((id) => id.trim() === uid)) {
    return "admin";
  }
  return "member";
}
