import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";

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

export type MentionThreadContext = Pick<Thread, "is_group" | "name" | "presentation" | "messages">;

interface MentionRange {
  readonly start: number;
  readonly end: number;
  readonly uid?: string;
}

const NUMERIC_UID_REGEX = /^\d{6,}$/;
const FALLBACK_ALL_REGEX = /(^|[\s([{"'“‘])(@all)(?=$|[\s.,!?;:)\]}"'”’])/gi;
const IGNORED_SENDER_NAMES = new Set(["tôi", "bạn", "thành viên"]);
const FALLBACK_REGEX_CACHE_LIMIT = 64;
const fallbackRegexCache = new Map<string, RegExp>();

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function toUnknownArray(value: unknown): readonly unknown[] | null {
  if (!Array.isArray(value)) return null;
  return value as readonly unknown[];
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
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
    for (const key of ["mentions", "mentionInfo", "mentionsList"] as const) {
      const candidate = parseRawMentionArray(fields[key]);
      if (candidate && candidate.length > 0) {
        return candidate;
      }
    }
  }

  if (isRecord(msg.history_source)) {
    if (isRecord(msg.history_source.meta)) {
      const fromMeta = parseRawMentionArray(msg.history_source.meta.mentionsList);
      if (fromMeta && fromMeta.length > 0) {
        return fromMeta;
      }
    }
    const fromHistory = parseRawMentionArray(msg.history_source.mentions);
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

export function collectThreadMentionNames(
  thread: MentionThreadContext,
  currentUserName?: string | null,
): readonly string[] {
  const deduped = new Map<string, string>();

  const register = (raw?: string | null): void => {
    if (!raw) return;
    const normalized = raw.normalize("NFC").trim();
    if (!normalized || NUMERIC_UID_REGEX.test(normalized)) return;
    const key = normalized.toLocaleLowerCase("vi");
    if (IGNORED_SENDER_NAMES.has(key) || key === "all") return;
    if (!deduped.has(key)) {
      deduped.set(key, normalized);
    }
  };

  for (const member of thread.presentation.members) {
    register(member.name);
  }
  for (const message of thread.messages) {
    register(message.sender);
  }
  if (!thread.is_group) {
    register(thread.name);
  }
  register(currentUserName);

  return [...deduped.values()].sort((a, b) => b.length - a.length);
}

function buildFallbackRegex(mentionNames?: readonly string[]): RegExp {
  if (!mentionNames || mentionNames.length === 0) {
    return FALLBACK_ALL_REGEX;
  }

  const cacheKey = mentionNames.join("\0");
  const cached = fallbackRegexCache.get(cacheKey);
  if (cached) {
    // Refresh insertion order for bounded LRU eviction.
    fallbackRegexCache.delete(cacheKey);
    fallbackRegexCache.set(cacheKey, cached);
    return cached;
  }

  const tokens = new Map<string, string>([["@all", "@all"]]);
  for (const rawName of mentionNames) {
    const trimmed = rawName.trim();
    if (!trimmed) continue;
    const token = `@${trimmed}`;
    const key = token.toLocaleLowerCase("vi");
    if (!tokens.has(key)) {
      tokens.set(key, token);
    }
  }

  const compiled =
    tokens.size === 1
      ? FALLBACK_ALL_REGEX
      : new RegExp(
          `(^|[\\s([{"'“‘])(${[...tokens.values()]
            .sort((a, b) => b.length - a.length)
            .map(escapeRegExp)
            .join("|")})(?=$|[\\s.,!?;:)\\]}"'”’])`,
          "gi",
        );

  if (fallbackRegexCache.size >= FALLBACK_REGEX_CACHE_LIMIT) {
    const oldestKey = fallbackRegexCache.keys().next().value;
    if (oldestKey !== undefined) {
      fallbackRegexCache.delete(oldestKey);
    }
  }
  fallbackRegexCache.set(cacheKey, compiled);
  return compiled;
}

function appendFallbackMentionSegments(
  text: string,
  fallbackRegex: RegExp,
  out: MessageTextSegment[],
): void {
  if (!text) return;
  if (!text.includes("@")) {
    out.push({ kind: "text", text });
    return;
  }

  fallbackRegex.lastIndex = 0;
  let cursor = 0;
  let match = fallbackRegex.exec(text);

  while (match !== null) {
    const prefix = match[1] ?? "";
    const token = match[2] ?? "";
    const tokenStart = match.index + prefix.length;
    const tokenEnd = tokenStart + token.length;

    if (tokenStart > cursor) {
      out.push({ kind: "text", text: text.slice(cursor, tokenStart) });
    }
    const matchedText = text.slice(tokenStart, tokenEnd);
    const isAll = matchedText.toLowerCase() === "@all";
    out.push({
      kind: "mention",
      text: matchedText,
      uid: isAll ? MENTION_ALL_ID : undefined,
      isAll,
    });
    cursor = tokenEnd;
    match = fallbackRegex.exec(text);
  }

  if (cursor < text.length) {
    out.push({ kind: "text", text: text.slice(cursor) });
  }
}

export function parseMessageMentions(
  msg: MentionSourceMessage,
  mentionNames?: readonly string[],
): readonly MessageTextSegment[] {
  const { text } = msg;
  if (!text) return [];

  const rawMentions = collectRawMentions(msg);
  const ranges =
    rawMentions.length > 0 ? normalizeRanges(extractStructuredRanges(text, rawMentions)) : [];

  if (ranges.length === 0) {
    if (!text.includes("@")) {
      return [{ kind: "text", text }];
    }
    const fallback: MessageTextSegment[] = [];
    appendFallbackMentionSegments(text, buildFallbackRegex(mentionNames), fallback);
    return fallback;
  }

  let fallbackRegex: RegExp | null = null;
  const getFallbackRegex = (): RegExp => {
    fallbackRegex ??= buildFallbackRegex(mentionNames);
    return fallbackRegex;
  };

  const segments: MessageTextSegment[] = [];
  let cursor = 0;

  for (const range of ranges) {
    if (range.start > cursor) {
      const slice = text.slice(cursor, range.start);
      if (slice.includes("@")) {
        appendFallbackMentionSegments(slice, getFallbackRegex(), segments);
      } else {
        segments.push({ kind: "text", text: slice });
      }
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
    const tail = text.slice(cursor);
    if (tail.includes("@")) {
      appendFallbackMentionSegments(tail, getFallbackRegex(), segments);
    } else {
      segments.push({ kind: "text", text: tail });
    }
  }

  return segments;
}
