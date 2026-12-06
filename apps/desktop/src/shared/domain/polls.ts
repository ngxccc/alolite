import type {
  ChatMessage,
  PollDetail,
  PollRealtimeUpdate,
  PollUpdateAction,
  Thread,
} from "@/shared/types/ipc.generated";
import { resolveMessageDomKey } from "./messages";
import { normalizeTsMs } from "@/shared/utils/text";

export const MIN_POLL_OPTIONS = 2;
export const MAX_POLL_OPTIONS = 30;

const DIGITS_ONLY_RE = /^\d+$/;

function parsePositivePollId(raw: unknown): number | null {
  if (typeof raw === "number" && Number.isInteger(raw) && raw > 0) {
    return raw;
  }
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    if (!DIGITS_ONLY_RE.test(trimmed)) return null;
    const parsed = Number.parseInt(trimmed, 10);
    if (Number.isSafeInteger(parsed) && parsed > 0) {
      return parsed;
    }
  }
  return null;
}

function readPollIdFromRecord(value: unknown): number | null {
  if (!value) return null;
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (!trimmed.startsWith("{")) return null;
    try {
      return readPollIdFromRecord(JSON.parse(trimmed));
    } catch {
      return null;
    }
  }
  if (typeof value !== "object" || Array.isArray(value)) return null;
  const rec = value as Record<string, unknown>;
  const direct = parsePositivePollId(rec.pollId ?? rec.poll_id);
  if (direct !== null) return direct;
  if (rec.params !== undefined) {
    const nested = readPollIdFromRecord(rec.params);
    if (nested !== null) return nested;
  }
  if (rec.content !== undefined) {
    const nested = readPollIdFromRecord(rec.content);
    if (nested !== null) return nested;
  }
  return null;
}

function classifyPollActionHint(raw: string): PollUpdateAction | null {
  const lower = raw.trim().toLowerCase();
  if (!lower) return null;
  if (lower.includes("create") || lower.includes("new")) return "created";
  if (lower.includes("end") || lower.includes("lock") || lower.includes("close")) return "ended";
  if (lower.includes("add") && lower.includes("opt")) return "option_added";
  if (lower.includes("vote")) return "voted";
  if (lower.includes("update") || lower.includes("share")) return "updated";
  return null;
}

function readPollActionFromRecord(value: unknown): PollUpdateAction | null {
  if (!value) return null;
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (trimmed.startsWith("{")) {
      try {
        return readPollActionFromRecord(JSON.parse(trimmed));
      } catch {
        return null;
      }
    }
    return classifyPollActionHint(trimmed);
  }
  if (typeof value !== "object" || Array.isArray(value)) return null;
  const rec = value as Record<string, unknown>;
  for (const key of ["act", "action", "subType", "msgType"]) {
    const candidate = rec[key];
    if (typeof candidate === "string") {
      const classified = classifyPollActionHint(candidate);
      if (classified) return classified;
    }
  }
  if (rec.params !== undefined) {
    const nested = readPollActionFromRecord(rec.params);
    if (nested) return nested;
  }
  if (rec.content !== undefined) {
    const nested = readPollActionFromRecord(rec.content);
    if (nested) return nested;
  }
  return null;
}

export function extractPollIdFromMessage(msg: ChatMessage): number | null {
  const direct = parsePositivePollId(msg.poll_id);
  if (direct !== null) return direct;
  // Guard legacy wire_ref fallback so plain text or non-poll payloads containing "pollId" are not hijacked.
  if (msg.kind && msg.kind !== "poll" && msg.kind !== "unknown") {
    return null;
  }
  const fields = msg.wire_ref?.fields;
  if (!fields) return null;
  return (
    readPollIdFromRecord(fields.params) ??
    readPollIdFromRecord(fields.content) ??
    readPollIdFromRecord(fields)
  );
}

