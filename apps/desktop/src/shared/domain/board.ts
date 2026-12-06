import type { BoardTopic, ReminderRepeatMode, Thread } from "@/shared/types/ipc.generated";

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

export function formatRepeatLabel(repeat: ReminderRepeatMode): string {
  if (repeat === "daily") return "Hằng ngày";
  if (repeat === "weekly") return "Hằng tuần";
  if (repeat === "monthly") return "Hằng tháng";
  if (repeat === "none") return "Không lặp lại";
  return "Tùy chỉnh";
}

export function formatBoardTimestamp(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "";
  try {
    return new Intl.DateTimeFormat("vi-VN", {
      day: "2-digit",
      month: "2-digit",
      year: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    }).format(new Date(ms));
  } catch {
    return "";
  }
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
