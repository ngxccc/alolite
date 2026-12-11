import { getIpcClient } from "@/shared/api/ipc";
import { resolveNewestSeenMessageId } from "@/shared/domain/threads";
import type { AppSettings, Thread } from "@/shared/types/ipc.generated";
import { useChatStore } from "./use-chat-store";
import { useSettingsStore } from "./use-settings-store";

interface SyncThreadReadPointOptions {
  /** Also clear local unread flags in `useChatStore` when unread items exist. */
  clearLocalStore?: boolean;
  /** Treat the thread as having unread items even if local store already cleared them (e.g. post-merge active thread). */
  forceMarkLocal?: boolean;
  /** Send a seen receipt for the newest message even when no local unread badge is present. */
  forceSendSeen?: boolean;
}

/**
 * Single privacy gate for outbound seen receipts (`sendSeen`).
 */
export function isSeenStatusBlocked(settings: AppSettings | null): boolean {
  return (settings?.block_seen ?? false) || settings?.show_seen_status === false;
}

/**
 * Advances a Thread's Read point through one unified seam:
 * - marks the thread read locally in `CoreEngine` when unread items or `marked_unread` exist,
 * - optionally clears local unread badges in `useChatStore`, and
 * - dispatches `sendSeen` only when neither `block_seen` nor `show_seen_status === false` is active.
 */
export function syncThreadReadPoint(
  thread: Thread,
  options: SyncThreadReadPointOptions = {},
): void {
  const hasUnread =
    options.forceMarkLocal === true ||
    thread.unread.unread_ids.length > 0 ||
    thread.unread.marked_unread;
  const client = getIpcClient();

  if (hasUnread) {
    void client.markThreadReadLocal(thread.id);
    if (options.clearLocalStore) {
      useChatStore.getState().markThreadRead(thread.id);
    }
  }

  if (!hasUnread && !options.forceSendSeen) {
    return;
  }

  if (isSeenStatusBlocked(useSettingsStore.getState().settings)) {
    return;
  }

  const newestSeenId = resolveNewestSeenMessageId(thread);
  if (newestSeenId) {
    void client.sendSeen(thread.id, thread.is_group, newestSeenId);
  }
}

/**
 * Marks every unread Thread as read locally and advances its Read point under the same privacy gate.
 */
export function markAllThreadsRead(): void {
  const threads = useChatStore.getState().threads;
  for (const thread of threads) {
    if (thread.unread.unread_ids.length > 0 || thread.unread.marked_unread) {
      syncThreadReadPoint(thread, { clearLocalStore: true });
    }
  }
}
