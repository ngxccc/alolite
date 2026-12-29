import {
  compareThreadOrder,
  createThreadProjectionContext,
  mergeThreadInto,
  projectThreadWithContext,
  sortThreadsWithPinnedSet,
  trimThreadMessagesToBudget,
} from "@/shared/domain/threads";
import type { TypingEntry } from "@/shared/domain/typing";
import type { Thread } from "@/shared/types/ipc.generated";
import type { ChatStoreState } from "./types";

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

interface MergedThreadsUpdateResult {
  threads: Thread[];
  threadsById: Record<string, Thread>;
  selectedThreadId: string | null;
  activeThreadLost: boolean;
  nextTypingByThread: Record<string, TypingEntry[]> | null;
}

export function computeMergedThreadsUpdate(
  state: Pick<
    ChatStoreState,
    "threads" | "threadsById" | "threadSettings" | "selectedThreadId" | "typingByThread"
  >,
  updates: readonly Thread[],
): MergedThreadsUpdateResult | null {
  const currentSettings = state.threadSettings;
  const projectionCtx = currentSettings ? createThreadProjectionContext(currentSettings) : null;
  const updatedById = new Map<string, Thread>();
  const groupByBareId = new Map<string, Thread>();
  for (const t of state.threads) {
    if (t.is_group) {
      groupByBareId.set(t.id.replace(/^(?:group_|g)/, ""), t);
    }
  }

  for (const incoming of updates) {
    if (!incoming.id || incoming.id === "0") continue;
    const bareGroupId = incoming.is_group ? incoming.id.replace(/^(?:group_|g)/, "") : null;
    const existing =
      updatedById.get(incoming.id) ??
      state.threadsById[incoming.id] ??
      (bareGroupId ? groupByBareId.get(bareGroupId) : undefined);
    const canonicalId = existing?.id ?? incoming.id;
    let merged = existing
      ? mergeThreadInto(
          existing,
          { ...incoming, id: canonicalId },
          currentSettings?.preserve_recalled_messages ?? true,
        )
      : incoming;
    const isWindowActivelyViewed =
      typeof document === "undefined" ||
      (!document.hidden && (typeof document.hasFocus !== "function" || document.hasFocus()));
    if (
      isWindowActivelyViewed &&
      merged.id === state.selectedThreadId &&
      (merged.unread.unread_ids.length > 0 ||
        merged.unread.mention_ids.length > 0 ||
        merged.unread.marked_unread)
    ) {
      merged = {
        ...merged,
        unread: {
          ...merged.unread,
          unread_ids: [],
          mention_ids: [],
          marked_unread: false,
        },
      };
    }
    if (merged.messages.length > 0) {
      const trimmed = trimThreadMessagesToBudget(merged.messages);
      if (trimmed !== merged.messages) {
        merged = { ...merged, messages: trimmed };
      }
    }
    if (projectionCtx) {
      merged = projectThreadWithContext(merged, projectionCtx);
    }
    updatedById.set(canonicalId, merged);
  }

  if (updatedById.size === 0) return null;

  let nextThreads = state.threads.slice();
  const nextById: Record<string, Thread> = { ...state.threadsById };
  const touchedIndices: number[] = [];
  let matchedExisting = 0;

  for (let i = 0; i < nextThreads.length; i += 1) {
    const current = nextThreads[i]!;
    const replacement = updatedById.get(current.id);
    if (replacement) {
      nextThreads[i] = replacement;
      nextById[current.id] = replacement;
      touchedIndices.push(i);
      matchedExisting += 1;
      if (matchedExisting === updatedById.size) break;
    }
  }

  if (matchedExisting < updatedById.size) {
    for (const [id, merged] of updatedById) {
      if (!Object.hasOwn(state.threadsById, id)) {
        touchedIndices.push(nextThreads.length);
        nextThreads.push(merged);
        nextById[id] = merged;
      }
    }
  }

  if (projectionCtx && nextThreads.length > 1) {
    let needsSort = false;
    for (const idx of touchedIndices) {
      const item = nextThreads[idx]!;
      if (idx > 0 && compareThreadOrder(nextThreads[idx - 1]!, item, projectionCtx.pinnedSet) > 0) {
        needsSort = true;
        break;
      }
      if (
        idx + 1 < nextThreads.length &&
        compareThreadOrder(item, nextThreads[idx + 1]!, projectionCtx.pinnedSet) > 0
      ) {
        needsSort = true;
        break;
      }
    }
    if (needsSort) {
      nextThreads = sortThreadsWithPinnedSet(nextThreads, projectionCtx.pinnedSet);
    }
  }

  const nextSelectedThreadId =
    state.selectedThreadId && Object.hasOwn(nextById, state.selectedThreadId)
      ? state.selectedThreadId
      : null;

  const activeThreadLost = nextSelectedThreadId !== state.selectedThreadId;
  let nextTypingByThread: Record<string, TypingEntry[]> | null = null;
  for (const incoming of updates) {
    if (incoming.messages.length === 0) continue;
    const currentTyping = (nextTypingByThread ?? state.typingByThread)[incoming.id];
    if (!currentTyping || currentTyping.length === 0) continue;
    const prevThread = state.threadsById[incoming.id];
    const prevMsgIds = prevThread
      ? new Set(prevThread.messages.map((m) => m.id).filter(Boolean))
      : null;
    const freshIncoming = incoming.messages.filter(
      (m) => !m.is_outgoing && (!prevMsgIds || !m.id || !prevMsgIds.has(m.id)),
    );
    if (freshIncoming.length === 0) continue;
    nextTypingByThread ??= { ...state.typingByThread };
    const incomingSenders = new Set(
      freshIncoming.map((m) => m.sender_id).filter((id): id is string => Boolean(id)),
    );
    if (!incoming.is_group || incomingSenders.size === 0) {
      delete nextTypingByThread[incoming.id];
    } else {
      const remaining = currentTyping.filter((e) => !incomingSenders.has(e.senderId));
      if (remaining.length === 0) {
        delete nextTypingByThread[incoming.id];
      } else {
        nextTypingByThread[incoming.id] = remaining;
      }
    }
  }

  return {
    threads: nextThreads,
    threadsById: nextById,
    selectedThreadId: nextSelectedThreadId,
    activeThreadLost,
    nextTypingByThread,
  };
}