export function extractPollMessageAction(msg: ChatMessage): PollUpdateAction | null {
  const fields = msg.wire_ref?.fields;
  if (fields) {
    const fromWire =
      readPollActionFromRecord(fields.params) ??
      readPollActionFromRecord(fields.content) ??
      readPollActionFromRecord(fields);
    if (fromWire) return fromWire;
  }
  const lowerText = msg.text.toLowerCase();
  if (
    lowerText.includes("khóa") ||
    lowerText.includes("kết thúc") ||
    lowerText.includes("locked")
  ) {
    return "ended";
  }
  if (lowerText.includes("thêm phương án") || lowerText.includes("added")) {
    return "option_added";
  }
  if (lowerText.includes("đã bình chọn") || lowerText.includes("voted")) {
    return "voted";
  }
  return null;
}

/**
 * Picks at most one primary message key per `poll_id` to render the full interactive `PollCard`.
 * All other messages sharing the same `poll_id` render as compact activity pills so votes and
 * updates never duplicate full poll cards in the chat timeline.
 */
export function resolvePrimaryPollMessageKeys(
  messages: readonly ChatMessage[],
): Map<number, string> {
  const primaryByPollId = new Map<number, string>();
  const createdByPollId = new Set<number>();

  for (let idx = 0; idx < messages.length; idx++) {
    const msg = messages[idx]!;
    const pollId = extractPollIdFromMessage(msg);
    if (pollId === null) continue;
    const msgKey = resolveMessageDomKey(msg, idx);
    const action = extractPollMessageAction(msg);

    if (!primaryByPollId.has(pollId)) {
      primaryByPollId.set(pollId, msgKey);
      if (action === "created") {
        createdByPollId.add(pollId);
      }
      continue;
    }

    if (action === "created" && !createdByPollId.has(pollId)) {
      primaryByPollId.set(pollId, msgKey);
      createdByPollId.add(pollId);
    }
  }

  return primaryByPollId;
}

export interface CollapsedPollActivityInfo {
  count: number;
  multipleActors: boolean;
}

/**
 * Collapses consecutive non-primary poll activity messages for the same `poll_id` within the
 * same calendar day so the latest item in each run renders one summary pill and earlier items
 * in the run are skipped.
 */
export function computePollActivityCollapseMap(
  messages: readonly ChatMessage[],
  primaryByPollId: ReadonlyMap<number, string>,
  getDayKey: (ts: number) => string,
): { hiddenKeys: Set<string>; summaryByKey: Map<string, CollapsedPollActivityInfo> } {
  const hiddenKeys = new Set<string>();
  const summaryByKey = new Map<string, CollapsedPollActivityInfo>();

  let runPollId: number | null = null;
  let runDay = "";
  let runKeys: string[] = [];
  let runActors = new Set<string>();

  const flushRun = () => {
    if (runKeys.length > 1) {
      const lastKey = runKeys[runKeys.length - 1]!;
      for (let i = 0; i < runKeys.length - 1; i++) {
        hiddenKeys.add(runKeys[i]!);
      }
      summaryByKey.set(lastKey, {
        count: runKeys.length,
        multipleActors: runActors.size > 1,
      });
    }
    runPollId = null;
    runDay = "";
    runKeys = [];
    runActors = new Set<string>();
  };

  for (let idx = 0; idx < messages.length; idx++) {
    const msg = messages[idx]!;
    const msgKey = resolveMessageDomKey(msg, idx);
    const pollId = extractPollIdFromMessage(msg);
    const primaryKey = pollId !== null ? primaryByPollId.get(pollId) : undefined;
    const isActivityOnly = Boolean(pollId !== null && primaryKey && primaryKey !== msgKey);
    const day = getDayKey(msg.ts);

    if (!isActivityOnly || pollId === null) {
      flushRun();
      continue;
    }

    const actorKey = msg.is_outgoing ? "__self__" : msg.sender_id || msg.sender || "__other__";
    if (runPollId === pollId && runDay === day) {
      runKeys.push(msgKey);
      runActors.add(actorKey);
    } else {
      flushRun();
      runPollId = pollId;
      runDay = day;
      runKeys = [msgKey];
      runActors = new Set([actorKey]);
    }
  }
  flushRun();

  return { hiddenKeys, summaryByKey };
}

