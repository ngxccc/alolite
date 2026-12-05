import type { AppSettings, ChatMessage, Thread } from "@/shared/types/ipc.generated";
import { matchesVnQuery, normalizeTsMs } from "@/shared/utils/text";

export type ThreadPresentationSettings = Pick<
  AppSettings,
  "pinned_threads" | "hidden_threads" | "muted_threads"
>;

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

export function sortThreads(
  threads: readonly Thread[],
  settings: Pick<AppSettings, "pinned_threads">,
): Thread[] {
  const pinnedSet = new Set(settings.pinned_threads);
  return [...threads].sort((a, b) => {
    const aPinned = pinnedSet.has(a.id) ? 1 : 0;
    const bPinned = pinnedSet.has(b.id) ? 1 : 0;
    if (aPinned !== bPinned) return bPinned - aPinned;
    return threadLastActivityTs(b) - threadLastActivityTs(a);
  });
}

function projectThreadWithSets(
  thread: Thread,
  pinnedSet: ReadonlySet<string>,
  hiddenSet: ReadonlySet<string>,
  settings: Pick<AppSettings, "muted_threads">,
  nowUnix: number,
): Thread {
  const nextPinned = pinnedSet.has(thread.id);
  const nextHidden = hiddenSet.has(thread.id);
  const muteState = resolveThreadMuteState(thread.id, settings, nowUnix);
  if (
    thread.presentation.pinned === nextPinned &&
    thread.presentation.hidden === nextHidden &&
    thread.presentation.muted === muteState.muted &&
    thread.unread.muted === muteState.muted &&
    thread.unread.muted_until === muteState.muted_until
  ) {
    return thread;
  }
  return {
    ...thread,
    presentation: {
      ...thread.presentation,
      pinned: nextPinned,
      hidden: nextHidden,
      muted: muteState.muted,
    },
    unread: {
      ...thread.unread,
      muted: muteState.muted,
      muted_until: muteState.muted_until,
    },
  };
}

export function projectThreadWithSettings(
  thread: Thread,
  settings: ThreadPresentationSettings,
  nowUnix = Math.floor(Date.now() / 1000),
): Thread {
  return projectThreadWithSets(
    thread,
    new Set(settings.pinned_threads),
    new Set(settings.hidden_threads),
    settings,
    nowUnix,
  );
}

export function projectThreadsWithSettings(
  threads: readonly Thread[],
  settings: ThreadPresentationSettings,
  nowUnix = Math.floor(Date.now() / 1000),
): Thread[] {
  const pinnedSet = new Set(settings.pinned_threads);
  const hiddenSet = new Set(settings.hidden_threads);
  const projected = threads.map((t) =>
    projectThreadWithSets(t, pinnedSet, hiddenSet, settings, nowUnix),
  );
  return sortThreads(projected, settings);
}

export function deleteMessageFromThread(
  thread: Thread,
  msgId: string | null | undefined,
  ts: number,
): Thread {
  const before = thread.messages.length;
  const messages = thread.messages.filter(
    (m) => !((msgId && m.id === msgId) || (!msgId && m.ts === ts)),
  );
  const unread = msgId
    ? {
        ...thread.unread,
        unread_ids: thread.unread.unread_ids.filter((id) => id !== msgId),
        mention_ids: thread.unread.mention_ids.filter((id) => id !== msgId),
      }
    : thread.unread;

  const removed = messages.length !== before;
  let newest: ChatMessage | undefined;
  let newestTs = -1;
  for (const m of messages) {
    const tsMs = normalizeTsMs(m.ts);
    if (!newest || tsMs >= newestTs) {
      newest = m;
      newestTs = tsMs;
    }
  }

  const summaryStale =
    (Boolean(msgId) && thread.presentation.last_message_id === msgId) ||
    (removed &&
      (!newest ||
        newest.id !== thread.presentation.last_message_id ||
        newest.ts !== thread.presentation.last_message_ts));

  if (!summaryStale) {
    return {
      ...thread,
      messages,
      unread,
    };
  }

  if (newest) {
    return {
      ...thread,
      messages,
      unread,
      preview: newest.text.replace(/\n/g, " "),
      time: newest.time,
      presentation: {
        ...thread.presentation,
        last_message_ts: newest.ts,
        last_message_id: newest.id,
        last_sender: newest.sender,
        last_sender_id: newest.sender_id ?? "",
        last_outgoing: newest.is_outgoing,
      },
    };
  }

  return {
    ...thread,
    messages,
    unread,
    preview: "",
    time: "",
    presentation: {
      ...thread.presentation,
      last_message_ts: 0,
      last_message_id: "",
      last_sender: "",
      last_sender_id: "",
      last_outgoing: false,
    },
  };
}

