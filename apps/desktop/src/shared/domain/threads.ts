import {
  formatThreadMessagePreview,
  hasOriginalMessageContent,
  isOaMessage,
  isRecalledMessage,
  RECALLED_PLACEHOLDER,
} from "@/shared/domain/messages";
import { extractPollIdFromMessage } from "@/shared/domain/polls";
import type {
  AppSettings,
  ChatMessage,
  ConversationLabel,
  Thread,
} from "@/shared/types/ipc.generated";
import { matchesVnQuery, normalizeTsMs } from "@/shared/utils/text";

export type InboxTab = "priority" | "other";

export type ThreadPresentationSettings = Pick<
  AppSettings,
  "pinned_threads" | "hidden_threads" | "archived_threads" | "muted_threads"
> &
  Partial<Pick<AppSettings, "preserve_recalled_messages">>;

export interface ThreadProjectionContext {
  readonly pinnedSet: ReadonlySet<string>;
  readonly hiddenSet: ReadonlySet<string>;
  readonly archivedSet: ReadonlySet<string>;
  readonly settings: Pick<AppSettings, "muted_threads">;
  readonly preserveRecalledMessages: boolean;
  readonly nowUnix: number;
}

const DIGITS_ONLY_REGEX = /^\d+$/;
const NUMERIC_SENDER_REGEX = /^\d{6,}$/;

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
    preserveRecalledMessages: settings.preserve_recalled_messages ?? false,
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

