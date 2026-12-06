import type {
  BoardTopic,
  ChatMessage,
  ReminderRepeatMode,
  Thread,
} from "@/shared/types/ipc.generated";
import { isCloudThread } from "./threads";
import { isOaMessage, isRecalledMessage } from "./messages";

export interface GroupBoardPermissionContext {
  currentUserUin: string;
  thread?: Pick<Thread, "presentation"> | null;
}

export function isGroupOwnerOrAdmin(ctx: GroupBoardPermissionContext): boolean {
  const uin = ctx.currentUserUin.trim();
  if (!uin || !ctx.thread) return false;
  if (ctx.thread.presentation.creator_id === uin) return true;
  return (ctx.thread.presentation.admin_ids ?? []).includes(uin);
}

export function canViewGroupBoardItem(
  item: Pick<BoardTopic, "creator_id" | "only_me">,
  currentUserUin: string,
): boolean {
  if (!item.only_me) return true;
  const uin = currentUserUin.trim();
  return Boolean(uin) && item.creator_id === uin;
}

export function canManageGroupBoardItem(
  item: Pick<BoardTopic, "creator_id" | "only_me">,
  ctx: GroupBoardPermissionContext,
): boolean {
  const uin = ctx.currentUserUin.trim();
  if (!uin) return false;
  if (item.only_me) {
    return item.creator_id === uin;
  }
  return item.creator_id === uin || isGroupOwnerOrAdmin(ctx);
}

export function canRsvpGroupReminder(item: Pick<BoardTopic, "kind" | "only_me">): boolean {
  return item.kind === "reminder" && !item.only_me;
}

const WEEKDAY_LABELS: Record<string, string> = {
  MO: "T2",
  TU: "T3",
  WE: "T4",
  TH: "T5",
  FR: "T6",
  SA: "T7",
  SU: "CN",
};

const WEEKDAY_ORDER = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"] as const;

const FULL_WEEKDAY_NAMES = [
  "CHỦ NHẬT",
  "THỨ HAI",
  "THỨ BA",
  "THỨ TƯ",
  "THỨ NĂM",
  "THỨ SÁU",
  "THỨ BẢY",
] as const;

const RELATIVE_WEEKDAY_NAMES = [
  "Chủ Nhật",
  "Thứ Hai",
  "Thứ Ba",
  "Thứ Tư",
  "Thứ Năm",
  "Thứ Sáu",
  "Thứ Bảy",
] as const;

export function formatRepeatLabel(repeat: ReminderRepeatMode, repeatDays?: string[]): string {
  if (repeat === "daily") return "Hằng ngày";
  if (repeat === "weekly") {
    if (repeatDays && repeatDays.length > 0) {
      const normalized = WEEKDAY_ORDER.filter((d) => repeatDays.includes(d));
      if (normalized.length === 7) return "Tất cả các ngày trong tuần";
      if (normalized.length > 0) {
        return `${normalized.map((d) => WEEKDAY_LABELS[d]).join(", ")} hằng tuần`;
      }
    }
    return "Hằng tuần";
  }
  if (repeat === "monthly") return "Hằng tháng";
  if (repeat === "yearly") return "Hằng năm";
  if (repeat === "none") return "Không lặp lại";
  return "Tùy chỉnh";
}

export function formatCalendarBadge(
  ms: number,
): { weekday: string; day: string; month: string } | null {
  if (!Number.isFinite(ms) || ms <= 0) return null;
  const d = new Date(ms);
  if (!Number.isFinite(d.getTime())) return null;
  return {
    weekday: FULL_WEEKDAY_NAMES[d.getDay()] ?? "",
    day: String(d.getDate()).padStart(2, "0"),
    month: `THÁNG ${d.getMonth() + 1}`,
  };
}