export function reconcileSentMessage(thread: Thread, msg: ChatMessage): Thread {
  const existingIdx = thread.messages.findIndex(
    (m) =>
      (msg.client_message_id && m.client_message_id === msg.client_message_id) ||
      (msg.id && m.id === msg.id),
  );
  const messages = [...thread.messages];
  if (existingIdx >= 0) {
    messages[existingIdx] = { ...messages[existingIdx], ...msg };
  } else {
    messages.push(msg);
  }
  messages.sort((a, b) => normalizeTsMs(a.ts) - normalizeTsMs(b.ts));
  return {
    ...thread,
    preview: msg.text || thread.preview,
    time: msg.time || thread.time,
    messages,
    presentation: {
      ...thread.presentation,
      last_message_ts: Math.max(thread.presentation.last_message_ts, msg.ts),
      last_message_id: msg.id || thread.presentation.last_message_id,
      last_sender: msg.sender,
      last_outgoing: msg.is_outgoing,
    },
  };
}

export function compareNumericIds(a: string, b: string): number | null {
  if (!/^\d+$/.test(a) || !/^\d+$/.test(b)) return null;
  const na = a.replace(/^0+/, "") || "0";
  const nb = b.replace(/^0+/, "") || "0";
  if (na.length !== nb.length) return na.length < nb.length ? -1 : 1;
  return na === nb ? 0 : na < nb ? -1 : 1;
}

export function advanceUnreadSeenFromMessages(thread: Thread): void {
  let newest = thread.unread.last_seen_id;
  for (const m of thread.messages) {
    if (!m.id || !/^\d+$/.test(m.id)) continue;
    if (newest == null) {
      newest = m.id;
    } else {
      const cmp = compareNumericIds(m.id, newest);
      if (cmp != null && cmp > 0) {
        newest = m.id;
      }
    }
  }
  thread.unread.last_seen_id = newest;
  thread.unread.unread_ids = [];
  thread.unread.mention_ids = [];
  thread.unread.marked_unread = false;
}

function safeStringList(list: readonly string[] | undefined): readonly string[] {
  return list ?? [];
}

export function mergeUnreadState(
  existing: Thread["unread"],
  incoming: Thread["unread"],
): Thread["unread"] {
  let lastSeen = existing.last_seen_id;
  if (incoming.last_seen_id != null) {
    if (lastSeen == null) {
      lastSeen = incoming.last_seen_id;
    } else {
      const cmp = compareNumericIds(incoming.last_seen_id, lastSeen);
      if (cmp != null && cmp >= 0) {
        lastSeen = incoming.last_seen_id;
      }
    }
  }
  const existingUnread = safeStringList(existing.unread_ids);
  const incomingUnread = safeStringList(incoming.unread_ids);
  const existingMentions = safeStringList(existing.mention_ids);
  const incomingMentions = safeStringList(incoming.mention_ids);
  const combinedUnread = new Set([...existingUnread, ...incomingUnread]);
  const unreadIds = Array.from(combinedUnread).filter((id) => {
    if (lastSeen == null) return true;
    const cmp = compareNumericIds(id, lastSeen);
    return cmp == null || cmp > 0;
  });
  const unreadSet = new Set(unreadIds);
  const mentionIds = Array.from(new Set([...existingMentions, ...incomingMentions])).filter((id) =>
    unreadSet.has(id),
  );

  const incomingHasState =
    incoming.last_seen_id != null ||
    incomingUnread.length > 0 ||
    incoming.marked_unread ||
    incoming.muted;

  return {
    last_seen_id: lastSeen,
    unread_ids: unreadIds,
    mention_ids: mentionIds,
    muted: incomingHasState ? incoming.muted : existing.muted,
    muted_until: incomingHasState ? (incoming.muted_until ?? null) : (existing.muted_until ?? null),
    marked_unread:
      existing.marked_unread || incoming.marked_unread
        ? incoming.marked_unread ||
          (existing.marked_unread &&
            (lastSeen === existing.last_seen_id || incoming.last_seen_id == null))
        : false,
  };
}

