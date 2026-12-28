import type { ChatStoreState } from "../types";
import { normalizeThreadDraft } from "@/shared/domain/thread-drafts";
import { writeThreadDrafts } from "@/shared/lib/thread-drafts-storage";
import {
  formatThreadMessagePreview,
  hasOriginalMessageContent,
  mergeDeliveryState,
  RECALLED_PLACEHOLDER,
} from "@/shared/domain/messages";
import { compareNumericIds, deleteMessageFromThread } from "@/shared/domain/threads";
import type { ChatMessage, DeliveryState } from "@/shared/types/ipc.generated";
import { syncThreadsIndex } from "./helpers";

export function applyClearUnreadReactionLocal(
  state: ChatStoreState,
  threadId: string,
  reactionId: string,
): void {
  const target = state.threads.find((t) => t.id === threadId);
  if (!target) return;
  const point = reactionId.trim();
  if (point) {
    const cur = target.unread.last_seen_react_id;
    const cmpCur = cur ? compareNumericIds(point, cur) : null;
    if (!cur || cmpCur === null || cmpCur >= 0) {
      target.unread.last_seen_react_id = point;
    }
    const active = target.unread.unread_reaction;
    if (active) {
      const cmpActive = active.reaction_id ? compareNumericIds(active.reaction_id, point) : null;
      if (cmpActive === null || cmpActive <= 0) {
        target.unread.unread_reaction = null;
      }
    }
  } else {
    target.unread.unread_reaction = null;
  }
  syncThreadsIndex(state);
}

export function applyUpdateMessageDelivery(
  state: ChatStoreState,
  threadId: string,
  msgId: string,
  delivery: DeliveryState,
  seenUids: readonly string[] = [],
  deliveredUids: readonly string[] = [],
): void {
  const thread = state.threads.find((t) => t.id === threadId);
  if (!thread) return;
  const advanceWatermark = delivery === "Delivered" || delivery === "Read";
  let changed = false;
  for (const m of thread.messages) {
    if (!m.is_outgoing) continue;
    const exactMatch = m.id === msgId || m.client_message_id === msgId;
    const cmp = advanceWatermark && m.id ? compareNumericIds(m.id, msgId) : null;
    const watermarkMatch = cmp !== null && cmp <= 0;
    if (!exactMatch && !watermarkMatch) continue;
    const next = mergeDeliveryState(m.delivery, delivery);
    if (next !== m.delivery) {
      m.delivery = next;
      changed = true;
    }
  }
  if (delivery === "Read" && seenUids.length > 0) {
    const cur = state.seenByThread[threadId];
    const cmp = cur ? compareNumericIds(msgId, cur.msgId) : 1;
    if (!cur || (cmp !== null && cmp > 0)) {
      state.seenByThread[threadId] = {
        msgId,
        uids: Array.from(new Set(seenUids.filter(Boolean))),
      };
    } else if (cur.msgId === msgId || cmp === 0) {
      const merged = new Set(cur.uids);
      for (const uid of seenUids) {
        if (uid) merged.add(uid);
      }
      cur.uids = Array.from(merged);
    }
  }
  if (advanceWatermark) {
    const effectiveSeen =
      delivery === "Read" && seenUids.length === 0 && !thread.is_group ? [threadId] : seenUids;
    const effectiveDelivered =
      deliveredUids.length === 0 && !thread.is_group ? [threadId] : deliveredUids;
    if (effectiveSeen.length > 0 || effectiveDelivered.length > 0) {
      const map = (state.memberDeliveryByThread[threadId] ??= {});
      const advance = (curId: string | undefined, nextId: string): string => {
        if (!curId) return nextId;
        const cmp = compareNumericIds(nextId, curId);
        return cmp !== null && cmp > 0 ? nextId : curId;
      };
      for (const uid of effectiveDelivered) {
        if (!uid) continue;
        const entry = (map[uid] ??= {});
        entry.deliveredMsgId = advance(entry.deliveredMsgId, msgId);
      }
      for (const uid of effectiveSeen) {
        if (!uid) continue;
        const entry = (map[uid] ??= {});
        entry.seenMsgId = advance(entry.seenMsgId, msgId);
        entry.deliveredMsgId = advance(entry.deliveredMsgId, msgId);
      }
    }
  }
  if (changed) {
    syncThreadsIndex(state);
  }
}

export function applyReactToMessage(
  state: ChatStoreState,
  threadId: string,
  msgId: string | null | undefined,
  ts: number,
  reaction: string,
  revert = false,
): void {
  const thread = state.threads.find((t) => t.id === threadId);
  if (!thread) return;
  for (const m of thread.messages) {
    const matches = (msgId && m.id === msgId) || (!msgId && m.ts === ts);
    if (!matches) continue;
    const current = m.reactions ?? [];
    if (revert) {
      m.reactions = current.filter((r) => r !== reaction);
    } else if (!current.includes(reaction)) {
      m.reactions = [...current, reaction];
    }
  }
  syncThreadsIndex(state);
}

