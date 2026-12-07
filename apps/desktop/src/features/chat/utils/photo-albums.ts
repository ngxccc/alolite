import type { ChatMessage } from "@/shared/types/ipc.generated";
import {
  classifyMessageBubble,
  isRecalledMessage,
  shouldHideMediaCaption,
} from "@/shared/domain/messages";
import { normalizeTsMs } from "@/shared/utils/text";

const ALBUM_MAX_GAP_MS = 120_000;
const ALBUM_MAX_PHOTOS = 9;
const STICKER_GROUP_MAX_PER_ROW = 3;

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

export function isAlbumEligiblePhoto(msg: ChatMessage): boolean {
  if (isRecalledMessage(msg)) return false;
  if (msg.reply_to_text) return false;
  if (classifyMessageBubble(msg).kind !== "photo") return false;
  return shouldHideMediaCaption(msg);
}

export function isStickerGroupEligible(msg: ChatMessage): boolean {
  if (isRecalledMessage(msg)) return false;
  if (msg.reply_to_text) return false;
  return classifyMessageBubble(msg).kind === "sticker";
}

/**
 * Groups consecutive caption-free photo messages from the same sender within 2 minutes
 * (up to 9 items) into compact grid albums while keeping singletons untouched.
 */
export function buildChatTimelineEntries(
  messages: readonly ChatMessage[],
  hiddenKeys: ReadonlySet<string>,
  resolveKey: (msg: ChatMessage, idx: number) => string,
  dayKeyFn: (ts: number) => string,
): ChatTimelineEntry[] {
  const entries: ChatTimelineEntry[] = [];
  let prevDay = "";
  let prevVisibleMsg: ChatMessage | undefined;

  let idx = 0;
  while (idx < messages.length) {
    const msg = messages[idx];
    if (!msg) {
      idx += 1;
      continue;
    }
    const msgKey = resolveKey(msg, idx);
    if (hiddenKeys.has(msgKey)) {
      idx += 1;
      continue;
    }

    const dk = dayKeyFn(msg.ts);
    const showDivider = Boolean(dk && dk !== prevDay);
    if (dk) prevDay = dk;

    const isGroupedWithPrev =
      !showDivider &&
      prevVisibleMsg !== undefined &&
      prevVisibleMsg.is_outgoing === msg.is_outgoing &&
      prevVisibleMsg.sender === msg.sender;

    const isPhoto = isAlbumEligiblePhoto(msg);
    const isSticker = !isPhoto && isStickerGroupEligible(msg);

    if (!isPhoto && !isSticker) {
      entries.push({
        kind: "single",
        msg,
        msgKey,
        showDivider,
        isGroupedWithPrev,
      });
      prevVisibleMsg = msg;
      idx += 1;
      continue;
    }

    const maxGroupLen = isPhoto ? ALBUM_MAX_PHOTOS : STICKER_GROUP_MAX_PER_ROW;
    const isEligible = isPhoto ? isAlbumEligiblePhoto : isStickerGroupEligible;
    const groupItems: TimelineMessageItem[] = [{ msg, msgKey }];
    let lastInRun = msg;
    let scan = idx + 1;

    while (scan < messages.length && groupItems.length < maxGroupLen) {
      const next = messages[scan];
      if (!next) {
        scan += 1;
        continue;
      }
      const nextKey = resolveKey(next, scan);
      if (hiddenKeys.has(nextKey)) {
        scan += 1;
        continue;
      }
      const nextDay = dayKeyFn(next.ts);
      const crossesDay = Boolean(nextDay && dk && nextDay !== dk);
      const sameSender =
        next.is_outgoing === lastInRun.is_outgoing && next.sender === lastInRun.sender;
      const withinWindow =
        Math.abs(normalizeTsMs(next.ts) - normalizeTsMs(lastInRun.ts)) <= ALBUM_MAX_GAP_MS;

      if (crossesDay || !sameSender || !withinWindow || !isEligible(next)) {
        break;
      }

      groupItems.push({ msg: next, msgKey: nextKey });
      lastInRun = next;
      scan += 1;
    }

    if (groupItems.length >= 2) {
      entries.push({
        kind: isPhoto ? "album" : "sticker_group",
        items: groupItems,
        key: `${isPhoto ? "album" : "sticker_group"}_${msgKey}_${groupItems.length}`,
        showDivider,
        isGroupedWithPrev,
      });
      prevVisibleMsg = lastInRun;
      idx = scan;
    } else {
      entries.push({
        kind: "single",
        msg,
        msgKey,
        showDivider,
        isGroupedWithPrev,
      });
      prevVisibleMsg = msg;
      idx += 1;
    }
  }

  return entries;
}
