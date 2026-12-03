import type { ChatMessage } from "@/shared/types/ipc.generated";

export const MENTION_ALL_ID = "-1";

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

interface MentionRange {
  readonly start: number;
  readonly end: number;
  readonly uid?: string;
}

const FALLBACK_ALL_REGEX = /(^|[\s([{"'“‘])(@all)(?=$|[\s.,!?;:)\]}"'”’])/gi;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function toUnknownArray(value: unknown): readonly unknown[] | null {
  if (!Array.isArray(value)) return null;
  const items: unknown[] = [];
  for (const item of value) {
    items.push(item);
  }
  return items;
}

function parseNonNegativeInt(value: unknown): number | null {
  if (typeof value === "number") {
    return Number.isInteger(value) && value >= 0 ? value : null;
  }
  if (typeof value === "string" && /^\d+$/.test(value.trim())) {
    const parsed = Number.parseInt(value.trim(), 10);
    return Number.isSafeInteger(parsed) ? parsed : null;
  }
  return null;
}

function parsePositiveInt(value: unknown): number | null {
  const parsed = parseNonNegativeInt(value);
  return parsed !== null && parsed > 0 ? parsed : null;
}

function parseUid(value: unknown): string | undefined {
  if (typeof value === "string") {
    const trimmed = value.trim();
    return trimmed.length > 0 ? trimmed : undefined;
  }
  if (typeof value === "number" && Number.isFinite(value)) {
    return String(value);
  }
  return undefined;
}

function parseRawMentionArray(raw: unknown): readonly unknown[] | null {
  const direct = toUnknownArray(raw);
  if (direct !== null) {
    return direct;
  }
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    try {
      const parsed: unknown = JSON.parse(trimmed);
      return toUnknownArray(parsed);
    } catch {
      return null;
    }
  }
  return null;
}

function collectRawMentions(msg: MentionSourceMessage): readonly unknown[] {
  const fields = msg.wire_ref?.fields;
  if (isRecord(fields)) {
    const fromMentions = parseRawMentionArray(fields.mentions);
    if (fromMentions && fromMentions.length > 0) {
      return fromMentions;
    }
    const fromMentionInfo = parseRawMentionArray(fields.mentionInfo);
    if (fromMentionInfo && fromMentionInfo.length > 0) {
      return fromMentionInfo;
    }
  }

  if (isRecord(msg.history_source) && isRecord(msg.history_source.meta)) {
    const fromHistory = parseRawMentionArray(msg.history_source.meta.mentionsList);
    if (fromHistory && fromHistory.length > 0) {
      return fromHistory;
    }
  }

  return [];
}

function extractStructuredRanges(text: string, rawMentions: readonly unknown[]): MentionRange[] {
  const ranges: MentionRange[] = [];

  for (const item of rawMentions) {
    if (!isRecord(item)) continue;
    const pos = parseNonNegativeInt(item.pos);
    const len = parsePositiveInt(item.len);
    if (pos === null || len === null || pos >= text.length) continue;

    const end = Math.min(pos + len, text.length);
    if (end <= pos) continue;

    ranges.push({
      start: pos,
      end,
      uid: parseUid(item.uid),
    });
  }

  return ranges;
}

function normalizeRanges(ranges: readonly MentionRange[]): MentionRange[] {
  if (ranges.length <= 1) return [...ranges];

  const sorted = [...ranges].sort((a, b) => a.start - b.start || b.end - a.end);
  const nonOverlapping: MentionRange[] = [];
  let cursor = 0;

  for (const range of sorted) {
    if (range.start < cursor) continue;
    nonOverlapping.push(range);
    cursor = range.end;
  }

  return nonOverlapping;
}

function appendFallbackAllSegments(text: string, out: MessageTextSegment[]): void {
  if (!text) return;

  FALLBACK_ALL_REGEX.lastIndex = 0;
  let cursor = 0;
  let match = FALLBACK_ALL_REGEX.exec(text);

  while (match !== null) {
    const prefix = match[1] ?? "";
    const token = match[2] ?? "";
    const tokenStart = match.index + prefix.length;
    const tokenEnd = tokenStart + token.length;

    if (tokenStart > cursor) {
      out.push({ kind: "text", text: text.slice(cursor, tokenStart) });
    }
    out.push({
      kind: "mention",
      text: text.slice(tokenStart, tokenEnd),
      uid: MENTION_ALL_ID,
      isAll: true,
    });
    cursor = tokenEnd;
    match = FALLBACK_ALL_REGEX.exec(text);
  }

  if (cursor < text.length) {
    out.push({ kind: "text", text: text.slice(cursor) });
  }
}

export function parseMessageMentions(msg: MentionSourceMessage): readonly MessageTextSegment[] {
  const { text } = msg;
  if (!text) return [];

  const rawMentions = collectRawMentions(msg);
  const ranges = normalizeRanges(extractStructuredRanges(text, rawMentions));

  if (ranges.length === 0) {
    const fallback: MessageTextSegment[] = [];
    appendFallbackAllSegments(text, fallback);
    return fallback;
  }

  const segments: MessageTextSegment[] = [];
  let cursor = 0;

  for (const range of ranges) {
    if (range.start > cursor) {
      appendFallbackAllSegments(text.slice(cursor, range.start), segments);
    }
    const mentionText = text.slice(range.start, range.end);
    segments.push({
      kind: "mention",
      text: mentionText,
      uid: range.uid,
      isAll: range.uid === MENTION_ALL_ID || mentionText.toLowerCase() === "@all",
    });
    cursor = range.end;
  }

  if (cursor < text.length) {
    appendFallbackAllSegments(text.slice(cursor), segments);
  }

  return segments;
}