export interface PollTimelineProjection {
  readonly primaryPollKeys: Map<number, string>;
  readonly hiddenPollActivityKeys: Set<string>;
  readonly pollActivitySummaryByKey: Map<string, CollapsedPollActivityInfo>;
  readonly pollCountByPollId: Map<number, number>;
}

export function buildPollTimelineProjection(
  messages: readonly ChatMessage[],
  getDayKey: (ts: number) => string,
): PollTimelineProjection {
  const primaryPollKeys = resolvePrimaryPollMessageKeys(messages);
  const { hiddenKeys: hiddenPollActivityKeys, summaryByKey: pollActivitySummaryByKey } =
    computePollActivityCollapseMap(messages, primaryPollKeys, getDayKey);
  const pollCountByPollId = new Map<number, number>();
  for (const m of messages) {
    const pid = extractPollIdFromMessage(m);
    if (pid !== null) {
      pollCountByPollId.set(pid, (pollCountByPollId.get(pid) ?? 0) + 1);
    }
  }
  return {
    primaryPollKeys,
    hiddenPollActivityKeys,
    pollActivitySummaryByKey,
    pollCountByPollId,
  };
}

export function validateCreatePollDraft(
  question: string,
  options: readonly string[],
): string | null {
  if (!question.trim()) {
    return "Vui lòng nhập câu hỏi bình chọn.";
  }
  const cleanOptions = options.map((opt) => opt.trim()).filter(Boolean);
  if (cleanOptions.length < MIN_POLL_OPTIONS) {
    return `Cần ít nhất ${MIN_POLL_OPTIONS} phương án bình chọn.`;
  }
  if (cleanOptions.length > MAX_POLL_OPTIONS) {
    return `Chỉ được tạo tối đa ${MAX_POLL_OPTIONS} phương án.`;
  }
  return null;
}

export function getVotedOptionIds(poll: PollDetail): number[] {
  return poll.options.filter((opt) => opt.voted).map((opt) => opt.option_id);
}

/**
 * Computes the next selected `option_ids` after clicking `optionId`.
 * Single-choice toggles off when clicking the already-selected option (unvote);
 * multi-choice toggles `optionId` within the active selection.
 */
export function toggleOptionInSelection(current: readonly number[], optionId: number): number[] {
  return current.includes(optionId)
    ? current.filter((id) => id !== optionId)
    : [...current, optionId];
}

export function haveSamePollSelection(a: readonly number[], b: readonly number[]): boolean {
  if (a.length !== b.length) return false;
  const setA = new Set(a);
  if (setA.size !== b.length) return false;
  return b.every((id) => setA.has(id));
}

export function computeNextVoteSelection(poll: PollDetail, optionId: number): number[] {
  const current = getVotedOptionIds(poll);
  const alreadyVoted = current.includes(optionId);
  if (!poll.allow_multi_choices) {
    return alreadyVoted ? [] : [optionId];
  }
  return toggleOptionInSelection(current, optionId);
}

export function isPollExpired(poll: Pick<PollDetail, "expired_time">, nowMs = Date.now()): boolean {
  if (poll.expired_time <= 0) return false;
  return normalizeTsMs(poll.expired_time) <= nowMs;
}

/**
 * `is_hide_vote_preview` hides results only until the user votes or the poll closes/expires,
 * matching Zalo's "Hide results when not voted" semantics.
 */
export function shouldHidePollResults(poll: PollDetail, nowMs = Date.now()): boolean {
  if (!poll.is_hide_vote_preview) return false;
  if (poll.is_closed || isPollExpired(poll, nowMs)) return false;
  return getVotedOptionIds(poll).length === 0;
}

/**
 * Voting is locked when the poll is closed/expired, or when the user already voted in an
 * anonymous poll (Zalo rejects vote changes on anonymous polls with error_code=112).
 */
export function isPollVoteLocked(poll: PollDetail, nowMs = Date.now()): boolean {
  if (poll.is_closed || isPollExpired(poll, nowMs)) return true;
  return poll.is_anonymous && getVotedOptionIds(poll).length > 0;
}