export function projectThreadWithSettings(
  thread: Thread,
  settings: ThreadPresentationSettings,
  nowUnix = Math.floor(Date.now() / 1000),
): Thread {
  return projectThreadWithSets(
    thread,
    new Set(settings.pinned_threads),
    new Set(settings.hidden_threads),
    new Set(settings.archived_threads),
    settings,
    nowUnix,
    settings.preserve_recalled_messages ?? false,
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

export function deleteMessageFromThread(
  thread: Thread,
  msgId: string | null | undefined,
  ts: number,
  preserveRecalledMessages = false,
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
      preview: formatThreadMessagePreview(newest, preserveRecalledMessages),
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
  const incomingPollId = extractPollIdFromMessage(msg);
  const incomingIsSyntheticPoll = Boolean(msg.id.startsWith("poll_"));
  const existingIdx = thread.messages.findIndex((m) => {
    if (msg.client_message_id && m.client_message_id === msg.client_message_id) return true;
    if (msg.id && m.id === msg.id) return true;
    if (incomingPollId !== null) {
      const existingPollId = extractPollIdFromMessage(m);
      if (existingPollId === incomingPollId) return true;
    }
    return false;
  });
  const messages = [...thread.messages];
  if (existingIdx >= 0) {
    const existing = messages[existingIdx]!;
    // Preserve an already-arrived server MSG_POLL echo when synthetic PollCreated arrives late.
    if (incomingIsSyntheticPoll && existing.id && !existing.id.startsWith("poll_")) {
      return thread;
    }
    messages[existingIdx] = {
      ...existing,
      ...msg,
      reply_to_id: msg.reply_to_id ?? existing.reply_to_id,
      reply_to_sender: msg.reply_to_sender ?? existing.reply_to_sender,
      reply_to_text: msg.reply_to_text ?? existing.reply_to_text,
    };
  } else {
    messages.push(msg);
  }
  messages.sort((a, b) => normalizeTsMs(a.ts) - normalizeTsMs(b.ts));
  const newestTs = Math.max(
    normalizeTsMs(thread.presentation.last_message_ts),
    normalizeTsMs(msg.ts),
  );
  return {
    ...thread,
    preview: msg.text || thread.preview,
    time: msg.time || thread.time,
    messages,
    presentation: {
      ...thread.presentation,
      last_message_ts: newestTs,
      last_message_id: msg.id || thread.presentation.last_message_id,
      last_sender: msg.sender,
      last_outgoing: msg.is_outgoing,
    },
  };
}

export function compareNumericIds(a: string, b: string): number | null {
  if (!DIGITS_ONLY_REGEX.test(a) || !DIGITS_ONLY_REGEX.test(b)) return null;
  const na = a.replace(/^0+/, "") || "0";
  const nb = b.replace(/^0+/, "") || "0";
  if (na.length !== nb.length) return na.length < nb.length ? -1 : 1;
  return na === nb ? 0 : na < nb ? -1 : 1;
}

export function advanceUnreadSeenFromMessages(thread: Thread): void {
  let newest = thread.unread.last_seen_id;
  for (const m of thread.messages) {
    if (!m.id || !DIGITS_ONLY_REGEX.test(m.id)) continue;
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

  let unreadIds: string[];
  if (existingUnread.length === 0 && incomingUnread.length === 0) {
    unreadIds = [];
  } else {
    const combinedUnread = new Set<string>();
    for (const id of existingUnread) combinedUnread.add(id);
    for (const id of incomingUnread) combinedUnread.add(id);
    unreadIds = [];
    for (const id of combinedUnread) {
      if (lastSeen == null) {
        unreadIds.push(id);
      } else {
        const cmp = compareNumericIds(id, lastSeen);
        if (cmp == null || cmp > 0) {
          unreadIds.push(id);
        }
      }
    }
  }

  let mentionIds: string[];
  if (unreadIds.length === 0 || (existingMentions.length === 0 && incomingMentions.length === 0)) {
    mentionIds = [];
  } else {
    const unreadSet = new Set(unreadIds);
    const seenMentions = new Set<string>();
    mentionIds = [];
    for (const id of existingMentions) {
      if (unreadSet.has(id) && !seenMentions.has(id)) {
        seenMentions.add(id);
        mentionIds.push(id);
      }
    }
    for (const id of incomingMentions) {
      if (unreadSet.has(id) && !seenMentions.has(id)) {
        seenMentions.add(id);
        mentionIds.push(id);
      }
    }
  }

  const incomingHasState =
    incoming.last_seen_id != null ||
    incomingUnread.length > 0 ||
    incoming.marked_unread ||
    incoming.muted;

  let lastSeenReact = existing.last_seen_react_id ?? null;
  if (incoming.last_seen_react_id != null) {
    if (lastSeenReact == null) {
      lastSeenReact = incoming.last_seen_react_id;
    } else {
      const cmp = compareNumericIds(incoming.last_seen_react_id, lastSeenReact);
      if (cmp != null && cmp >= 0) {
        lastSeenReact = incoming.last_seen_react_id;
      }
    }
  }
  let unreadReaction = existing.unread_reaction ?? null;
  if (incoming.unread_reaction != null) {
    const incId = incoming.unread_reaction.reaction_id ?? "";
    const curId = unreadReaction?.reaction_id ?? "";
    const cmpCur = curId ? compareNumericIds(incId, curId) : 1;
    if (cmpCur == null || cmpCur >= 0) {
      unreadReaction = incoming.unread_reaction;
    }
  }
  if (unreadReaction != null && lastSeenReact != null) {
    const cmpSeen = compareNumericIds(unreadReaction.reaction_id ?? "", lastSeenReact);
    if (cmpSeen != null && cmpSeen <= 0) {
      unreadReaction = null;
    }
  }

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
    last_seen_react_id: lastSeenReact,
    unread_reaction: unreadReaction,
  };
}

function mergeMessages(
  existingMessages: readonly ChatMessage[],
  incomingMessages: readonly ChatMessage[],
  preserveRecalledMessages = false,
): ChatMessage[] {
  if (incomingMessages.length === 0) {
    return existingMessages as ChatMessage[];
  }
  if (existingMessages.length === 0) {
    const copy = [...incomingMessages];
    let sorted = true;
    let prevTs = normalizeTsMs(copy[0]!.ts);
    for (let i = 1; i < copy.length; i += 1) {
      const ts = normalizeTsMs(copy[i]!.ts);
      if (ts < prevTs) {
        sorted = false;
        break;
      }
      prevTs = ts;
    }
    if (!sorted) {
      copy.sort((a, b) => normalizeTsMs(a.ts) - normalizeTsMs(b.ts));
    }
    return copy;
  }

  const seen = new Map<string, ChatMessage>();
  const clientKeyToMapKey = new Map<string, string>();
  for (const m of existingMessages) {
    const key = m.id || m.client_message_id || `${m.ts}:${m.sender}:${m.text}`;
    seen.set(key, m);
    if (m.client_message_id) {
      clientKeyToMapKey.set(m.client_message_id, key);
    }
  }
  for (const m of incomingMessages) {
    const key = m.id || m.client_message_id || `${m.ts}:${m.sender}:${m.text}`;
    let matchedKey = seen.has(key) ? key : undefined;
    const incomingIsRecall = isRecalledMessage(m);
    if (!matchedKey && m.client_message_id) {
      const byClient = clientKeyToMapKey.get(m.client_message_id);
      if (byClient && (byClient.startsWith("out_") || incomingIsRecall)) {
        matchedKey = byClient;
      }
    }
    if (!matchedKey && incomingIsRecall && m.id) {
      const byIdAsClient = clientKeyToMapKey.get(m.id);
      if (byIdAsClient) {
        matchedKey = byIdAsClient;
      }
    }
    if (!matchedKey) {
      const incomingPollId = extractPollIdFromMessage(m);
      if (incomingPollId !== null) {
        const syntheticPollKey = `poll_${incomingPollId}`;
        if (seen.has(syntheticPollKey)) {
          matchedKey = syntheticPollKey;
        }
      }
    }
    const prev = matchedKey ? seen.get(matchedKey) : undefined;
    let storedKey = key;
    if (prev && matchedKey) {
      const targetKey = incomingIsRecall && prev.id ? matchedKey : key;
      storedKey = targetKey;
      if (matchedKey !== targetKey) {
        seen.delete(matchedKey);
      }
      const incNonNumeric = Boolean(m.sender) && !NUMERIC_SENDER_REGEX.test(m.sender.trim());
      const replyIncNonNumeric =
        Boolean(m.reply_to_sender) && !NUMERIC_SENDER_REGEX.test(m.reply_to_sender!.trim());
      const incomingRecalled = isRecalledMessage(m);
      const prevRecalled = isRecalledMessage(prev);
      const isRecalled = prevRecalled || incomingRecalled;
      if (incomingRecalled && preserveRecalledMessages && hasOriginalMessageContent(prev)) {
        seen.set(targetKey, {
          ...prev,
          is_recalled: true,
          sender: incNonNumeric ? m.sender : prev.sender || m.sender,
          sender_id: m.sender_id ?? prev.sender_id,
        });
      } else if (incomingRecalled) {
        seen.set(targetKey, {
          ...prev,
          ...m,
          id: prev.id || m.id,
          ts: prev.ts > 0 ? prev.ts : m.ts,
          time: prev.ts > 0 ? prev.time : m.time,
          kind: "recall",
          text: RECALLED_PLACEHOLDER,
          is_recalled: true,
          sticker_id: undefined,
          sticker_cate_id: undefined,
          sticker_type: undefined,
          link_url: undefined,
          link_title: undefined,
          link_desc: undefined,
          link_thumb: undefined,
          link_src: undefined,
          call_outcome: undefined,
          call_duration_secs: undefined,
          poll_id: undefined,
          sender: incNonNumeric ? m.sender : prev.sender || m.sender,
          sender_id: m.sender_id ?? prev.sender_id,
        });
      } else if (prevRecalled && !preserveRecalledMessages) {
        seen.set(targetKey, {
          ...prev,
          is_recalled: true,
          kind: "recall",
          text: RECALLED_PLACEHOLDER,
          sender: incNonNumeric ? m.sender : prev.sender || m.sender,
          sender_id: m.sender_id ?? prev.sender_id,
        });
      } else {
        const resolvedKind = m.kind && m.kind !== "unknown" ? m.kind : prev.kind;
        seen.set(targetKey, {
          ...prev,
          ...m,
          kind: resolvedKind,
          is_recalled: isRecalled,
          sender: incNonNumeric ? m.sender : prev.sender || m.sender,
          sender_id: m.sender_id ?? prev.sender_id,
          reply_to_id: m.reply_to_id ?? prev.reply_to_id,
          reply_to_sender: replyIncNonNumeric
            ? m.reply_to_sender
            : (prev.reply_to_sender ?? m.reply_to_sender),
          reply_to_text: m.reply_to_text ?? prev.reply_to_text,
        });
      }
    } else {
      seen.set(key, m);
    }
    if (m.client_message_id) {
      clientKeyToMapKey.set(m.client_message_id, storedKey);
    }
  }

  const merged: ChatMessage[] = [];
  let sorted = true;
  let prevTs = -Infinity;
  for (const msg of seen.values()) {
    const ts = normalizeTsMs(msg.ts);
    if (sorted && ts < prevTs) {
      sorted = false;
    }
    prevTs = ts;
    merged.push(msg);
  }
  if (!sorted) {
    merged.sort((a, b) => normalizeTsMs(a.ts) - normalizeTsMs(b.ts));
  }
  return merged;
}

export function mergeThreadInto(
  existing: Thread,
  incoming: Thread,
  preserveRecalledMessages = false,
): Thread {
  const merged = mergeMessages(existing.messages, incoming.messages, preserveRecalledMessages);
  const newest = merged.at(-1);
  const newestTs = newest ? normalizeTsMs(newest.ts) : 0;
  const existingPresTs = normalizeTsMs(existing.presentation.last_message_ts);
  const incomingPresTs = normalizeTsMs(incoming.presentation.last_message_ts);
  const useNewestMsg = Boolean(newest && newestTs >= Math.max(existingPresTs, incomingPresTs));
  const incomingPresNewer = incomingPresTs > existingPresTs;

  const newestPreview = newest ? formatThreadMessagePreview(newest, preserveRecalledMessages) : "";
  const nextPreview = newestPreview
    ? newestPreview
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
    phone: incoming.phone || existing.phone || null,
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
      creator_id: incoming.presentation.creator_id ?? existing.presentation.creator_id,
      admin_ids:
        incoming.presentation.admin_ids && incoming.presentation.admin_ids.length > 0
          ? incoming.presentation.admin_ids
          : existing.presentation.admin_ids,
      hidden: existing.presentation.hidden || incoming.presentation.hidden,
      archived:
        !(existing.presentation.hidden || incoming.presentation.hidden) &&
        incoming.presentation.archived,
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

export function resolveNewestSeenMessageId(thread: Pick<Thread, "messages">): string {
  for (let i = thread.messages.length - 1; i >= 0; i -= 1) {
    const id = thread.messages[i]?.id;
    if (id && DIGITS_ONLY_REGEX.test(id)) {
      return id;
    }
  }
  return thread.messages.at(-1)?.id ?? "";
}

export const DEFAULT_LABEL_COLOR = "#64748b";

function stripGroupLabelPrefix(id: string): string {
  return id.trim().replace(/^(?:group_|g_|g)/i, "");
}

export function resolveGroupThread(
  threadsById: Readonly<Record<string, Thread | undefined>>,
  rawGroupId: string,
): Thread | undefined {
  const trimmed = rawGroupId.trim();
  if (!trimmed) return undefined;
  const bare = stripGroupLabelPrefix(trimmed);
  return (
    threadsById[trimmed] ??
    threadsById[`g${bare}`] ??
    threadsById[`g_${bare}`] ??
    threadsById[`group_${bare}`] ??
    threadsById[bare]
  );
}

function isGroupLabelEntry(id: string): boolean {
  return /^(?:group_|g_|g)/i.test(id.trim());
}

export function getLabelBadgeForeground(hex: string): "#0f172a" | "#ffffff" {
  const clean = hex.trim().replace(/^#/, "");
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((c) => c + c)
          .join("")
      : clean;
  if (!/^[0-9a-fA-F]{6}$/.test(full)) return "#ffffff";
  const r = Number.parseInt(full.slice(0, 2), 16) / 255;
  const g = Number.parseInt(full.slice(2, 4), 16) / 255;
  const b = Number.parseInt(full.slice(4, 6), 16) / 255;
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.58 ? "#0f172a" : "#ffffff";
}

export function buildThreadLabelMap(
  labels: readonly ConversationLabel[],
): Map<string, ConversationLabel> {
  const map = new Map<string, ConversationLabel>();
  for (const label of labels) {
    for (const rawCid of label.conversations) {
      const cid = rawCid.trim();
      if (!cid) continue;
      if (!map.has(cid)) map.set(cid, label);
      if (isGroupLabelEntry(cid)) {
        const bare = stripGroupLabelPrefix(cid);
        if (bare) {
          for (const variant of [bare, `g_${bare}`, `g${bare}`, `group_${bare}`]) {
            if (!map.has(variant)) map.set(variant, label);
          }
        }
      }
    }
  }
  return map;
}

export function resolveThreadLabel(
  threadId: string,
  labels: readonly ConversationLabel[],
): ConversationLabel | null {
  const trimmed = threadId.trim();
  const normalized = stripGroupLabelPrefix(trimmed);
  for (const label of labels) {
    if (
      label.conversations.some((cid) => {
        const c = cid.trim();
        return c === trimmed || (isGroupLabelEntry(c) && stripGroupLabelPrefix(c) === normalized);
      })
    ) {
      return label;
    }
  }
  return null;
}

export function resolveLabelThreadIds(
  labels: readonly ConversationLabel[],
  selectedLabelId: number | null,
): Set<string> | null {
  if (selectedLabelId === null) return null;
  const label = labels.find((l) => l.id === selectedLabelId);
  if (!label) return new Set();
  const ids = new Set<string>();
  for (const rawCid of label.conversations) {
    const cid = rawCid.trim();
    if (!cid) continue;
    ids.add(cid);
    if (isGroupLabelEntry(cid)) {
      const bare = stripGroupLabelPrefix(cid);
      if (bare) {
        ids.add(bare);
        ids.add(`g_${bare}`);
        ids.add(`g${bare}`);
        ids.add(`group_${bare}`);
      }
    }
  }
  return ids;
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

function isSyntheticMessageId(id: string | null | undefined): boolean {
  const trimmed = (id ?? "").trim();
  return !trimmed || trimmed === "0" || trimmed.startsWith("out_") || trimmed.startsWith("local_");
}

export const GROUP_ADMIN_DELETE_WINDOW_MS = 24 * 60 * 60 * 1000;

export function canAdminDeleteMessage(
  thread: Thread,
  currentUserId: string,
  msg: ChatMessage,
  nowMs = Date.now(),
): boolean {
  const actor = currentUserId.trim();
  if (
    !thread.is_group ||
    !actor ||
    actor === "0" ||
    isRecalledMessage(msg) ||
    isSyntheticMessageId(msg.id)
  ) {
    return false;
  }
  const msgTs = normalizeTsMs(msg.ts);
  if (msgTs > 0 && nowMs - msgTs > GROUP_ADMIN_DELETE_WINDOW_MS) {
    return false;
  }

  const creator = (thread.presentation.creator_id ?? "").trim();
  const adminIds = (thread.presentation.admin_ids ?? []).map((id) => id.trim()).filter(Boolean);
  if (creator && creator !== "0" && creator === actor) {
    return true;
  }
  if (!adminIds.includes(actor)) {
    return false;
  }

  const sender = msg.is_outgoing ? actor : (msg.sender_id ?? "").trim();
  if (sender && creator && sender === creator) {
    return false;
  }
  if (sender && sender !== actor && adminIds.includes(sender)) {
    return false;
  }
  return true;
}

export function resolveLastValidClientMessageId(thread: Thread): string {
  for (let i = thread.messages.length - 1; i >= 0; i -= 1) {
    const msg = thread.messages[i];
    if (!msg || isSyntheticMessageId(msg.id)) continue;
    const cli = (msg.client_message_id ?? "").trim();
    if (cli && !cli.startsWith("out_") && !cli.startsWith("local_")) {
      return cli;
    }
  }
  return "";
}