export function applyDeleteMessageLocal(
  state: ChatStoreState,
  threadId: string,
  msgId: string | null | undefined,
  ts: number,
): void {
  const idx = state.threads.findIndex((t) => t.id === threadId);
  if (idx === -1) return;
  const existing = state.threads[idx];
  if (!existing) return;
  const removedKeys = new Set<string>();
  for (const m of existing.messages) {
    const matches = (msgId && m.id === msgId) || (!msgId && m.ts === ts);
    if (!matches) continue;
    if (m.id) removedKeys.add(m.id);
    if (m.client_message_id) removedKeys.add(m.client_message_id);
  }
  if (msgId) removedKeys.add(msgId);
  state.threads[idx] = deleteMessageFromThread(
    existing,
    msgId,
    ts,
    state.threadSettings?.preserve_recalled_messages ?? false,
  );
  if (msgId) {
    if (state.replyingTo?.id === msgId) state.replyingTo = null;
    if (state.forwardMsg?.id === msgId) state.forwardMsg = null;
    if (state.quoteHighlightId === msgId) state.quoteHighlightId = null;
  } else if (state.replyingTo?.ts === ts) {
    state.replyingTo = null;
  }
  if (state.forwardBatch.length > 0) {
    state.forwardBatch = state.forwardBatch.filter(
      (m) => !((msgId && m.id === msgId) || (!msgId && m.ts === ts)),
    );
  }
  if (removedKeys.size > 0 && state.selectedMsgKeys.length > 0) {
    state.selectedMsgKeys = state.selectedMsgKeys.filter((k) => !removedKeys.has(k));
  }
  const draft = state.draftsByThread[threadId];
  if (
    draft?.replyToId &&
    ((msgId && draft.replyToId === msgId) || (!msgId && draft.replyTo?.ts === ts))
  ) {
    const updated = normalizeThreadDraft(
      {
        text: draft.text,
        replyToId: null,
        replyTo: null,
        pendingMentions: draft.pendingMentions,
      },
      draft.updatedAt,
    );
    if (updated) {
      state.draftsByThread[threadId] = updated;
    } else {
      delete state.draftsByThread[threadId];
    }
    writeThreadDrafts(state.activeDraftUin, state.draftsByThread);
  }
  syncThreadsIndex(state);
}

export function applyRecallMessageLocal(
  state: ChatStoreState,
  threadId: string,
  msgId: string | null | undefined,
  ts: number,
): void {
  const thread = state.threads.find((t) => t.id === threadId);
  if (!thread) return;
  const preserveRecalled = state.threadSettings?.preserve_recalled_messages ?? false;
  let touched = false;
  for (const m of thread.messages) {
    const matches = (msgId && m.id === msgId) || (!msgId && m.ts === ts);
    if (!matches) continue;
    touched = true;
    m.is_recalled = true;
    if (!(preserveRecalled && hasOriginalMessageContent(m))) {
      m.kind = "recall";
      m.text = RECALLED_PLACEHOLDER;
      m.sticker_id = undefined;
      m.sticker_cate_id = undefined;
      m.sticker_type = undefined;
      m.link_url = undefined;
      m.link_title = undefined;
      m.link_desc = undefined;
      m.link_thumb = undefined;
      m.link_src = undefined;
      m.call_outcome = undefined;
      m.call_duration_secs = undefined;
      m.poll_id = undefined;
    }
  }
  if (touched) {
    const matchesTarget = (target: ChatMessage | null | undefined) =>
      Boolean(target && ((msgId && target.id === msgId) || (!msgId && target.ts === ts)));
    if (state.selectedThreadId === threadId && matchesTarget(state.replyingTo)) {
      state.replyingTo = null;
    }
    if (matchesTarget(state.forwardMsg)) {
      state.forwardMsg = null;
    }
    if (state.forwardBatch.length > 0) {
      state.forwardBatch = state.forwardBatch.filter((m) => !matchesTarget(m));
    }
    if (!preserveRecalled && state.selectedMsgKeys.length > 0) {
      const recalledKeys = new Set<string>();
      for (const m of thread.messages) {
        if (matchesTarget(m)) {
          if (m.id) recalledKeys.add(m.id);
          if (m.client_message_id) recalledKeys.add(m.client_message_id);
        }
      }
      if (msgId) recalledKeys.add(msgId);
      if (recalledKeys.size > 0) {
        state.selectedMsgKeys = state.selectedMsgKeys.filter((k) => !recalledKeys.has(k));
      }
    }
    const draft = state.draftsByThread[threadId];
    if (draft && (matchesTarget(draft.replyTo) || (msgId && draft.replyToId === msgId))) {
      const updated = normalizeThreadDraft(
        {
          text: draft.text,
          replyToId: null,
          replyTo: null,
          pendingMentions: draft.pendingMentions,
        },
        draft.updatedAt,
      );
      if (updated) {
        state.draftsByThread[threadId] = updated;
      } else {
        delete state.draftsByThread[threadId];
      }
      writeThreadDrafts(state.activeDraftUin, state.draftsByThread);
    }
    const newest = thread.messages.at(-1);
    if (newest) {
      thread.preview = formatThreadMessagePreview(newest, preserveRecalled);
    }
  }
  syncThreadsIndex(state);
}