export function canViewPollVoters(poll: PollDetail, nowMs = Date.now()): boolean {
  return poll.total_votes > 0 && !poll.is_anonymous && !shouldHidePollResults(poll, nowMs);
}

export function canLockPoll(
  poll: PollDetail,
  currentUserUin: string | null | undefined,
  thread?: Pick<Thread, "presentation">,
  nowMs = Date.now(),
): boolean {
  if (poll.is_closed || isPollExpired(poll, nowMs) || !currentUserUin) return false;
  if (poll.creator && poll.creator === currentUserUin) return true;
  if (thread?.presentation.creator_id === currentUserUin) return true;
  return thread?.presentation.admin_ids?.includes(currentUserUin) ?? false;
}

export function formatPollActivityLabel(update: PollRealtimeUpdate): string {
  switch (update.action) {
    case "created":
      return "Vừa tạo bình chọn mới";
    case "voted":
      return "Vừa có lượt bình chọn mới";
    case "option_added":
      return "Vừa thêm phương án mới";
    case "ended":
      return "Bình chọn đã bị khóa";
    case "updated":
      return "Bình chọn vừa được cập nhật";
  }
}

export function formatPollActivityPillText(
  senderName: string,
  action: PollUpdateAction | null,
  question: string,
  collapsedCount = 1,
  multipleActors = false,
): string {
  const subject = question.trim() ? `: ${question.trim()}` : "";
  if (collapsedCount > 1) {
    if (multipleActors) {
      return `Có ${collapsedCount} hoạt động trong bình chọn${subject}`;
    }
    const actor = senderName.trim() || "Thành viên";
    return `${actor} đã cập nhật bình chọn${subject} (${collapsedCount} lượt)`;
  }
  const actor = senderName.trim() || "Thành viên";
  switch (action) {
    case "voted":
      return `${actor} đã bình chọn${subject}`;
    case "option_added":
      return `${actor} đã thêm phương án${subject}`;
    case "ended":
      return `${actor} đã khóa bình chọn${subject}`;
    case "created":
      return `${actor} đã tạo bình chọn${subject}`;
    default:
      return `${actor} đã cập nhật bình chọn${subject}`;
  }
}

export function formatPollErrorMessage(raw: string): string {
  const cleaned = raw
    .replace(/^polls::[a-z_]+:\s*/i, "")
    .replace(/\s*\(from\s+https?:\/\/[^)]+\)/gi, "")
    .trim();
  if (!cleaned) return "Thao tác bình chọn thất bại.";
  if (/error sending request for url|dns error|failed to lookup|timed out/i.test(cleaned)) {
    return "Không thể kết nối máy chủ bình chọn. Vui lòng thử lại.";
  }
  if (cleaned.includes("error_code=112")) {
    return "Không thể thay đổi lựa chọn trong bình chọn này.";
  }
  if (cleaned.includes("error_code=166")) {
    return "Bạn không đủ quyền thực hiện thao tác này trong nhóm.";
  }
  if (cleaned.includes("error_code=161")) {
    return "Nhóm không hợp lệ hoặc không thể truy cập.";
  }
  return cleaned;
}

export function formatPollExpiry(expiredTimeRaw: number, nowMs = Date.now()): string | null {
  if (expiredTimeRaw <= 0) return null;
  const expiredTimeMs = normalizeTsMs(expiredTimeRaw);
  if (expiredTimeMs <= nowMs) return "Đã hết hạn";
  const d = new Date(expiredTimeMs);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  const dd = String(d.getDate()).padStart(2, "0");
  const mo = String(d.getMonth() + 1).padStart(2, "0");
  return `Kết thúc lúc ${hh}:${mm} ${dd}/${mo}`;
}

export function calculateOptionPercent(votes: number, totalVotes: number): number {
  if (totalVotes <= 0 || votes <= 0) return 0;
  return Math.min(100, Math.round((votes / totalVotes) * 100));
}
