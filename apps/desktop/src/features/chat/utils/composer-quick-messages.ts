import type { ActiveQuickMessageTrigger } from "./composer-quick-messages.types";
export type { ActiveQuickMessageTrigger } from "./composer-quick-messages.types";
import type { QuickMessageItem } from "@/shared/types/ipc.generated";
import { matchesVnQuery } from "@/shared/utils/text";

const VALID_PRECEDING_CHAR = /\s/;
const MAX_QUERY_LEN = 32;

export function findActiveQuickMessageTrigger(
  text: string,
  caret: number,
): ActiveQuickMessageTrigger | null {
  const safeCaret = Math.max(0, Math.min(caret, text.length));
  const before = text.slice(0, safeCaret);
  const slashIdx = before.lastIndexOf("/");
  if (slashIdx < 0) return null;
  if (slashIdx > 0 && !VALID_PRECEDING_CHAR.test(before.charAt(slashIdx - 1))) {
    return null;
  }
  const query = before.slice(slashIdx + 1);
  if (query.length > MAX_QUERY_LEN || /[\s\r\n]/.test(query)) {
    return null;
  }
  return { start: slashIdx, end: safeCaret, query };
}

export function filterQuickMessageCandidates(
  items: readonly QuickMessageItem[],
  query: string,
): QuickMessageItem[] {
  const trimmed = query.trim();
  if (!trimmed) {
    return items.slice(0, 12);
  }
  return items
    .filter((item) => matchesVnQuery(item.keyword, trimmed) || matchesVnQuery(item.title, trimmed))
    .slice(0, 12);
}

export function applyQuickMessageSelection(
  text: string,
  trigger: ActiveQuickMessageTrigger,
  item: QuickMessageItem,
): { text: string; caret: number } {
  const prefix = text.slice(0, trigger.start);
  const suffix = text.slice(trigger.end);
  const inserted = item.title;
  return {
    text: `${prefix}${inserted}${suffix}`,
    caret: prefix.length + inserted.length,
  };
}
