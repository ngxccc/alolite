import type { ChatTimelineEntry } from "./photo-albums";
import { classifyMessageBubble } from "@/shared/domain/messages";

const DIVIDER_ESTIMATE_PX = 36;
const TEXT_ROW_ESTIMATE_PX = 64;
const MEDIA_ROW_ESTIMATE_PX = 200;
const ALBUM_ROW_ESTIMATE_PX = 220;

export function getTimelineEntryKey(entry: ChatTimelineEntry): string {
  return entry.kind === "album" || entry.kind === "sticker_group" ? entry.key : entry.msgKey;
}

export function estimateTimelineEntrySize(entry: ChatTimelineEntry): number {
  const dividerHeight = entry.showDivider ? DIVIDER_ESTIMATE_PX : 0;
  if (entry.kind === "album" || entry.kind === "sticker_group") {
    return ALBUM_ROW_ESTIMATE_PX + dividerHeight;
  }
  const kind = classifyMessageBubble(entry.msg).kind;
  const base =
    kind === "text" || kind === "recalled" ? TEXT_ROW_ESTIMATE_PX : MEDIA_ROW_ESTIMATE_PX;
  return base + dividerHeight;
}

export function findTimelineEntryIndex(
  entries: readonly ChatTimelineEntry[],
  targetKey: string,
  fallbackIds: readonly string[] = [],
): number {
  const idSet = fallbackIds.length > 0 ? new Set(fallbackIds.filter(Boolean)) : null;

  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i];
    if (!entry) continue;

    if (entry.kind === "album" || entry.kind === "sticker_group") {
      if (entry.key === targetKey) return i;
      for (const item of entry.items) {
        if (item.msgKey === targetKey) return i;
        if (
          idSet &&
          (idSet.has(item.msgKey) ||
            (item.msg.id && idSet.has(item.msg.id)) ||
            (item.msg.client_message_id && idSet.has(item.msg.client_message_id)))
        ) {
          return i;
        }
      }
      continue;
    }

    if (entry.msgKey === targetKey) return i;
    if (
      idSet &&
      (idSet.has(entry.msgKey) ||
        (entry.msg.id && idSet.has(entry.msg.id)) ||
        (entry.msg.client_message_id && idSet.has(entry.msg.client_message_id)))
    ) {
      return i;
    }
  }

  return -1;
}