export function formatReminderRelativeTime(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  const d = new Date(ms);
  if (!Number.isFinite(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  const timeStr = `${pad(d.getHours())}:${pad(d.getMinutes())}`;

  const now = new Date();
  const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const targetStart = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round((targetStart - todayStart) / 86_400_000);

  if (diffDays === 0) return `Hôm nay lúc ${timeStr}`;
  if (diffDays === 1) return `Ngày mai lúc ${timeStr}`;
  if (d.getFullYear() === now.getFullYear()) {
    const weekday = RELATIVE_WEEKDAY_NAMES[d.getDay()] ?? "";
    return `${weekday}, ${pad(d.getDate())}/${pad(d.getMonth() + 1)} lúc ${timeStr}`;
  }
  return `${pad(d.getDate())}/${pad(d.getMonth() + 1)}/${d.getFullYear()} lúc ${timeStr}`;
}

export function formatBoardTimestamp(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  try {
    const d = new Date(ms);
    if (!Number.isFinite(d.getTime())) return "";
    const pad = (n: number) => String(n).padStart(2, "0");
    return `${pad(d.getDate())}/${pad(d.getMonth() + 1)}/${d.getFullYear()}, ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  } catch {
    return "";
  }
}

export function canPinThreadMessages(
  thread: Pick<Thread, "name" | "is_group" | "presentation">,
  currentUserUin: string,
): boolean {
  if (isCloudThread(thread)) return false;
  if (!thread.is_group) return true;
  if (thread.presentation.group_settings?.set_topic_only) {
    return isGroupOwnerOrAdmin({ currentUserUin, thread });
  }
  return true;
}

export function canPinThreadMessage(
  thread: Pick<Thread, "name" | "is_group" | "presentation">,
  msg: ChatMessage,
  currentUserUin: string,
): boolean {
  if (!canPinThreadMessages(thread, currentUserUin)) return false;
  if (isRecalledMessage(msg) || isOaMessage(msg)) return false;
  if (msg.kind === "info_chat" || msg.kind === "system" || msg.kind === "call") return false;
  const id = msg.id.trim();
  if (!id || id.startsWith("local_") || id.startsWith("out_") || id.startsWith(".")) {
    return false;
  }
  return true;
}

export function isMessagePinnedInThread(
  thread: Pick<Thread, "pinned_messages"> | undefined,
  msg: ChatMessage,
): boolean {
  if (msg.is_pinned) return true;
  if (!thread) return false;
  return thread.pinned_messages.some(
    (p) =>
      (Boolean(p.id) && p.id === msg.id) ||
      (Boolean(p.client_message_id) && p.client_message_id === msg.client_message_id) ||
      (p.poll_id != null && msg.poll_id != null && p.poll_id === msg.poll_id),
  );
}

export type PinnedBoardItemKind = "note" | "reminder" | "poll" | "message";

export function resolvePinnedBoardKind(pm: ChatMessage): PinnedBoardItemKind {
  const tag = pm.wire_ref?.original_type;
  if (tag === "board.note") return "note";
  if (tag === "board.reminder") return "reminder";
  if (tag === "board.poll") return "poll";
  if (pm.kind === "poll" || (pm.poll_id != null && pm.poll_id > 0)) return "poll";
  return "message";
}

export function extractPollIdFromBoardTopic(
  topic: Pick<BoardTopic, "topic_id" | "kind" | "raw_params_json">,
): number | null {
  if (topic.raw_params_json) {
    try {
      const parsed = JSON.parse(topic.raw_params_json) as Record<string, unknown>;
      const rawId = parsed.pollId ?? parsed.poll_id;
      const num = typeof rawId === "number" ? rawId : Number(rawId);
      if (Number.isInteger(num) && num > 0) return num;
    } catch {
      // Ignore malformed opaque params and fall back to topic_id.
    }
  }
  if (topic.kind === "poll") {
    const num = Number(topic.topic_id);
    if (Number.isInteger(num) && num > 0) return num;
  }
  return null;
}

export function formatBoardErrorMessage(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "Không thể thực hiện thao tác bảng tin.";
  if (trimmed.includes("161")) {
    return "Nhóm không tồn tại hoặc bạn không có quyền truy cập.";
  }
  if (trimmed.includes("429")) {
    return "Thao tác quá nhanh, vui lòng thử lại sau ít phút.";
  }
  if (/https?:\/\/|zpw_sek|error sending request|reqwest/i.test(trimmed)) {
    return "Không thể kết nối máy chủ Zalo. Vui lòng thử lại.";
  }
  return trimmed;
}

export function toDatetimeLocalValue(ms: number): string {
  const date = new Date(ms > 0 ? ms : Date.now() + 3_600_000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
