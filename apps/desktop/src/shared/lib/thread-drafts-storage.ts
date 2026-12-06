import {
  isDraftEmpty,
  type ThreadDraft,
  type ThreadDraftMention,
} from "@/shared/domain/thread-drafts";
import type { ChatMessage } from "@/shared/types/ipc.generated";

const STORAGE_KEY_PREFIX = "alolite.threadDrafts.";

export function threadDraftsStorageKey(uin: string): string {
  return `${STORAGE_KEY_PREFIX}${uin}`;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isValidPendingMention(value: unknown): value is ThreadDraftMention {
  if (!isPlainObject(value)) return false;
  return (
    typeof value.uid === "string" &&
    typeof value.label === "string" &&
    typeof value.start === "number" &&
    Number.isFinite(value.start) &&
    typeof value.end === "number" &&
    Number.isFinite(value.end) &&
    (value.type === 0 || value.type === 1)
  );
}

function isValidReplyMessage(value: unknown): value is ChatMessage {
  if (!isPlainObject(value)) return false;
  return typeof value.id === "string" && typeof value.text === "string";
}

function parseThreadDraft(value: unknown): ThreadDraft | null {
  if (!isPlainObject(value)) return null;
  if (typeof value.text !== "string") return null;

  const replyTo =
    value.replyTo === null || value.replyTo === undefined
      ? null
      : isValidReplyMessage(value.replyTo) && !value.replyTo.is_recalled
        ? value.replyTo
        : null;

  const replyToId =
    typeof value.replyToId === "string" && value.replyToId.length > 0 && replyTo
      ? value.replyToId
      : (replyTo?.id ?? null);

  const rawMentions = Array.isArray(value.pendingMentions) ? value.pendingMentions : [];
  const pendingMentions = rawMentions.filter(isValidPendingMention);

  const updatedAt =
    typeof value.updatedAt === "number" && Number.isFinite(value.updatedAt) ? value.updatedAt : 0;

  const draft: ThreadDraft = {
    text: value.text,
    replyToId,
    replyTo,
    pendingMentions,
    updatedAt,
  };

  return isDraftEmpty(draft) ? null : draft;
}

export function readThreadDrafts(
  uin: string | null | undefined,
): Record<string, ThreadDraft | undefined> {
  const cleanUin = uin?.trim() ?? "";
  if (!cleanUin || typeof window === "undefined") {
    return {};
  }
  try {
    const raw = window.localStorage.getItem(threadDraftsStorageKey(cleanUin));
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!isPlainObject(parsed)) return {};
    const out: Record<string, ThreadDraft | undefined> = {};
    for (const [threadId, entry] of Object.entries(parsed)) {
      if (!threadId) continue;
      const valid = parseThreadDraft(entry);
      if (valid) {
        out[threadId] = valid;
      }
    }
    return out;
  } catch {
    return {};
  }
}

export function writeThreadDrafts(
  uin: string | null | undefined,
  drafts: Record<string, ThreadDraft | undefined>,
): void {
  const cleanUin = uin?.trim() ?? "";
  if (!cleanUin || typeof window === "undefined") {
    return;
  }
  try {
    const compact: Record<string, ThreadDraft> = {};
    for (const [threadId, entry] of Object.entries(drafts)) {
      if (threadId && entry && !isDraftEmpty(entry)) {
        compact[threadId] = entry;
      }
    }
    const key = threadDraftsStorageKey(cleanUin);
    if (Object.keys(compact).length === 0) {
      window.localStorage.removeItem(key);
    } else {
      window.localStorage.setItem(key, JSON.stringify(compact));
    }
  } catch {
    // Ignore storage quota or restricted WebView storage errors.
  }
}
