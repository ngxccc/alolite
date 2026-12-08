import {
  formatThreadMessagePreview,
  isOaMessage,
  isRecalledMessage,
} from "@/shared/domain/messages";
import type { AppSettings, Thread } from "@/shared/types/ipc.generated";
import { matchesVnQuery, normalizeTsMs } from "@/shared/utils/text";
import type { InboxTab, ThreadPresentationSettings, ThreadProjectionContext } from "./types";

export function resolveThreadMuteState(
  threadId: string,
  settings: Pick<AppSettings, "muted_threads">,
  nowUnix = Math.floor(Date.now() / 1000),
): { muted: boolean; muted_until: number | null } {
  const until = settings.muted_threads[threadId];
  if (until === -1 || (typeof until === "number" && until > nowUnix)) {
    return { muted: true, muted_until: until > 0 ? until : null };
  }
  return { muted: false, muted_until: null };
}

export function isThreadMuted(
  thread: Thread,
  settings: Pick<AppSettings, "muted_threads">,
  nowUnix = Math.floor(Date.now() / 1000),
): boolean {
  if (resolveThreadMuteState(thread.id, settings, nowUnix).muted) return true;
  if (thread.unread.muted) {
    return thread.unread.muted_until == null || thread.unread.muted_until > nowUnix;
  }
  return thread.presentation.muted;
}

export function threadUnreadCount(thread: Thread): number {
  return thread.unread.unread_ids.length;
}

export function threadMemberCount(thread: Thread): number {
  const reported = thread.presentation.member_count;
  return reported != null && reported > 0 ? reported : thread.presentation.members.length;
}

export function threadLastActivityTs(thread: Thread): number {
  const lastMsg = thread.messages.at(-1);
  return Math.max(
    normalizeTsMs(thread.presentation.last_message_ts),
    normalizeTsMs(lastMsg?.ts ?? 0),
  );
}

export function isThreadPinned(
  thread: Thread,
  settings: Pick<AppSettings, "pinned_threads"> | null,
): boolean {
  if (settings) {
    return settings.pinned_threads.includes(thread.id);
  }
  return thread.presentation.pinned;
}

export function compareThreadOrder(a: Thread, b: Thread, pinnedSet: ReadonlySet<string>): number {
  const aPinned = pinnedSet.has(a.id) ? 1 : 0;
  const bPinned = pinnedSet.has(b.id) ? 1 : 0;
  if (aPinned !== bPinned) return bPinned - aPinned;
  return threadLastActivityTs(b) - threadLastActivityTs(a);
}

export function sortThreadsWithPinnedSet(
  threads: readonly Thread[],
  pinnedSet: ReadonlySet<string>,
): Thread[] {
  const len = threads.length;
  if (len <= 1) return [...threads];

  let prevPinned = pinnedSet.has(threads[0]!.id) ? 1 : 0;
  let prevTs = threadLastActivityTs(threads[0]!);
  let alreadySorted = true;
  const keys: { thread: Thread; pinned: number; ts: number }[] = [
    { thread: threads[0]!, pinned: prevPinned, ts: prevTs },
  ];

  for (let i = 1; i < len; i += 1) {
    const thread = threads[i]!;
    const pinned = pinnedSet.has(thread.id) ? 1 : 0;
    const ts = threadLastActivityTs(thread);
    keys.push({ thread, pinned, ts });
    if (alreadySorted && (pinned > prevPinned || (pinned === prevPinned && ts > prevTs))) {
      alreadySorted = false;
    }
    prevPinned = pinned;
    prevTs = ts;
  }

  if (alreadySorted) {
    return [...threads];
  }

  keys.sort((a, b) => (a.pinned !== b.pinned ? b.pinned - a.pinned : b.ts - a.ts));
  return keys.map((entry) => entry.thread);
}

export function sortThreads(
  threads: readonly Thread[],
  settings: Pick<AppSettings, "pinned_threads">,
): Thread[] {
  return sortThreadsWithPinnedSet(threads, new Set(settings.pinned_threads));
}

export function createThreadProjectionContext(
  settings: ThreadPresentationSettings,
  nowUnix = Math.floor(Date.now() / 1000),
): ThreadProjectionContext {
  return {
    pinnedSet: new Set(settings.pinned_threads),
    hiddenSet: new Set(settings.hidden_threads),
    archivedSet: new Set(settings.archived_threads),
    settings,
    preserveRecalledMessages: settings.preserve_recalled_messages ?? true,
    nowUnix,
  };
}

