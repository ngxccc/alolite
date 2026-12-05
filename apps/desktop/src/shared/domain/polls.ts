import type {
  ChatMessage,
  PollDetail,
  PollRealtimeUpdate,
  Thread,
} from "@/shared/types/ipc.generated";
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
export function computeNextVoteSelection(poll: PollDetail, optionId: number): number[] {
  const current = getVotedOptionIds(poll);
  const alreadyVoted = current.includes(optionId);
  if (!poll.allow_multi_choices) {
    return alreadyVoted ? [] : [optionId];
  }
  if (alreadyVoted) {
    return current.filter((id) => id !== optionId);
  }
  return [...current, optionId];
}

export function canViewPollVoters(poll: PollDetail): boolean {
  return poll.total_votes > 0 && !poll.is_anonymous && !poll.is_hide_vote_preview;
}

export function isPollExpired(poll: Pick<PollDetail, "expired_time">, nowMs = Date.now()): boolean {
  if (poll.expired_time <= 0) return false;
  return normalizeTsMs(poll.expired_time) <= nowMs;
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
