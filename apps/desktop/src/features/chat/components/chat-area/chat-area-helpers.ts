import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { compareNumericIds } from "@/shared/domain/threads";
import { resolveDeliveryLabel } from "@/shared/domain/messages";
import type { ChatTimelineEntry } from "@/features/chat/utils/photo-albums";
import type { MemberDeliveryWatermark } from "@/stores/types";

/**
 * Find the DOM key of the most recent outgoing, non-recalled message that has a delivery label.
 */
export function findLastOutgoingDeliveryKey(
  timelineEntries: readonly ChatTimelineEntry[],
): string | null {
  for (let i = timelineEntries.length - 1; i >= 0; i -= 1) {
    const entry = timelineEntries[i];
    if (!entry) continue;
    const item = entry.kind === "album" || entry.kind === "sticker_group" ? entry.items[0] : entry;
    if (!item) continue;
    if (item.msg.is_outgoing && !item.msg.is_recalled && resolveDeliveryLabel(item.msg)) {
      return item.msgKey;
    }
  }
  return null;
}

/**
 * Partition recipients who have seen or received a message using numeric message ID ordering.
 */
export function computeSeenAndDeliveredUids(
  msg: ChatMessage,
  thread: Thread,
  memberDeliveryMap: Record<string, MemberDeliveryWatermark> | undefined,
): { seenUids: string[]; deliveredUids: string[] } {
  if (!msg.id) {
    return { seenUids: [], deliveredUids: [] };
  }

  const seenUids: string[] = [];
  const deliveredUids: string[] = [];

  if (memberDeliveryMap) {
    for (const [uid, mark] of Object.entries(memberDeliveryMap)) {
      const seenCmp = mark.seenMsgId ? compareNumericIds(msg.id, mark.seenMsgId) : null;
      if (seenCmp !== null && seenCmp <= 0) {
        seenUids.push(uid);
        continue;
      }
      if (mark.deliveredMsgId) {
        const deliveredCmp = compareNumericIds(msg.id, mark.deliveredMsgId);
        if (deliveredCmp !== null && deliveredCmp <= 0) {
          deliveredUids.push(uid);
        }
      }
    }
    return { seenUids, deliveredUids };
  }

  if (!thread.is_group) {
    if (msg.delivery === "Read") {
      seenUids.push(thread.id);
    } else if (msg.delivery === "Delivered") {
      deliveredUids.push(thread.id);
    }
  }

  return { seenUids, deliveredUids };
}