function projectThreadWithSets(
  thread: Thread,
  pinnedSet: ReadonlySet<string>,
  hiddenSet: ReadonlySet<string>,
  archivedSet: ReadonlySet<string>,
  settings: Pick<AppSettings, "muted_threads">,
  nowUnix: number,
  preserveRecalledMessages = false,
): Thread {
  const nextPinned = pinnedSet.has(thread.id);
  const nextHidden = hiddenSet.has(thread.id);
  const nextArchived = !nextHidden && archivedSet.has(thread.id);
  const muteState = resolveThreadMuteState(thread.id, settings, nowUnix);
  const newest = thread.messages.at(-1);
  const nextPreview =
    newest && isRecalledMessage(newest)
      ? formatThreadMessagePreview(newest, preserveRecalledMessages)
      : thread.preview;
  if (
    thread.presentation.pinned === nextPinned &&
    thread.presentation.hidden === nextHidden &&
    thread.presentation.archived === nextArchived &&
    thread.presentation.muted === muteState.muted &&
    thread.unread.muted === muteState.muted &&
    thread.unread.muted_until === muteState.muted_until &&
    thread.preview === nextPreview
  ) {
    return thread;
  }
  return {
    ...thread,
    preview: nextPreview,
    presentation: {
      ...thread.presentation,
      pinned: nextPinned,
      hidden: nextHidden,
      archived: nextArchived,
      muted: muteState.muted,
    },
    unread: {
      ...thread.unread,
      muted: muteState.muted,
      muted_until: muteState.muted_until,
    },
  };
}

export function projectThreadWithContext(thread: Thread, ctx: ThreadProjectionContext): Thread {
  return projectThreadWithSets(
    thread,
    ctx.pinnedSet,
    ctx.hiddenSet,
    ctx.archivedSet,
    ctx.settings,
    ctx.nowUnix,
    ctx.preserveRecalledMessages,
  );
}

export function projectThreadsWithSettings(
  threads: readonly Thread[],
  settings: ThreadPresentationSettings,
  nowUnix = Math.floor(Date.now() / 1000),
): Thread[] {
  const ctx = createThreadProjectionContext(settings, nowUnix);
  const projected = threads.map((t) => projectThreadWithContext(t, ctx));
  return sortThreadsWithPinnedSet(projected, ctx.pinnedSet);
}

const CLOUD_THREAD_MARKER = "Cloud của tôi";

export function isCloudThread(thread: Pick<Thread, "name">): boolean {
  return thread.name.includes(CLOUD_THREAD_MARKER);
}

export function isThreadHidden(
  thread: Pick<Thread, "id" | "presentation">,
  settings: Pick<AppSettings, "hidden_threads"> | null,
): boolean {
  return Boolean(settings?.hidden_threads.includes(thread.id)) || thread.presentation.hidden;
}

export function isThreadArchived(
  thread: Pick<Thread, "id" | "presentation">,
  settings: Pick<AppSettings, "hidden_threads" | "archived_threads"> | null,
): boolean {
  if (isThreadHidden(thread, settings)) {
    return false;
  }
  if (settings) {
    return settings.archived_threads.includes(thread.id);
  }
  return thread.presentation.archived;
}

export function countUnreadByInboxTab(
  threads: readonly Thread[],
  settings: Pick<AppSettings, "hidden_threads" | "archived_threads"> | null,
): { priorityUnread: number; otherUnread: number } {
  let priorityUnread = 0;
  let otherUnread = 0;
  for (const t of threads) {
    if (isThreadHidden(t, settings)) continue;
    const count = threadUnreadCount(t);
    if (count === 0) continue;
    if (isThreadArchived(t, settings)) {
      otherUnread += count;
    } else {
      priorityUnread += count;
    }
  }
  return { priorityUnread, otherUnread };
}

export function filterVisibleThreads(
  orderedThreads: readonly Thread[],
  settings: Pick<
    AppSettings,
    "hidden_threads" | "archived_threads" | "archived_chat_status"
  > | null,
  threadFilter: "all" | "direct" | "groups",
  unreadOnly: boolean,
  searchQuery: string,
  showHiddenThreads = false,
  labelThreadIds: ReadonlySet<string> | null = null,
  inboxTab: InboxTab | null = null,
): Thread[] {
  const hiddenSet = new Set(settings?.hidden_threads ?? []);
  const archivedSet = new Set(settings?.archived_threads ?? []);
  const splitInbox = Boolean(settings?.archived_chat_status) && inboxTab !== null;
  const trimmedQuery = searchQuery.trim();

  return orderedThreads.filter((t) => {
    const isHidden = hiddenSet.has(t.id) || t.presentation.hidden;
    if (showHiddenThreads) {
      return isHidden;
    }
    if (isHidden) return false;
    if (splitInbox) {
      const archived = settings ? archivedSet.has(t.id) : t.presentation.archived;
      if (inboxTab === "other" && !archived) return false;
      if (inboxTab === "priority" && archived) return false;
    }
    if (threadFilter === "direct" && t.is_group) return false;
    if (threadFilter === "groups" && !t.is_group) return false;
    if (labelThreadIds !== null && !labelThreadIds.has(t.id)) return false;
    if (unreadOnly) {
      const unread = threadUnreadCount(t);
      if (unread === 0 && !t.unread.marked_unread) return false;
    }
    if (!trimmedQuery) return true;
    return (
      matchesVnQuery(t.name, searchQuery) ||
      matchesVnQuery(t.preview, searchQuery) ||
      t.messages.some((m) => !isOaMessage(m) && matchesVnQuery(m.text, searchQuery))
    );
  });
}
