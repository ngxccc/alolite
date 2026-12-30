import {
  Check,
  ChevronRight,
  Clock,
  HelpCircle,
  Pencil,
  Pin,
  PinOff,
  StickyNote,
  Trash2,
  X,
} from "lucide-react";
import {
  canManageGroupBoardItem,
  canRsvpGroupReminder,
  formatBoardTimestamp,
  formatReminderRelativeTime,
} from "@/shared/domain/board";
import type { BoardTopic, Thread } from "@/shared/types/ipc.generated";
import { Button } from "@/shared/ui/button";
import { ReminderCalendarBadge } from "@/shared/components/reminder-calendar-badge";
import { ReminderRsvpDropdown } from "@/shared/components/reminder-rsvp-dropdown";

interface BoardNotesTabProps {
  notes: readonly BoardTopic[];
  permCtx: { currentUserUin: string; thread: Thread };
  pending: boolean;
  onTogglePin: (topic: BoardTopic) => void;
  onEdit: (topic: BoardTopic) => void;
  onRemove: (topicId: string) => void;
}

export function BoardNotesTab({
  notes,
  permCtx,
  pending,
  onTogglePin,
  onEdit,
  onRemove,
}: BoardNotesTabProps) {
  if (notes.length === 0) {
    return <p className="py-6 text-center text-xs text-muted-foreground">Chưa có ghi chú nào</p>;
  }

  return (
    <div className="flex flex-col gap-2">
      {notes.map((note) => {
        const canEdit = canManageGroupBoardItem(note, permCtx);
        return (
          <div
            key={note.topic_id}
            className="flex flex-col gap-1.5 rounded-md border border-border bg-muted/20 p-2.5"
          >
            <div className="flex items-start justify-between gap-2">
              <div className="flex min-w-0 items-start gap-2">
                <StickyNote
                  className="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted-foreground"
                  aria-hidden="true"
                />
                <p className="text-xs wrap-break-word text-foreground">{note.title}</p>
              </div>
              {canEdit ? (
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label={note.is_pinned ? "Bỏ ghim ghi chú" : "Ghim ghi chú"}
                    disabled={pending}
                    onClick={() => onTogglePin(note)}
                  >
                    {note.is_pinned ? (
                      <PinOff className="h-3 w-3" aria-hidden="true" />
                    ) : (
                      <Pin className="h-3 w-3" aria-hidden="true" />
                    )}
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label="Sửa ghi chú"
                    disabled={pending}
                    onClick={() => onEdit(note)}
                  >
                    <Pencil className="h-3 w-3" aria-hidden="true" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    aria-label="Xóa ghi chú"
                    disabled={pending}
                    onClick={() => onRemove(note.topic_id)}
                  >
                    <Trash2 className="h-3 w-3" aria-hidden="true" />
                  </Button>
                </div>
              ) : null}
            </div>
            {note.updated_at > 0 || note.created_at > 0 ? (
              <span className="text-[11px] text-muted-foreground tabular-nums">
                {formatBoardTimestamp(note.updated_at || note.created_at)}
              </span>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}

interface BoardRemindersTabProps {
  reminders: readonly BoardTopic[];
  pending: boolean;
  onOpenDetail: (topicId: string) => void;
  onRespond: (topicId: string, responseType: 1 | 2) => Promise<void>;
}

export function BoardRemindersTab({
  reminders,
  pending,
  onOpenDetail,
  onRespond,
}: BoardRemindersTabProps) {
  if (reminders.length === 0) {
    return <p className="py-6 text-center text-xs text-muted-foreground">Chưa có nhắc hẹn nào</p>;
  }

  return (
    <div className="flex flex-col gap-2">
      {reminders.map((rem) => {
        const canRsvp = canRsvpGroupReminder(rem);
        const rsvpLabel =
          rem.my_response === 1
            ? "Bạn đã phản hồi: Tham gia."
            : rem.my_response === 2
              ? "Bạn đã phản hồi: Từ chối."
              : "Bạn chưa phản hồi.";
        return (
          <div
            key={rem.topic_id}
            className="flex flex-col gap-2 rounded-lg border border-border bg-card p-2.5 shadow-xs"
          >
            <Button
              type="button"
              variant="ghost"
              onClick={() => onOpenDetail(rem.topic_id)}
              className="flex h-auto w-full items-start justify-start gap-2.5 rounded-md p-0.5 text-left hover:bg-transparent"
            >
              <ReminderCalendarBadge ms={rem.start_time} size="sm" />
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <p className="text-xs font-semibold wrap-break-word text-foreground">{rem.title}</p>
                <div className="flex items-center gap-1 text-[11px] text-muted-foreground tabular-nums">
                  <Clock className="h-3 w-3 shrink-0" aria-hidden="true" />
                  <span className="truncate">{formatReminderRelativeTime(rem.start_time)}</span>
                </div>
                {canRsvp ? (
                  <span className="inline-flex items-center gap-0.5 text-[11px] font-medium text-primary tabular-nums">
                    {rem.accept_count} người tham gia
                    <ChevronRight className="h-3 w-3" aria-hidden="true" />
                  </span>
                ) : (
                  <span className="text-[11px] text-muted-foreground">Chỉ mình tôi</span>
                )}
              </div>
            </Button>

            {canRsvp ? (
              <div className="flex items-center justify-between gap-2 rounded-md border border-border bg-muted/30 px-2.5 py-1.5">
                <div className="flex min-w-0 items-center gap-1.5 text-[11px] text-foreground">
                  {rem.my_response === 1 ? (
                    <Check className="h-3 w-3 shrink-0 text-primary" aria-hidden="true" />
                  ) : rem.my_response === 2 ? (
                    <X className="h-3 w-3 shrink-0 text-muted-foreground" aria-hidden="true" />
                  ) : (
                    <HelpCircle
                      className="h-3 w-3 shrink-0 text-muted-foreground"
                      aria-hidden="true"
                    />
                  )}
                  <span className="truncate">{rsvpLabel}</span>
                </div>
                <ReminderRsvpDropdown
                  myResponse={rem.my_response}
                  pending={pending}
                  triggerClassName="text-[11px]"
                  onRespond={(responseType) => onRespond(rem.topic_id, responseType)}
                />
              </div>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}
