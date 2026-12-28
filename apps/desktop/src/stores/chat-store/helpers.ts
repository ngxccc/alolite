import type { ChatStoreState } from "../types";
import {
  getNextTypingExpiryMs,
  TYPING_TIMER_BUFFER_MS,
  type TypingEntry,
} from "@/shared/domain/typing";
import type { Thread } from "@/shared/types/ipc.generated";

let typingPruneTimer: ReturnType<typeof setTimeout> | null = null;

export function clearTypingPruneTimer(): void {
  if (typingPruneTimer !== null) {
    clearTimeout(typingPruneTimer);
    typingPruneTimer = null;
  }
}

export function syncTypingPruneTimer(
  typingByThread: Readonly<Record<string, readonly TypingEntry[]>>,
  onExpire: () => void,
): void {
  clearTypingPruneTimer();
  const earliest = getNextTypingExpiryMs(typingByThread);
  if (earliest === null) return;
  const delay = Math.max(0, earliest - Date.now()) + TYPING_TIMER_BUFFER_MS;
  typingPruneTimer = setTimeout(() => {
    typingPruneTimer = null;
    onExpire();
  }, delay);
}

export function hasActiveTypingTimer(): boolean {
  return typingPruneTimer !== null;
}

export function revokeBlobUrl(url: string | undefined): void {
  if (url?.startsWith("blob:")) {
    URL.revokeObjectURL(url);
  }
}

export function buildThreadsIndex(threads: readonly Thread[]): Record<string, Thread> {
  const next: Record<string, Thread> = {};
  for (const thread of threads) {
    next[thread.id] = thread;
  }
  return next;
}

export function syncThreadsIndex(state: Pick<ChatStoreState, "threads" | "threadsById">): void {
  state.threadsById = buildThreadsIndex(state.threads);
}
