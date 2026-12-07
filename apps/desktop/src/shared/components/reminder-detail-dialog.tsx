import { useEffect, useState } from "react";
import {
  Check,
  ChevronRight,
  Clock,
  HelpCircle,
  Pin,
  PinOff,
  Repeat,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import {
  fetchReminderResponses,
  removeGroupTopic,
  respondToReminder,
  updateGroupPins,
} from "@/shared/commands/board";
import {
  canManageGroupBoardItem,
  canRsvpGroupReminder,
  formatReminderRelativeTime,
  formatRepeatLabel,
  isGroupOwnerOrAdmin,
} from "@/shared/domain/board";
import type { BoardTopic, Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/shared/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/shared/ui/dropdown-menu";
import { useAuthStore } from "@/stores/use-auth-store";
import { useBoardStore } from "@/stores/use-board-store";
import { ReminderCalendarBadge } from "./reminder-calendar-badge";
import { ReminderRsvpDropdown } from "./reminder-rsvp-dropdown";

interface ReminderDetailDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  topic: BoardTopic | null;
  thread: Thread;
  boardVersion: number;
  onEdit: (topic: BoardTopic) => void;
}

export function ReminderDetailDialog({
  open,
  onOpenChange,
  topic,
  thread,
  boardVersion,
  onEdit,
}: ReminderDetailDialogProps) {
  const [showRsvpList, setShowRsvpList] = useState(false);

  const currentUserUin = useAuthStore((s) => s.uin);
  const pending = useBoardStore((s) => Boolean(s.pendingByScope[thread.id]));
  const rsvpMap = useBoardStore((s) => s.reminderResponsesByEvent);

  useEffect(() => {
    if (!open) {
      setShowRsvpList(false);
    }
  }, [open, topic?.topic_id]);

  if (!topic) return null;

  const permCtx = { currentUserUin, thread };
  const canEdit = canManageGroupBoardItem(topic, permCtx);
  const canManagePins = isGroupOwnerOrAdmin(permCtx);
  const canRsvp = canRsvpGroupReminder(topic);
  const rsvp = rsvpMap[topic.topic_id];

  const resolveMemberLabel = (uid: string): string => {
    if (uid === currentUserUin) return "Bạn";
    const member = thread.presentation.members.find((m) => m.id === uid);
    return member?.name || uid;
  };

  const creatorLabel = topic.creator_id ? resolveMemberLabel(topic.creator_id) : "";
  const createdTimestamp = topic.created_at || topic.updated_at;

  const handleToggleRsvpList = () => {
    const next = !showRsvpList;
    setShowRsvpList(next);
    if (next) {
      void fetchReminderResponses(topic.topic_id);
    }
  };

  const handleRespond = async (responseType: 1 | 2) => {
    try {
      await respondToReminder(thread.id, topic.topic_id, responseType);
    } catch {
      return;
    }
  };

  const handleTogglePin = async () => {
    try {
      if (topic.is_pinned) {
        await updateGroupPins({
          group_id: thread.id,
          action: { op: "unpin", topic_id: topic.topic_id, board_version: boardVersion },
        });
      } else {
        await updateGroupPins({
          group_id: thread.id,
          action: { op: "pin", topic_id: topic.topic_id, topic_type: 0 },
        });
      }
    } catch {
      return;
    }
  };

  const handleDelete = async () => {
    try {
      await removeGroupTopic(thread.id, topic.topic_id);
      onOpenChange(false);
    } catch {
      return;
    }
  };

  const rsvpStatusText =
    topic.my_response === 1
      ? "Bạn đã phản hồi: Tham gia."
      : topic.my_response === 2
        ? "Bạn đã phản hồi: Từ chối."
        : "Bạn chưa phản hồi.";

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Chi tiết nhắc hẹn</DialogTitle>
        </DialogHeader>

        <div className="flex flex-col gap-3 py-1">
          <div className="flex items-start gap-3">
            <ReminderCalendarBadge ms={topic.start_time} />
            <div className="flex min-w-0 flex-1 flex-col gap-1.5">
              <p className="text-sm font-semibold wrap-break-word text-foreground">{topic.title}</p>
              {creatorLabel ? (
                <p className="text-xs text-muted-foreground tabular-nums">
                  Tạo bởi {creatorLabel}
                  {createdTimestamp > 0 ? ` - ${formatReminderRelativeTime(createdTimestamp)}` : ""}
                </p>
              ) : null}

              <div className="mt-0.5 flex items-center gap-1.5 text-xs text-foreground tabular-nums">
                <Clock className="h-3.5 w-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>{formatReminderRelativeTime(topic.start_time)}</span>
              </div>

              <div className="flex items-center gap-1.5 text-xs text-foreground">
                <Repeat className="h-3.5 w-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                <span>{formatRepeatLabel(topic.repeat, topic.repeat_days)}</span>
              </div>

              {canRsvp ? (
                <Button
                  type="button"
                  variant="link"
                  size="xs"
                  className="h-auto w-fit gap-1 px-0 py-0 text-xs font-medium tabular-nums"
                  onClick={handleToggleRsvpList}
                >
                  <span>{topic.accept_count} người tham gia</span>
                  <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
              ) : null}
            </div>
          </div>

          {showRsvpList && rsvp ? (
            <div className="flex flex-col gap-1 rounded-md border border-border bg-muted/30 px-3 py-2 text-xs text-muted-foreground tabular-nums">
              <div>
                <span className="font-medium text-foreground">
                  Tham gia ({rsvp.accept_members.length}):
                </span>{" "}
                {rsvp.accept_members.length > 0
                  ? rsvp.accept_members.map(resolveMemberLabel).join(", ")
                  : "Chưa có"}
              </div>
              <div>
                <span className="font-medium text-foreground">
                  Từ chối ({rsvp.reject_members.length}):
                </span>{" "}
                {rsvp.reject_members.length > 0
                  ? rsvp.reject_members.map(resolveMemberLabel).join(", ")
                  : "Chưa có"}
              </div>
            </div>
          ) : null}

          {canRsvp ? (
            <div className="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/30 px-3 py-2">
              <div className="flex items-center gap-2 text-xs text-foreground">
                {topic.my_response === 1 ? (
                  <Check className="h-3.5 w-3.5 shrink-0 text-primary" aria-hidden="true" />
                ) : topic.my_response === 2 ? (
                  <X className="h-3.5 w-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
                ) : (
                  <HelpCircle
                    className="h-3.5 w-3.5 shrink-0 text-muted-foreground"
                    aria-hidden="true"
                  />
                )}
                <span>{rsvpStatusText}</span>
              </div>
              <ReminderRsvpDropdown
                myResponse={topic.my_response}
                pending={pending}
                onRespond={handleRespond}
              />
            </div>
          ) : null}
        </div>

        <DialogFooter className="sm:justify-between">
          <div>
            {canEdit || canManagePins ? (
              <DropdownMenu>
                <DropdownMenuTrigger
                  render={
                    <Button
                      type="button"
                      variant="outline"
                      size="icon-sm"
                      aria-label="Tùy chọn nhắc hẹn"
                      disabled={pending}
                    />
                  }
                >
                  <SlidersHorizontal className="h-4 w-4" aria-hidden="true" />
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  {canManagePins ? (
                    <DropdownMenuItem onClick={() => void handleTogglePin()}>
                      {topic.is_pinned ? (
                        <>
                          <PinOff className="h-3.5 w-3.5" aria-hidden="true" />
                          <span>Bỏ ghim</span>
                        </>
                      ) : (
                        <>
                          <Pin className="h-3.5 w-3.5" aria-hidden="true" />
                          <span>Ghim lên bảng tin</span>
                        </>
                      )}
                    </DropdownMenuItem>
                  ) : null}
                  {canEdit ? (
                    <DropdownMenuItem variant="destructive" onClick={() => void handleDelete()}>
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                      <span>Xóa nhắc hẹn</span>
                    </DropdownMenuItem>
                  ) : null}
                </DropdownMenuContent>
              </DropdownMenu>
            ) : null}
          </div>

          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => onOpenChange(false)}
              disabled={pending}
            >
              Đóng
            </Button>
            {canEdit ? (
              <Button
                type="button"
                size="sm"
                onClick={() => {
                  onOpenChange(false);
                  onEdit(topic);
                }}
                disabled={pending}
              >
                Chỉnh sửa
              </Button>
            ) : null}
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