export function mergeThreadInto(existing: Thread, incoming: Thread): Thread {
  const seen = new Map<string, ChatMessage>();
  const clientKeyToMapKey = new Map<string, string>();
  for (const m of existing.messages) {
    const key = m.id || m.client_message_id || `${m.ts}:${m.sender}:${m.text}`;
    seen.set(key, m);
    if (m.client_message_id) {
      clientKeyToMapKey.set(m.client_message_id, key);
    }
  }
  for (const m of incoming.messages) {
    const key = m.id || m.client_message_id || `${m.ts}:${m.sender}:${m.text}`;
    let matchedKey = seen.has(key) ? key : undefined;
    if (!matchedKey && m.client_message_id) {
      const byClient = clientKeyToMapKey.get(m.client_message_id);
      if (byClient?.startsWith("out_")) {
        matchedKey = byClient;
      }
    }
    const prev = matchedKey ? seen.get(matchedKey) : undefined;
    if (prev && matchedKey) {
      if (matchedKey !== key) {
        seen.delete(matchedKey);
      }
      const incNonNumeric = Boolean(m.sender) && !/^\d{6,}$/.test(m.sender.trim());
      const replyIncNonNumeric =
        Boolean(m.reply_to_sender) && !/^\d{6,}$/.test(m.reply_to_sender!.trim());
      const resolvedKind = m.kind && m.kind !== "unknown" ? m.kind : prev.kind;
      seen.set(key, {
        ...prev,
        ...m,
        kind: resolvedKind,
        sender: incNonNumeric ? m.sender : prev.sender || m.sender,
        sender_id: m.sender_id ?? prev.sender_id,
        reply_to_sender: replyIncNonNumeric
          ? m.reply_to_sender
          : (prev.reply_to_sender ?? m.reply_to_sender),
      });
    } else {
      seen.set(key, m);
    }
    if (m.client_message_id) {
      clientKeyToMapKey.set(m.client_message_id, key);
    }
  }
  const merged = Array.from(seen.values()).sort(
    (a, b) => normalizeTsMs(a.ts) - normalizeTsMs(b.ts),
  );
  const newest = merged.at(-1);
  const newestTs = newest ? normalizeTsMs(newest.ts) : 0;
  const existingPresTs = normalizeTsMs(existing.presentation.last_message_ts);
  const incomingPresTs = normalizeTsMs(incoming.presentation.last_message_ts);
  const useNewestMsg = Boolean(newest && newestTs >= Math.max(existingPresTs, incomingPresTs));
  const incomingPresNewer = incomingPresTs > existingPresTs;

  const nextPreview = newest?.text
    ? newest.text.replace(/\n/g, " ")
    : incomingPresNewer && incoming.preview
      ? incoming.preview
      : existing.preview || incoming.preview;
  const nextTime =
    newest?.time ||
    (incomingPresNewer && incoming.time ? incoming.time : existing.time || incoming.time);

  return {
    ...existing,
    name: incoming.name || existing.name,
    avatar: incoming.avatar ?? existing.avatar,
    is_group: existing.is_group || incoming.is_group,
    preview: nextPreview,
    time: nextTime,
    messages: merged,
    pinned_messages:
      incoming.pinned_messages.length > 0 ? incoming.pinned_messages : existing.pinned_messages,
    unread: mergeUnreadState(existing.unread, incoming.unread),
    presentation: {
      ...existing.presentation,
      last_message_ts:
        useNewestMsg && newest
          ? newest.ts
          : incomingPresNewer
            ? incoming.presentation.last_message_ts
            : existing.presentation.last_message_ts,
      last_message_id:
        useNewestMsg && newest?.id
          ? newest.id
          : incomingPresNewer
            ? incoming.presentation.last_message_id || existing.presentation.last_message_id
            : existing.presentation.last_message_id || incoming.presentation.last_message_id,
      last_sender:
        useNewestMsg && newest?.sender
          ? newest.sender
          : incomingPresTs >= existingPresTs
            ? incoming.presentation.last_sender || existing.presentation.last_sender
            : existing.presentation.last_sender || incoming.presentation.last_sender,
      last_outgoing:
        useNewestMsg && newest
          ? newest.is_outgoing
          : incomingPresNewer
            ? incoming.presentation.last_outgoing
            : existing.presentation.last_outgoing,
      members:
        incoming.presentation.members.length > 0
          ? incoming.presentation.members
          : existing.presentation.members,
      member_count: incoming.presentation.member_count ?? existing.presentation.member_count,
      pinned: incoming.presentation.pinned,
      muted: existing.presentation.muted || incoming.presentation.muted,
      hidden: existing.presentation.hidden || incoming.presentation.hidden,
    },
  };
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

export function resolveNewestSeenMessageId(thread: Pick<Thread, "messages">): string {
  for (let i = thread.messages.length - 1; i >= 0; i -= 1) {
    const id = thread.messages[i]?.id;
    if (id && /^\d+$/.test(id)) {
      return id;
    }
  }
  return thread.messages.at(-1)?.id ?? "";
}

export function filterVisibleThreads(
  orderedThreads: readonly Thread[],
  settings: Pick<AppSettings, "hidden_threads"> | null,
  threadFilter: "all" | "direct" | "groups",
  unreadOnly: boolean,
  searchQuery: string,
  showHiddenThreads = false,
): Thread[] {
  const hiddenSet = new Set(settings?.hidden_threads ?? []);
  const trimmedQuery = searchQuery.trim();

  return orderedThreads.filter((t) => {
    const isHidden = hiddenSet.has(t.id) || t.presentation.hidden;
    if (showHiddenThreads) {
      return isHidden;
    }
    if (isHidden) return false;
    if (threadFilter === "direct" && t.is_group) return false;
    if (threadFilter === "groups" && !t.is_group) return false;
    if (unreadOnly) {
      const unread = threadUnreadCount(t);
      if (unread === 0 && !t.unread.marked_unread) return false;
    }
    if (!trimmedQuery) return true;
    return (
      matchesVnQuery(t.name, searchQuery) ||
      matchesVnQuery(t.preview, searchQuery) ||
      t.messages.some((m) => matchesVnQuery(m.text, searchQuery))
    );
  });
}
