import type { OutgoingMention, SidebarMember } from "@/shared/types/ipc.generated";
import { matchesVnQuery } from "@/shared/utils/text";
import { MENTION_ALL_ID } from "./mentions";

export const MENTION_TYPE_USER = 0;
export const MENTION_TYPE_ALL = 1;

export interface MentionCandidate {
  readonly uid: string;
  readonly name: string;
  readonly avatar: string | null;
  readonly isAll: boolean;
}

export interface ActiveMentionTrigger {
  readonly start: number;
  readonly end: number;
  readonly query: string;
}

export interface PendingComposerMention {
  readonly uid: string;
  readonly label: string;
  readonly start: number;
  readonly end: number;
  readonly type: typeof MENTION_TYPE_USER | typeof MENTION_TYPE_ALL;
}

const MAX_QUERY_LEN = 40;
const MAX_QUERY_WORDS = 4;
const VALID_PRECEDING_CHAR = /[\s([{"'“‘]/;
const NUMERIC_UID_REGEX = /^\d{6,}$/;

export function findActiveMentionTrigger(text: string, caret: number): ActiveMentionTrigger | null {
  if (!text || caret <= 0 || caret > text.length) return null;

  const beforeCaret = text.slice(0, caret);
  const atIndex = beforeCaret.lastIndexOf("@");
  if (atIndex === -1) return null;

  if (atIndex > 0) {
    const prevChar = beforeCaret.charAt(atIndex - 1);
    if (!VALID_PRECEDING_CHAR.test(prevChar)) {
      return null;
    }
  }

  const query = beforeCaret.slice(atIndex + 1);
  if (query.includes("\n") || query.includes("\r") || query.length > MAX_QUERY_LEN) {
    return null;
  }

  const words = query.trim().split(/\s+/).filter(Boolean);
  if (words.length > MAX_QUERY_WORDS) {
    return null;
  }

  return {
    start: atIndex,
    end: caret,
    query,
  };
}

export function buildMentionCandidates(
  members: readonly SidebarMember[],
  currentUserUin: string | null | undefined,
  query: string,
): readonly MentionCandidate[] {
  const candidates: MentionCandidate[] = [];
  const trimmedQuery = query.trim();

  if (!trimmedQuery || matchesVnQuery("all moi nguoi tat ca", trimmedQuery)) {
    candidates.push({
      uid: MENTION_ALL_ID,
      name: "all",
      avatar: null,
      isAll: true,
    });
  }

  const seenUids = new Set<string>([MENTION_ALL_ID]);
  if (currentUserUin) {
    seenUids.add(currentUserUin);
  }

  for (const member of members) {
    const uid = member.id.trim();
    const name = member.name.trim();
    if (!uid || !name || seenUids.has(uid) || NUMERIC_UID_REGEX.test(name)) {
      continue;
    }
    if (trimmedQuery && !matchesVnQuery(name, trimmedQuery)) {
      continue;
    }
    seenUids.add(uid);
    candidates.push({
      uid,
      name,
      avatar: member.avatar,
      isAll: false,
    });
  }

  return candidates;
}

export function reconcilePendingMentions(
  prevText: string,
  nextText: string,
  prevMentions: readonly PendingComposerMention[],
): readonly PendingComposerMention[] {
  if (prevMentions.length === 0 || !nextText) return [];
  if (prevText === nextText) return prevMentions;

  const minLen = Math.min(prevText.length, nextText.length);
  let prefixLen = 0;
  while (prefixLen < minLen && prevText.charCodeAt(prefixLen) === nextText.charCodeAt(prefixLen)) {
    prefixLen += 1;
  }

  let suffixLen = 0;
  while (
    suffixLen < minLen - prefixLen &&
    prevText.charCodeAt(prevText.length - 1 - suffixLen) ===
      nextText.charCodeAt(nextText.length - 1 - suffixLen)
  ) {
    suffixLen += 1;
  }

  const changeStart = prefixLen;
  const prevChangeEnd = prevText.length - suffixLen;
  const delta = nextText.length - prevText.length;

  const nextMentions: PendingComposerMention[] = [];
  let searchCursor = 0;

  for (const mention of prevMentions) {
    if (changeStart >= mention.end) {
      if (nextText.slice(mention.start, mention.end) === mention.label) {
        nextMentions.push(mention);
        searchCursor = Math.max(searchCursor, mention.end);
      }
      continue;
    }
    if (prevChangeEnd <= mention.start) {
      const shiftedStart = mention.start + delta;
      const shiftedEnd = mention.end + delta;
      if (shiftedStart >= 0 && nextText.slice(shiftedStart, shiftedEnd) === mention.label) {
        nextMentions.push({
          ...mention,
          start: shiftedStart,
          end: shiftedEnd,
        });
        searchCursor = Math.max(searchCursor, shiftedEnd);
      }
      continue;
    }
    if (changeStart === 0 && prevChangeEnd === prevText.length) {
      const relocated = nextText.indexOf(mention.label, searchCursor);
      if (relocated !== -1) {
        const end = relocated + mention.label.length;
        nextMentions.push({
          ...mention,
          start: relocated,
          end,
        });
        searchCursor = end;
      }
    }
  }

  return nextMentions;
}

export function applyMentionSelection(
  text: string,
  trigger: ActiveMentionTrigger,
  candidate: MentionCandidate,
  prevMentions: readonly PendingComposerMention[],
): {
  readonly text: string;
  readonly caret: number;
  readonly mentions: readonly PendingComposerMention[];
} {
  const label = candidate.isAll ? "@all" : `@${candidate.name}`;
  const afterTrigger = text.slice(trigger.end);
  const needsTrailingSpace = afterTrigger.length === 0 || !/^\s/.test(afterTrigger);
  const inserted = needsTrailingSpace ? `${label} ` : label;
  const nextText = `${text.slice(0, trigger.start)}${inserted}${afterTrigger}`;
  const nextCaret = trigger.start + inserted.length;

  const reconciled = reconcilePendingMentions(text, nextText, prevMentions);
  const added: PendingComposerMention = {
    uid: candidate.uid,
    label,
    start: trigger.start,
    end: trigger.start + label.length,
    type: candidate.isAll ? MENTION_TYPE_ALL : MENTION_TYPE_USER,
  };

  const merged = [...reconciled, added].sort((a, b) => a.start - b.start);
  return {
    text: nextText,
    caret: nextCaret,
    mentions: merged,
  };
}

export function toOutgoingMentions(
  text: string,
  pendingMentions: readonly PendingComposerMention[],
): OutgoingMention[] {
  if (pendingMentions.length === 0) return [];

  const trimmed = text.trim();
  if (!trimmed) return [];

  const leadingTrim = text.length - text.trimStart().length;
  const out: OutgoingMention[] = [];

  for (const mention of [...pendingMentions].sort((a, b) => a.start - b.start)) {
    const pos = mention.start - leadingTrim;
    const len = mention.end - mention.start;
    if (pos < 0 || len <= 0 || pos + len > trimmed.length) continue;
    if (trimmed.slice(pos, pos + len) !== mention.label) continue;

    out.push({
      pos,
      len,
      uid: mention.uid,
      type: mention.type,
    });
  }

  return out;
}
