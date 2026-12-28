/**
 * Pure filtering, key generation, and clear-state helpers for the Recalled Messages log drawer (#368).
 */

import { isRecalledMessage, resolveMessageDomKey } from "@/shared/domain/messages";
import type { ChatMessage, Thread } from "@/shared/types/ipc.generated";

const DISMISSED_STORAGE_KEY = "alolite.recalledLog.dismissedKeys";

export function recalledEntryKey(threadId: string, msg: ChatMessage, index: number): string {
  return `${threadId}::${resolveMessageDomKey(msg, index)}`;
}

const IMAGE_URL_RE = /\.(png|jpe?g|webp|gif)(\?.*)?$/i;

export function resolveRecalledMediaUrl(msg: ChatMessage): string | null {
  if (typeof msg.link_thumb === "string" && msg.link_thumb.trim().length > 0) {
    return msg.link_thumb.trim();
  }
  if (typeof msg.link_url === "string") {
    const trimmed = msg.link_url.trim();
    if (trimmed.length > 0 && IMAGE_URL_RE.test(trimmed)) {
      return trimmed;
    }
  }
  return null;
}

export function collectRecalledMessages(
  threads: readonly Thread[],
  options?: { threadId?: string; dismissedKeys?: ReadonlySet<string> },
) {
  const entries: {
    key: string;
    threadId: string;
    threadName: string;
    isGroup: boolean;
    msg: ChatMessage;
    mediaUrl: string | null;
  }[] = [];

  for (const thread of threads) {
    if (options?.threadId && thread.id !== options.threadId) {
      continue;
    }
    for (let i = 0; i < thread.messages.length; i += 1) {
      const msg = thread.messages[i];
      if (!msg || !isRecalledMessage(msg)) {
        continue;
      }
      const key = recalledEntryKey(thread.id, msg, i);
      if (options?.dismissedKeys?.has(key)) {
        continue;
      }
      entries.push({
        key,
        threadId: thread.id,
        threadName: thread.name || thread.id,
        isGroup: thread.is_group,
        msg,
        mediaUrl: resolveRecalledMediaUrl(msg),
      });
    }
  }

  entries.sort((a, b) => (b.msg.ts || 0) - (a.msg.ts || 0));
  return entries;
}

export function loadDismissedRecalledKeys(): Set<string> {
  try {
    if (typeof window === "undefined") return new Set();
    const raw = window.localStorage.getItem(DISMISSED_STORAGE_KEY);
    if (!raw) return new Set();
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((item): item is string => typeof item === "string"));
  } catch {
    return new Set();
  }
}

export function saveDismissedRecalledKeys(keys: ReadonlySet<string>): void {
  try {
    if (typeof window !== "undefined") {
      window.localStorage.setItem(DISMISSED_STORAGE_KEY, JSON.stringify([...keys]));
    }
  } catch {
    // Ignore storage quota or sandbox errors; caller retains in-memory state.
  }
}

export function mergeClearedKeys(
  existing: ReadonlySet<string>,
  keysToClear: readonly string[],
): Set<string> {
  const next = new Set(existing);
  for (const key of keysToClear) {
    next.add(key);
  }
  return next;
}
